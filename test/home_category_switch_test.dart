import 'dart:async';
import 'dart:collection';

import 'package:duanju_app/core_bridge.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/main.dart';
import 'package:duanju_app/models.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fixtures.dart';

/// 模块源（真果·鉴）切分类：旧列表必须保留到新数据整批替换，
/// 不得出现「清空 → 转圈 → 重铺」的整页刷新。
///
/// 每次目录请求从闸门队列取一个 Completer：测试按序放行，精确控制
/// 「旧内容已渲染、新内容未返回」的中间帧。
class ModuleRepository extends FixtureRepository {
  final Queue<Completer<void>> gates = Queue<Completer<void>>();
  final Map<String, List<Drama>> byCategory = {};

  Completer<void> newGate() {
    final gate = Completer<void>();
    gates.add(gate);
    return gate;
  }

  @override
  Future<List<CatalogCategory>> categories(
    String source, {
    bool force = false,
  }) async => const [
    CatalogCategory.all,
    CatalogCategory('cat-movie', '电影'),
  ];

  @override
  Future<CatalogPage> catalog(
    String source, {
    int page = 1,
    String query = '',
    String category = '',
    String sort = '',
    bool force = false,
  }) async {
    if (gates.isNotEmpty) await gates.removeFirst().future;
    final items = byCategory[category] ?? const <Drama>[];
    return CatalogPage(items, page: page, hasMore: false);
  }
}

Drama _drama(String id, String title) => Drama(
  id: id,
  source: 'dongpiandi',
  title: title,
  episodes: 2,
  category: '合成数据',
  contentKind: 'long',
  duration: 1200,
);

void main() {
  for (final (label, size) in [
    ('phone', const Size(390, 844)),
    ('television', const Size(1280, 800)),
  ]) {
    testWidgets('module source category switch keeps old items visible ($label)', (
    tester,
  ) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    SourceSite.registerModuleSites([SourceSite.dongpiandi]);
    addTearDown(() => SourceSite.registerModuleSites(const []));

    final repository = ModuleRepository()
      ..byCategory[''] = [_drama('dongpiandi:all-1', '全部档旧剧')]
      ..byCategory['cat-movie'] = [_drama('dongpiandi:movie-1', '电影档新剧')];
    final firstGate = repository.newGate();
    final secondGate = repository.newGate();

    SharedPreferences.setMockInitialValues({});
    final local = LocalStore(await SharedPreferences.getInstance());
    await local.setSourceSwitches({
      for (final site in SourceSite.values) site.id: site.id == 'dongpiandi',
    });
    await local.setCatalogSource('dongpiandi', allSources: false);

    await tester.pumpWidget(DuanjuApp(repository: repository, store: local));
    await tester.pump();

    // 放行首屏请求，等它落定。
    firstGate.complete();
    await tester.pumpAndSettle();
    expect(find.text('全部档旧剧'), findsOneWidget);

    // 切到「电影」档：第二次目录请求被第二个闸门挂起，
    // 断言点击当帧与后续帧旧内容都还在、没有清空转圈。
    await tester.tap(find.text('电影'));
    await tester.pump();
    final texts = tester
        .widgetList<Text>(find.byType(Text))
        .map((t) => t.data)
        .toList();
    // ignore: avoid_print
    print('AFTER-TAP texts: $texts');
    expect(find.text('全部档旧剧'), findsOneWidget);
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('全部档旧剧'), findsOneWidget);
    expect(find.text('正在加载剧集'), findsNothing);

    // 放行新数据：整批替换为电影档内容。
    secondGate.complete();
    await tester.pumpAndSettle();
    expect(find.text('电影档新剧'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
  }
}
