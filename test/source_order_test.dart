import 'dart:convert';

import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/sources_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fixtures.dart';

/// 空实现仓储：站源管理页只需 supportsSourceManagement 走通构建。
class _ReorderFixtureRepository extends FixtureRepository {
  @override
  bool get supportsSourceManagement => true;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  tearDown(() {
    // SourceSite 的手动序是进程级静态态，逐用例复位避免串扰。
    SourceSite.arrange(const []);
    SourceSite.registerModuleSites(const []);
  });

  group('SourceSite.arrange', () {
    test('values 按手动序重排，未列入的按原相对顺序垫底', () {
      SourceSite.registerModuleSites([
        SourceSite.dongpiandi,
        SourceSite.huangdou,
      ]);
      // 定义序：hongguo（核心）→ dongpiandi → huangdou（模块注册序）。
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['hongguo', 'dongpiandi', 'huangdou'],
      );
      // 手动序只列两个：huangdou 提到最前，hongguo 未列入垫底。
      SourceSite.arrange(['huangdou', 'dongpiandi']);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['huangdou', 'dongpiandi', 'hongguo'],
      );
      // 手动序里的未知 id（模块暂时卸载）无害，重排时被忽略。
      SourceSite.arrange(['ghost-x', 'hongguo']);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['hongguo', 'dongpiandi', 'huangdou'],
      );
      // 清空手动序恢复定义序。
      SourceSite.arrange(const []);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['hongguo', 'dongpiandi', 'huangdou'],
      );
    });

    test('arrange 去重且保留首次出现位置', () {
      SourceSite.registerModuleSites([SourceSite.dongpiandi]);
      SourceSite.arrange(['dongpiandi', 'hongguo', 'dongpiandi']);
      expect(SourceSite.manualOrder, ['dongpiandi', 'hongguo']);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['dongpiandi', 'hongguo'],
      );
    });
  });

  group('LocalStore.setSourceOrder', () {
    test('写入落盘并回灌 values，新实例读回', () async {
      SourceSite.registerModuleSites([
        SourceSite.dongpiandi,
        SourceSite.huangdou,
      ]);
      SharedPreferences.setMockInitialValues({});
      final store = LocalStore(await SharedPreferences.getInstance());
      addTearDown(store.dispose);

      await store.setSourceOrder(['dongpiandi', 'huangdou', 'hongguo']);
      expect(store.sourceOrder, ['dongpiandi', 'huangdou', 'hongguo']);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['dongpiandi', 'huangdou', 'hongguo'],
      );

      // 重启后从快照读回并重新回灌。
      final reopened = LocalStore(await SharedPreferences.getInstance());
      addTearDown(reopened.dispose);
      expect(reopened.sourceOrder, ['dongpiandi', 'huangdou', 'hongguo']);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['dongpiandi', 'huangdou', 'hongguo'],
      );
    });

    test('未知新 id 被拒绝，已有残留 id（模块暂时卸载）保留原位', () async {
      SourceSite.registerModuleSites([
        SourceSite.dongpiandi,
        SourceSite.huangdou,
      ]);
      SharedPreferences.setMockInitialValues({});
      final store = LocalStore(await SharedPreferences.getInstance());
      addTearDown(store.dispose);
      await store.setSourceOrder(['huangdou', 'dongpiandi', 'hongguo']);

      // 模块「卸载」：huangdou 从 values 消失。
      SourceSite.registerModuleSites([SourceSite.dongpiandi]);
      // 新序里的 ghost-x 不是可用站源，被拒；huangdou 已在手动序里，保留；
      // dongpiandi 未出现在新序里，按「整表替换」语义被移出手动序。
      await store.setSourceOrder(['ghost-x', 'hongguo', 'huangdou']);
      expect(store.sourceOrder, ['hongguo', 'huangdou']);

      // 重装模块后顺序不丢：huangdou 仍在 hongguo 之后，dongpiandi 垫底。
      SourceSite.registerModuleSites([
        SourceSite.dongpiandi,
        SourceSite.huangdou,
      ]);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['hongguo', 'huangdou', 'dongpiandi'],
      );
    });

    test('重复 id 以首次出现为准，超过上限截断', () async {
      SourceSite.registerModuleSites([
        SourceSite.dongpiandi,
        SourceSite.huangdou,
      ]);
      SharedPreferences.setMockInitialValues({});
      final store = LocalStore(await SharedPreferences.getInstance());
      addTearDown(store.dispose);
      await store.setSourceOrder([
        'dongpiandi',
        'hongguo',
        'dongpiandi',
        'huangdou',
      ]);
      expect(store.sourceOrder, ['dongpiandi', 'hongguo', 'huangdou']);

      await store.setSourceOrder([
        for (var i = 0; i < 150; i++) 'hongguo',
      ]);
      expect(store.sourceOrder, ['hongguo']);
    });
  });

  group('手动序随备份', () {
    test('导出包含 sourceOrder，导入恢复；坏数据整份作废', () async {
      SourceSite.registerModuleSites([
        SourceSite.dongpiandi,
        SourceSite.huangdou,
      ]);
      SharedPreferences.setMockInitialValues({});
      final store = LocalStore(await SharedPreferences.getInstance());
      addTearDown(store.dispose);
      await store.setSourceOrder(['huangdou', 'dongpiandi', 'hongguo']);

      final backup = await store.exportBackup();
      expect(
        (jsonDecode(backup) as Map)['sourceOrder'],
        jsonEncode(['huangdou', 'dongpiandi', 'hongguo']),
      );

      // 新实例导入后手动序恢复并回灌 values。
      final fresh = LocalStore(await SharedPreferences.getInstance());
      addTearDown(fresh.dispose);
      await fresh.importBackup(backup);
      expect(fresh.sourceOrder, ['huangdou', 'dongpiandi', 'hongguo']);
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['huangdou', 'dongpiandi', 'hongguo'],
      );

      // 内容非法（非字符串 id）→ 整份备份作废。
      final bad = Map<String, dynamic>.from(jsonDecode(backup) as Map);
      bad['sourceOrder'] = jsonEncode(['hongguo', 42]);
      expect(
        () => fresh.validateBackup(jsonEncode(bad)),
        throwsFormatException,
      );
      // 非列表内容同样作废。
      bad['sourceOrder'] = jsonEncode({'order': []});
      expect(
        () => fresh.validateBackup(jsonEncode(bad)),
        throwsFormatException,
      );
    });

    test('旧版备份没有 sourceOrder 键：恢复时用当前值兜底', () async {
      SourceSite.registerModuleSites([SourceSite.dongpiandi]);
      SharedPreferences.setMockInitialValues({});
      final store = LocalStore(await SharedPreferences.getInstance());
      addTearDown(store.dispose);
      await store.setSourceOrder(['dongpiandi', 'hongguo']);
      final backup = jsonDecode(await store.exportBackup()) as Map;
      backup.remove('sourceOrder');

      final fresh = LocalStore(await SharedPreferences.getInstance());
      addTearDown(fresh.dispose);
      await fresh.setSourceOrder(['dongpiandi', 'hongguo']);
      await fresh.importBackup(jsonEncode(backup));
      // 备份没有该键 → 不清空当前手动序。
      expect(fresh.sourceOrder, ['dongpiandi', 'hongguo']);
    });
  });

  group('站源管理页拖动排序', () {
    testWidgets('分区内拖动落盘为全局手动序，其他分区位置不动', (tester) async {
      // 两个测试源归入短剧类分区，凑出可拖动的多源分区。
      SourceSite.registerModuleSites([
        SourceSite.dongpiandi,
        SourceSite.huangdou,
        const SourceSite(
          'test-a',
          '测试甲',
          '测试',
          categoryOverride: SourceCategory.shortDrama,
        ),
        const SourceSite(
          'test-b',
          '测试乙',
          '测试',
          categoryOverride: SourceCategory.shortDrama,
        ),
      ]);
      SharedPreferences.setMockInitialValues({});
      final store = LocalStore(await SharedPreferences.getInstance());
      addTearDown(store.dispose);
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SourcesScreen(
              repository: _ReorderFixtureRepository(),
              store: store,
              mode: SourcesScreenMode.all,
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      // 展开短剧类分区：hongguo + 测试甲 + 测试乙。
      await tester.tap(find.byKey(const ValueKey('category-toggle-short')));
      await tester.pumpAndSettle();
      expect(find.byType(ReorderableListView), findsOneWidget);

      // 区内把 hongguo 拖到测试甲之后：生产链路里组件内部先把「视觉目标
      // 位 2」修正为移除位后的插入下标 1，再回调 onReorderItem(0, 1)。
      final reorderable = tester
          .widget<ReorderableListView>(find.byType(ReorderableListView));
      reorderable.onReorderItem!(0, 1);
      await tester.pumpAndSettle();

      // 区内新序 [测试甲, hongguo, 测试乙] 按「全局序占位替换」合并：
      // dongpiandi、huangdou（视频类/黄果类）位置不动。
      expect(
        store.sourceOrder,
        ['test-a', 'dongpiandi', 'huangdou', 'hongguo', 'test-b'],
      );
      expect(
        SourceSite.values.map((site) => site.id).toList(),
        ['test-a', 'dongpiandi', 'huangdou', 'hongguo', 'test-b'],
      );
      await tester.pumpWidget(const SizedBox.shrink());
    });
  });
}
