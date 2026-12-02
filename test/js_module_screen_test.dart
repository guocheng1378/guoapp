import 'package:duanju_app/core_bridge.dart';
import 'package:duanju_app/folme.dart';
import 'package:duanju_app/js_module_screen.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fixtures.dart';

/// 假的原生仓库：记录调用次数，用来验证「一次刷新同时拉已装列表与在线索引」，
/// 并可注入索引拉取失败原因，验证空列表时 warning 仍透出。
/// 可注入已装模块与在线索引条目，验证「可更新」的语义版本比较口径。
class _FakeNativeRepo extends NativeRepository {
  _FakeNativeRepo({this.storeWarning, this.modules, this.storeEntries});

  final String? storeWarning;
  final List<Map<String, dynamic>>? modules;
  final List<Map<String, dynamic>>? storeEntries;
  int jsModulesCalls = 0;
  int jsModuleInfosCalls = 0;
  int jsModuleStoreCalls = 0;

  @override
  Future<List<Map<String, dynamic>>> jsModules() async {
    jsModulesCalls++;
    return modules ?? const [];
  }

  @override
  Future<List<Map<String, dynamic>>> jsModuleInfos() async {
    jsModuleInfosCalls++;
    return const [];
  }

  @override
  Future<List<Map<String, dynamic>>> jsModuleStore() async {
    jsModuleStoreCalls++;
    NativeRepository.lastModuleStoreWarning = storeWarning;
    return storeEntries ?? const [];
  }
}

void main() {
  setUp(() {
    NativeRepository.lastModuleStoreWarning = null;
    // 索引重试退避置空：测试里不产生待触发的定时器，重试立即连跑。
    jsModuleIndexRetryBackoffs = const [];
  });

  testWidgets('两个页签都能下拉刷新（各挂一颗 FogRefresh）', (tester) async {
    await tester.pumpWidget(
      MaterialApp(home: JsModuleScreen(repository: FixtureRepository())),
    );
    await tester.pumpAndSettle();
    // TabBarView 按需构建：未选中页可能不在树里，逐个切过去验证。
    expect(find.byType(FogRefresh), findsOneWidget);
    await tester.tap(find.text('在线仓库'));
    await tester.pumpAndSettle();
    expect(find.byType(FogRefresh), findsOneWidget);
  });

  testWidgets('刷新一次同时拉已装列表与在线索引，并显示刷新时间与数量', (tester) async {
    final repo = _FakeNativeRepo();
    await tester.pumpWidget(
      MaterialApp(home: JsModuleScreen(repository: repo)),
    );
    await tester.pumpAndSettle();
    // 先切到在线仓库页，刷新键在该页工具行。
    await tester.tap(find.text('在线仓库'));
    await tester.pumpAndSettle();
    final modulesAfterInit = repo.jsModulesCalls;
    final infosAfterInit = repo.jsModuleInfosCalls;
    final storeAfterInit = repo.jsModuleStoreCalls;

    // 顶部刷新键走统一入口：一起刷。
    await tester.tap(find.byKey(const ValueKey('js-module-store-refresh')));
    await tester.pumpAndSettle();

    expect(repo.jsModulesCalls, greaterThan(modulesAfterInit));
    expect(repo.jsModuleInfosCalls, greaterThan(infosAfterInit));
    expect(repo.jsModuleStoreCalls, greaterThan(storeAfterInit));
    // 当前在在线仓库页：该页的刷新反馈行出现。
    expect(find.byKey(const ValueKey('js-module-store-refreshed-at')),
        findsOneWidget);
    expect(find.textContaining('已装 0 个模块'), findsWidgets);
    // 切回已装页：那里也有自己的刷新时间反馈。
    await tester.tap(find.text('已装模块'));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('js-module-refreshed-at')), findsOneWidget);
  });

  testWidgets('索引拉取失败且条目为空时仍透出失败原因', (tester) async {
    final repo = _FakeNativeRepo(storeWarning: '读取模块索引失败：网络不可达');
    await tester.pumpWidget(
      MaterialApp(home: JsModuleScreen(repository: repo)),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('在线仓库'));
    await tester.pumpAndSettle();
    // 旧实现在 items 为空时把 warning 吞掉，只显示「未读取到在线模块」；
    // 修复后失败原因必须可见。
    expect(find.byKey(const ValueKey('js-module-store-message')), findsOneWidget);
    expect(find.textContaining('网络不可达'), findsOneWidget);
  });
  testWidgets('站源模块页提供已装与在线仓库两个标签', (tester) async {
    await tester.pumpWidget(
      MaterialApp(home: JsModuleScreen(repository: FixtureRepository())),
    );
    await tester.pumpAndSettle();
    expect(find.text('已装模块'), findsOneWidget);
    expect(find.text('在线仓库'), findsOneWidget);
    expect(find.byKey(const ValueKey('js-module-install')), findsOneWidget);
  });

  testWidgets('在线仓库在核心不支持模块时给出提示', (tester) async {
    await tester.pumpWidget(
      MaterialApp(home: JsModuleScreen(repository: FixtureRepository())),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('在线仓库'));
    await tester.pumpAndSettle();
    expect(find.textContaining('当前核心不支持站源模块'), findsOneWidget);
  });

  testWidgets('传入 store 时提供内置站源入口', (tester) async {
    SharedPreferences.setMockInitialValues({});
    final preferences = await SharedPreferences.getInstance();
    final store = LocalStore(preferences);
    await tester.pumpWidget(
      MaterialApp(
        home: JsModuleScreen(repository: FixtureRepository(), store: store),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('js-module-builtin-sources')), findsOneWidget);
  });

  group('可更新按语义版本比较（索引滞后不提示降级）', () {
    test('isModuleVersionNewer：仅仓库版本更高才算新', () {
      expect(isModuleVersionNewer('1.0.12', '1.0.11'), isTrue);
      expect(isModuleVersionNewer('1.0.11', '1.0.12'), isFalse);
      expect(isModuleVersionNewer('1.0.12', '1.0.12'), isFalse);
      expect(isModuleVersionNewer('1.1.0', '1.0.99'), isTrue);
      expect(isModuleVersionNewer('2.0.0', '1.9.99'), isTrue);
      // 无法按三段数字解析的版本一律不提示更新，避免字符串比较误判。
      expect(isModuleVersionNewer('abc', '1.0.0'), isFalse);
      expect(isModuleVersionNewer('1.0', '1.0.0'), isFalse);
      expect(isModuleVersionNewer(null, '1.0.0'), isFalse);
      expect(isModuleVersionNewer('1.0.1', null), isFalse);
    });

    testWidgets('已装版本高于索引时不提示可更新', (tester) async {
      // 模拟镜像缓存滞后：索引还停在 1.0.11，本地已更到 1.0.12。
      final repo = _FakeNativeRepo(
        modules: const [
          {'id': 'hongguo', 'name': '红果', 'version': '1.0.12'},
        ],
        storeEntries: const [
          {
            'id': 'hongguo',
            'name': '红果',
            'version': '1.0.11',
            'category': 'shortDrama',
          },
        ],
      );
      await tester.pumpWidget(
        MaterialApp(home: JsModuleScreen(repository: repo)),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('在线仓库'));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('js-module-update-all')), findsNothing);
      expect(find.textContaining('可更新'), findsNothing);
    });

    testWidgets('索引版本更高时正常提示可更新', (tester) async {
      final repo = _FakeNativeRepo(
        modules: const [
          {'id': 'hongguo', 'name': '红果', 'version': '1.0.11'},
        ],
        storeEntries: const [
          {
            'id': 'hongguo',
            'name': '红果',
            'version': '1.0.12',
            'category': 'shortDrama',
          },
        ],
      );
      await tester.pumpWidget(
        MaterialApp(home: JsModuleScreen(repository: repo)),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('在线仓库'));
      await tester.pumpAndSettle();
      expect(find.text('可更新 1'), findsOneWidget);
    });
  });

  group('站源模块能力中文化', () {
    test('核心英文能力映射为中文，未知能力原样保留', () {
      expect(moduleCapabilityLabel('catalog'), '目录浏览');
      expect(moduleCapabilityLabel('detail'), '详情解析');
      expect(moduleCapabilityLabel('search'), '搜索');
      expect(moduleCapabilityLabel('danmaku'), '弹幕');
      expect(moduleCapabilityLabel('rankings'), '榜单');
      expect(moduleCapabilityLabel('mediaauth'), '播放凭证');
      // 大小写与空白归一。
      expect(moduleCapabilityLabel('  SEARCH '), '搜索');
      // 未识别的能力不丢失信息。
      expect(moduleCapabilityLabel('futureFeature'), 'futureFeature');
    });
  });

  group('站源模块按原分类分组 + 隐藏限制内容', () {
    Map<String, dynamic> module(
      String id, {
      String category = 'shortDrama',
      bool adult = false,
    }) => <String, dynamic>{
      'id': id,
      'name': id,
      'category': category,
      'adult': adult,
      'capabilities': ['catalog', 'detail', 'search'],
    };

    test('模块按短剧/视频/黄果/成人归类，与官方文档口径一致', () {
      expect(moduleClassKey(module('fengche', category: 'video')), 'video');
      expect(moduleClassKey(module('my-short')), 'shortDrama');
      // 黄果系成员按 id 归黄果类，即使 manifest category=shortDrama。
      expect(moduleClassKey(module('huangdou')), 'huangguo');
      // 成人源按 id 或 adult 标记归成人类。
      expect(moduleClassKey(module('zy155', category: 'video', adult: true)),
          'adult');
      expect(moduleClassKey(module('custom-adult', adult: true)), 'adult');
      // manifest 显式声明 huangguo 的新源也归黄果类；adult 标记优先。
      expect(moduleClassKey(module('my-hg', category: 'huangguo')), 'huangguo');
      expect(
        moduleClassKey(module('my-hg', category: 'huangguo', adult: true)),
        'adult',
      );
    });

    test('未解锁时黄果类/成人类整组隐藏，解锁后出现', () {
      final modules = [
        module('my-short'),
        module('fengche', category: 'video'),
        module('huangdou'),
        module('zy155', adult: true),
      ];
      final locked = groupInstalledModules(modules, unlocked: false);
      expect(locked.map((g) => g.key), ['shortDrama', 'video']);
      final unlocked = groupInstalledModules(modules, unlocked: true);
      expect(unlocked.map((g) => g.key),
          ['shortDrama', 'video', 'huangguo', 'adult']);
      // 在线仓库同样过滤。
      expect(visibleStoreModules(modules, unlocked: false).length, 2);
      expect(visibleStoreModules(modules, unlocked: true).length, 4);
    });

    test('空组不出现，分类顺序恒为短剧→视频→黄果→成人', () {
      final groups = groupInstalledModules([
        module('zy155', adult: true),
        module('my-short'),
      ], unlocked: true);
      expect(groups.map((g) => g.key), ['shortDrama', 'adult']);
    });

    test('manifest 声明 huangguo 的模块归黄果类，未解锁整组隐藏', () {
      final modules = [
        module('my-hg', category: 'huangguo'),
        module('my-short'),
      ];
      expect(
        groupInstalledModules(modules, unlocked: false).map((g) => g.key),
        ['shortDrama'],
      );
      final groups = groupInstalledModules(modules, unlocked: true);
      expect(groups.map((g) => g.key), ['shortDrama', 'huangguo']);
      expect(groups.last.items.single['id'], 'my-hg');
    });

    test('manifest 缺分类的已装模块回落在线仓库同 id 条目的归类', () {
      // 索引与 zip 内 manifest 的 category 偶尔不一致：仓库条目写 video、
      // 装好的 manifest 缺 category。分组以仓库为准，两个页签才不会错位。
      final modules = [
        <String, dynamic>{
          'id': 'my-video',
          'name': 'my-video',
          'adult': false,
          'capabilities': ['catalog'],
        },
      ];
      final storeEntries = [module('my-video', category: 'video')];
      expect(
        groupInstalledModules(modules, unlocked: true).map((g) => g.key),
        ['shortDrama'],
      );
      expect(
        groupInstalledModules(modules, unlocked: true, storeEntries: storeEntries)
            .map((g) => g.key),
        ['video'],
      );
      // 仓库也没有该条目时维持默认短剧。
      expect(
        groupInstalledModules(modules, unlocked: true,
            storeEntries: [module('other', category: 'video')])
            .map((g) => g.key),
        ['shortDrama'],
      );
      // manifest 显式声明优先于仓库条目：声明 shortDrama 不被仓库的 video 带跑。
      final declared = [
        module('my-video', category: 'shortDrama'),
      ];
      expect(
        groupInstalledModules(declared, unlocked: true, storeEntries: storeEntries)
            .map((g) => g.key),
        ['shortDrama'],
      );
    });
  });

  // 模块装好后必须按 manifest 分类进 SourceSite，首页分组才认得出它；
  // 早前核心没下发 category，导致所有模块都被当成短剧类。
  group('模块登记进 SourceSite 的分类', () {
    tearDown(() => SourceSite.registerModuleSites(const []));

    test('manifest category 与 adult 标记都参与归类', () {
      expect(
        sourceModuleCategoryFor(<String, dynamic>{
          'id': 'modvideo',
          'category': 'video',
        }),
        SourceCategory.video,
      );
      // 未声明 category：返回 null 交由官方表/默认短剧兜底。
      expect(
        sourceModuleCategoryFor(<String, dynamic>{'id': 'modshort'}),
        isNull,
      );
      // manifest 漏写 category 但 adult=true：仍判成人，不能混进短剧类。
      expect(
        sourceModuleCategoryFor(<String, dynamic>{
          'id': 'modadult',
          'adult': true,
        }),
        SourceCategory.adult,
      );
      // 上游的 adult 是「受限」语义：黄果系也标 true，但按 id 归黄果类，
      // 不能被误判成成人内容。
      expect(
        sourceModuleCategoryFor(<String, dynamic>{
          'id': 'huangju',
          'category': 'shortDrama',
          'adult': true,
        }),
        SourceCategory.shortDrama,
      );
    });

    test('登记的模块出现在站源表里，分类与受限口径正确', () {
      applySourceModules([
        <String, dynamic>{'id': 'modvideo', 'name': '视频模块', 'category': 'video'},
        <String, dynamic>{'id': 'modadult', 'name': '成人模块', 'adult': true},
      ]);
      expect(SourceSite.isAvailable('modvideo'), isTrue);
      expect(SourceSite.byId('modvideo')?.category, SourceCategory.video);
      expect(SourceSite.isAvailable('modadult'), isTrue);
      expect(SourceSite.byId('modadult')?.category, SourceCategory.adult);
      // 成人模块默认关闭（需「关于」解锁后才显示）。
      expect(SourceSite.isRestricted('modadult'), isTrue);
      expect(SourceSite.isRestricted('modvideo'), isFalse);
    });

    test('manifest 声明 huangguo 的模块登记后归黄果类分区', () {
      applySourceModules([
        <String, dynamic>{
          'id': 'modhg', 'name': '黄果模块', 'category': 'huangguo',
        },
      ]);
      expect(SourceSite.isAvailable('modhg'), isTrue);
      final site = SourceSite.byId('modhg');
      // 黄果类只是分区口径，底层内容类型仍按短剧处理。
      expect(site!.category, SourceCategory.shortDrama);
      expect(site.classKey, 'huangguo');
      // 与黄果系同口径：默认关闭，需解锁后显示。
      expect(SourceSite.isRestricted('modhg'), isTrue);
    });

    test('manifest 缺分类的模块按同 id 仓库条目归类，与已装页签同口径', () {
      // 仓库索引标 huangguo、装好的 manifest 缺 category：登记时按仓库
      // 条目归黄果类（未解锁整组隐藏），不能落短剧组让未解锁用户看到。
      final modules = [
        <String, dynamic>{'id': 'modfallback', 'name': '回退模块'},
      ];
      final storeEntries = [
        <String, dynamic>{
          'id': 'modfallback', 'name': '回退模块', 'category': 'huangguo',
        },
      ];
      // 未带仓库条目：维持原口径（官方表/默认短剧），不受影响。
      applySourceModules(modules);
      expect(SourceSite.byId('modfallback')!.classKeyOverride, isNull);
      expect(SourceSite.isRestricted('modfallback'), isFalse);
      // 带仓库条目：同一 fallback 计算 classKeyOverride，口径对齐。
      applySourceModules(modules, storeEntries: storeEntries);
      expect(SourceSite.byId('modfallback')!.classKeyOverride, 'huangguo');
      expect(SourceSite.isRestricted('modfallback'), isTrue);
      // 仓库条目也缺分类时同样回落默认，不误伤。
      applySourceModules(modules, storeEntries: [
        <String, dynamic>{'id': 'modfallback', 'name': '回退模块'},
      ]);
      expect(SourceSite.byId('modfallback')!.classKeyOverride, isNull);
    });

    test('同 id 模块显式声明的分类优先于官方口径，名称沿用官方', () {
      applySourceModules([
        <String, dynamic>{
          'id': 'faguo', 'name': '168 模块', 'category': 'shortDrama',
        },
      ]);
      final site = SourceSite.moduleSites.single;
      expect(site.name, '168 影院');
      expect(site.category, SourceCategory.shortDrama);
      // 未声明分类的同 id 模块仍回落官方口径。
      applySourceModules([
        <String, dynamic>{'id': 'faguo', 'name': '168 模块'},
      ]);
      expect(SourceSite.moduleSites.single.category, SourceCategory.video);
    });
  });
}
