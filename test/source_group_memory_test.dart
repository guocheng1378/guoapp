import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/main.dart';
import 'package:duanju_app/models.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fixtures.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  // 真果·鉴/影视工厂已改为 JS 模块分发（内置核心只剩红果）：测试环境
  // 模拟「模块已安装」，分组记忆的可用性校验才能放行这两个源。
  SourceSite.registerModuleSites([
    SourceSite.dongpiandi,
    if (SourceSite.byId('yingshigongchang') != null)
      SourceSite.byId('yingshigongchang')!,
  ]);
  tearDownAll(() => SourceSite.registerModuleSites(const []));

  Future<LocalStore> create() async {
    SharedPreferences.setMockInitialValues({});
    final store = LocalStore(await SharedPreferences.getInstance());
    addTearDown(store.dispose);
    return store;
  }

  test('groupSources 记住每个分组上次选中的源并随快照持久化', () async {
    SharedPreferences.setMockInitialValues({});
    final preferences = await SharedPreferences.getInstance();
    final store = LocalStore(preferences);
    addTearDown(store.dispose);

    expect(store.groupSources, isEmpty);
    expect(store.sourceForGroup('cat-video'), isNull);

    await store.rememberGroupSource('cat-video', 'yingshigongchang');
    await store.rememberGroupSource('cat-short', 'hongguo');
    expect(store.groupSources, {
      'cat-video': 'yingshigongchang',
      'cat-short': 'hongguo',
    });
    // sourceForGroup 读取时校验可用性：影视工厂默认关，先打开开关，
    // 记忆才能在两个变体下都被放行（模块由上方模拟安装）。
    await store.setSourceSwitches({
      for (final site in SourceSite.values) site.id: true,
    });
    expect(store.sourceForGroup('cat-video'), 'yingshigongchang');

    // 重新构造一个 store（模拟杀进程重启）：记忆来自落盘快照。
    final reloaded = LocalStore(preferences);
    addTearDown(reloaded.dispose);
    expect(reloaded.groupSources['cat-short'], 'hongguo');
    expect(reloaded.groupSources['cat-video'], 'yingshigongchang');
  });

  test('空分组 id 不写盘（不能污染记忆表）', () async {
    final store = await create();
    await store.rememberGroupSource('', 'hongguo');
    expect(store.groupSources, isEmpty);
  });

  testWidgets('切回分组时回到该组上次用的源', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final store = await create();
    await store.setSourceSwitches({
      for (final site in SourceSite.values) site.id: true,
    });
    await store.setRestrictedUnlocked(true);
    await tester.pumpWidget(
      DuanjuApp(repository: FixtureRepository(), store: store),
    );
    await tester.pumpAndSettle();

    Finder islandText(String text) => find.descendant(
      of: find.byKey(const ValueKey('source-switch')),
      matching: find.text(text),
    );

    // 真果·鉴/影视工厂由模块提供（上方已模拟安装），两个变体的站源
    // 与分组完全一致，「切分组」链路在两边都能走通。

    // 1) 长按切到视频类 → 落到该组首源（真果·鉴）。
    await tester.longPress(find.byKey(const ValueKey('source-switch')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('视频类'));
    await tester.pumpAndSettle();
    expect(islandText('真果·鉴'), findsOneWidget);

    // 2) 点按站源岛在组内换到「影视工厂」——这一步必须被记住。
    await tester.tap(find.byKey(const ValueKey('source-switch')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('影视工厂'));
    await tester.pumpAndSettle();
    expect(islandText('影视工厂'), findsOneWidget);

    // 3) 切到短剧类，再切回视频类：应回到「影视工厂」而非组首源。
    await tester.longPress(find.byKey(const ValueKey('source-switch')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('短剧类'));
    await tester.pumpAndSettle();
    expect(islandText('红果'), findsOneWidget);

    await tester.longPress(find.byKey(const ValueKey('source-switch')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('视频类'));
    await tester.pumpAndSettle();
    expect(islandText('影视工厂'), findsOneWidget);
    expect(islandText('真果·鉴'), findsNothing);
    expect(store.groupSources['cat-video'], 'yingshigongchang');
    expect(tester.takeException(), isNull);
  });
}
