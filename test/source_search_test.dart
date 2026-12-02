import 'package:duanju_app/detail_screen.dart';
import 'package:duanju_app/featured_catalog.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/main.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/source_search.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fixtures.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  // 真果·鉴/黑桃已改为 JS 模块分发（内置核心只剩红果）：测试环境模拟
  // 「模块已安装」，候选源才能覆盖短剧/视频/黄果三个大类。
  SourceSite.registerModuleSites([
    SourceSite.dongpiandi,
    if (SourceSite.byId('heitao') != null) SourceSite.byId('heitao')!,
  ]);
  tearDownAll(() => SourceSite.registerModuleSites(const []));
  setUp(resetDoubanReferralBusy);
  tearDown(resetDoubanReferralBusy);
  setUp(() => SourceSearchBus.pending.value = null);
  tearDown(() => SourceSearchBus.pending.value = null);

  Future<LocalStore> store() async {
    SharedPreferences.setMockInitialValues({});
    return LocalStore(await SharedPreferences.getInstance());
  }

  test('总线只交付一次，空白剧名不写请求', () {
    SourceSearchBus.request('   ');
    expect(SourceSearchBus.pending.value, isNull);

    SourceSearchBus.request(' 测试短剧 ');
    final request = SourceSearchBus.take();
    expect(request?.query, '测试短剧');
    // 取走后清空：首页一帧重建也不会重复消费。
    expect(SourceSearchBus.pending.value, isNull);
    expect(SourceSearchBus.take(), isNull);
  });

  testWidgets('点换个源找：写请求并退回首页', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(home: Scaffold(body: Text('首页'))),
    );
    tester
        .state<NavigatorState>(find.byType(Navigator))
        .push(
          MaterialPageRoute<void>(
            builder: (_) => const Scaffold(
              body: Center(child: GroupSearchButton(title: '测试短剧')),
            ),
          ),
        );
    await tester.pumpAndSettle();
    await tester.tap(find.text('换个源找'));
    await tester.pumpAndSettle();
    // popUntil(isFirst)：播放器/简介页整条栈退回首页。
    expect(find.text('首页'), findsOneWidget);
    expect(SourceSearchBus.take()?.query, '测试短剧');
  });

  testWidgets('分组内没有别的源时不显示换源入口', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: GroupSearchButton(title: '测试短剧', enabled: false),
        ),
      ),
    );
    expect(find.text('换个源找'), findsNothing);
    expect(SourceSearchBus.pending.value, isNull);
  });

  testWidgets('播放失败换源：走跨源快速聚合，只搜候选源不扫全部站源', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final repository = FixtureRepository();
    final local = await store();
    // 全源变体下把所有源（含隐藏的黄果类/成人类）都打开，验证换源聚合
    // 的搜索范围仍被钉在候选源名单（doubanReferralSources）内。
    await local.setSourceSwitches({
      for (final site in SourceSite.values) site.id: true,
    });
    await local.setRestrictedUnlocked(true);
    await tester.pumpWidget(DuanjuApp(repository: repository, store: local));
    await tester.pumpAndSettle();

    repository.requests.clear();
    repository.queries.clear();
    SourceSearchBus.request('测试短剧');
    await tester.pumpAndSettle();

    // 换源已改为跨源快速聚合（586e0b8）：不再弹分组搜索框。夹具三个
    // 候选源都返回同 id 的同名命中，去重后只剩一条 → 直接进该源详情。
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.byType(DetailScreen), findsOneWidget);
    expect(
      tester.widget<DetailScreen>(find.byType(DetailScreen)).drama.source,
      'hongguo',
    );
    expect(repository.queries, contains('测试短剧'));
    // 被搜过的源必须恰好是候选源名单：当前源优先 + 各大类轮转取一，
    // 不逐个等全部站源（上限见 referralSourceLimit）。
    expect(repository.requests.toSet(), doubanReferralSources(local).toSet());
    expect(repository.requests, contains('hongguo'));
    // 无播放链路的豆瓣榜源永远不该被搜。
    expect(repository.requests, isNot(contains('douban')));
    expect(tester.takeException(), isNull);
  });
}
