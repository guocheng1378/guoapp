import 'dart:convert';

import 'package:duanju_app/custom_sources.dart';
import 'package:duanju_app/live_source_entry.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/tvbox_config.dart';
import 'package:duanju_app/tvbox_import.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

const String _config = '''
{
  "sites": [
    {"name": "影视A", "api": "https://a.example.com/api.php/provide/vod/?ac=videolist", "ua": "UA-A", "header": {"Referer": "https://a.example.com/"}},
    {"name": "影视B", "api": "https://b.example.com"}
  ],
  "lives": [
    {"name": "直播A", "url": "https://live.example.com/a.m3u", "ua": "okhttp/4.9"},
    {"name": "直播B", "url": "https://live.example.com/b.txt"}
  ]
}
''';

Future<LocalStore> buildStore() async {
  SharedPreferences.setMockInitialValues({});
  final store = LocalStore(await SharedPreferences.getInstance());
  addTearDown(store.dispose);
  return store;
}

Widget importHost(void Function(BuildContext context) onOpen) {
  return MaterialApp(
    home: Scaffold(
      body: Builder(
        builder: (context) => ElevatedButton(
          key: const Key('open-import'),
          onPressed: () => onOpen(context),
          child: const Text('open'),
        ),
      ),
    ),
  );
}

void main() {
  setUp(() => SourceSite.registerCustomSites(const []));

  test('registers sites, publishes once, merges live urls and is idempotent',
      () async {
    final store = await buildStore();
    final published = <List<CustomSourceSpec>>[];
    Future<void> publish(List<CustomSourceSpec> sources) async {
      published.add(List.of(sources));
    }

    final plan = TvboxConfigParser.parse(_config);
    final outcome = await applyTvboxImport(
      store: store,
      publish: publish,
      plan: plan,
    );
    expect(outcome.sitesAdded, 2);
    expect(outcome.liveUrlsAdded, 2);
    expect(outcome.skippedSites, 0);
    expect(outcome.errors, isEmpty);
    expect(store.customSources, hasLength(2));
    expect(store.liveSourceUrls, hasLength(2));
    expect(published, hasLength(1));
    expect(
      [for (final spec in published.single) spec.url],
      ['https://a.example.com', 'https://b.example.com'],
    );
    expect(store.customSources.first.headers, {
      'User-Agent': 'UA-A',
      'Referer': 'https://a.example.com/',
    });
    expect(published.single.first.toPayload()['headers'], isNotNull);
    expect(
      store.liveSourceEntries.first.headers['User-Agent'],
      'okhttp/4.9',
    );

    final second = await applyTvboxImport(
      store: store,
      publish: publish,
      plan: plan,
    );
    expect(second.sitesAdded, 0);
    expect(second.liveUrlsAdded, 0);
    expect(second.skippedSites, 2);
    expect(published, hasLength(1), reason: '重复导入不应再次下发核心');
    expect(store.liveSourceUrls, hasLength(2));
  });

  test('honours the 16-source cap and reports it', () async {
    final store = await buildStore();
    for (var i = 0; i < CustomSourceSpec.maxSources; i++) {
      await store.addCustomSource(name: '源$i', url: 'https://s$i.example.com');
    }
    var publishes = 0;
    Future<void> publish(List<CustomSourceSpec> sources) async {
      publishes++;
    }

    final outcome = await applyTvboxImport(
      store: store,
      publish: publish,
      plan: const TvboxImportPlan(
        sites: [
          TvboxSite(
            name: '超量',
            url: 'https://over.example.com',
            category: 'video',
          ),
        ],
      ),
    );
    expect(outcome.sitesAdded, 0);
    expect(outcome.skippedSites, 1);
    expect(outcome.errors.single, contains('上限'));
    expect(publishes, 0);
    expect(store.customSources, hasLength(CustomSourceSpec.maxSources));
  });

  test('rolls back local sites when publishing to the core fails', () async {
    final store = await buildStore();

    Future<void> publish(List<CustomSourceSpec> sources) async {
      throw StateError('核心不可用');
    }

    final plan = TvboxConfigParser.parse(_config);
    final outcome = await applyTvboxImport(
      store: store,
      publish: publish,
      plan: plan,
    );
    expect(outcome.sitesAdded, 0);
    expect(outcome.errors.single, contains('已回滚'));
    expect(
      store.customSources,
      isEmpty,
      reason: '下发失败必须回滚本地，否则重试时全部被判「已存在」跳过',
    );
  });

  test('inline live entries are deduped by payload, not by inline index',
      () async {
    final store = await buildStore();
    await store.setLiveSourceEntries(const [
      LiveSourceEntry(
        url: 'inline:0',
        payload: '#EXTM3U\n#EXTINF:-1,旧频道\nhttp://a.test/1.m3u8',
        label: '旧配置',
      ),
    ]);

    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: const TvboxImportPlan(
        liveSources: [
          LiveSourceEntry(
            url: 'inline:0',
            payload: '#EXTM3U\n#EXTINF:-1,新频道\nhttp://a.test/2.m3u8',
            label: '新配置',
          ),
        ],
      ),
    );
    expect(outcome.liveUrlsAdded, 1, reason: '正文不同就不算重复');
    expect(store.liveSourceEntries, hasLength(2));
  });

  test('empty plan writes nothing', () async {
    final store = await buildStore();
    var publishes = 0;
    Future<void> publish(List<CustomSourceSpec> sources) async {
      publishes++;
    }

    final outcome = await applyTvboxImport(
      store: store,
      publish: publish,
      plan: const TvboxImportPlan(),
    );
    expect(outcome.sitesAdded, 0);
    expect(outcome.liveUrlsAdded, 0);
    expect(outcome.errors, isEmpty);
    expect(publishes, 0);
    expect(store.customSources, isEmpty);
    expect(store.liveSourceUrls, isEmpty);
  });

  testWidgets('import dialog previews the plan before confirming',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    TvboxImportPlan? result;
    await tester.pumpWidget(
      importHost((context) async {
        result = await showTvboxImportDialog(context);
      }),
    );
    await tester.tap(find.byKey(const Key('open-import')));
    await tester.pumpAndSettle();

    await tester.enterText(
      find.byKey(const ValueKey('tvbox-import-input')),
      _config,
    );
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-parse')));
    await tester.pump();
    expect(find.byKey(const ValueKey('tvbox-import-summary')), findsOneWidget);
    expect(find.textContaining('可导入：2 个站源 · 2 个直播源'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('tvbox-import-confirm')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    expect(result!.sites, hasLength(2));
    expect(result!.liveSources, hasLength(2));
  });

  test('detects tvbox address input', () {
    expect(looksLikeTvboxUrl(' https://a.example.com/tvbox.json '), isTrue);
    expect(looksLikeTvboxUrl('HTTP://a.example.com'), isTrue);
    expect(looksLikeTvboxUrl('{"sites":[]}'), isFalse);
    expect(looksLikeTvboxUrl(''), isFalse);
  });

  test('rejects non-http address before touching the network', () async {
    await expectLater(
      fetchTvboxConfig('ftp://a.example.com/config.json'),
      throwsA(isA<TvboxConfigException>()),
    );
    await expectLater(
      fetchTvboxConfig('not-a-url'),
      throwsA(isA<TvboxConfigException>()),
    );
  });

  testWidgets('import dialog fetches config from a tvbox address',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final requested = <String>[];
    TvboxImportPlan? result;
    await tester.pumpWidget(
      importHost((context) async {
        result = await showTvboxImportDialog(
          context,
          fetcher: (url) async {
            requested.add(url);
            return _config;
          },
        );
      }),
    );
    await tester.tap(find.byKey(const Key('open-import')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const ValueKey('tvbox-import-input')),
      'https://tvbox.example.com/api.json',
    );
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-parse')));
    await tester.pumpAndSettle();
    expect(requested, ['https://tvbox.example.com/api.json']);
    expect(find.textContaining('可导入：2 个站源 · 2 个直播源'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('tvbox-import-confirm')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    expect(result!.sites, hasLength(2));
    expect(result!.liveSources, hasLength(2));
  });

  testWidgets('m3u subscription address is recognised without fetching',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    var fetched = 0;
    TvboxImportPlan? result;
    await tester.pumpWidget(
      importHost((context) async {
        result = await showTvboxImportDialog(
          context,
          fetcher: (url) async {
            fetched++;
            return _config;
          },
        );
      }),
    );
    await tester.tap(find.byKey(const Key('open-import')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const ValueKey('tvbox-import-input')),
      'https://live.example.com/playlist.m3u8',
    );
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-parse')));
    await tester.pumpAndSettle();
    expect(fetched, 0, reason: '订阅链接无需拉取即可识别');
    expect(find.textContaining('可导入：0 个站源 · 1 个直播源'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('tvbox-import-confirm')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    expect(result!.sites, isEmpty);
    expect(
      result!.liveSources.single.url,
      'https://live.example.com/playlist.m3u8',
    );
  });

  testWidgets('fetch failure falls back to an offline single site',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    TvboxImportPlan? result;
    await tester.pumpWidget(
      importHost((context) async {
        result = await showTvboxImportDialog(
          context,
          fetcher: (url) async =>
              throw const TvboxConfigException('地址返回 HTTP 404'),
        );
      }),
    );
    await tester.tap(find.byKey(const Key('open-import')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const ValueKey('tvbox-import-input')),
      'https://cms.example.com/api.php/provide/vod/?ac=list',
    );
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-parse')));
    await tester.pumpAndSettle();
    // 拉取失败不再直接报错，而是回落为站点根地址离线添加。
    expect(find.byKey(const ValueKey('tvbox-import-error')), findsNothing);
    expect(find.textContaining('可导入：1 个站源 · 0 个直播源'), findsOneWidget);
    expect(find.textContaining('离线添加'), findsOneWidget);
    // 单站点回落提供分类选择器，默认短剧类。
    expect(
      find.byKey(const ValueKey('tvbox-import-fallback-category')),
      findsOneWidget,
    );
    await tester.tap(find.text('视频类'));
    await tester.pump();

    await tester.tap(find.byKey(const ValueKey('tvbox-import-confirm')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    expect(result!.sites, hasLength(1));
    expect(result!.sites.single.url, 'https://cms.example.com');
    expect(result!.sites.single.name, 'cms.example.com');
    expect(result!.sites.single.category, 'video');
  });

  testWidgets('fallback picker offers huangguo and keeps content category',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    TvboxImportPlan? result;
    await tester.pumpWidget(
      importHost((context) async {
        result = await showTvboxImportDialog(
          context,
          fetcher: (url) async =>
              throw const TvboxConfigException('地址返回 HTTP 404'),
        );
      }),
    );
    await tester.tap(find.byKey(const Key('open-import')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const ValueKey('tvbox-import-input')),
      'https://cms.example.com/api.php/provide/vod/?ac=list',
    );
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-parse')));
    await tester.pumpAndSettle();
    // 选择器与管理页「修改分类」同四档：三种内容类型 + 黄果类。
    expect(find.byKey(const ValueKey('tvbox-import-fallback-category')),
        findsOneWidget);
    expect(find.text('黄果类'), findsOneWidget);
    // 先选视频类再选黄果类：分区覆盖生效，底层内容类型保持视频类。
    await tester.tap(find.text('视频类'));
    await tester.pump();
    await tester.tap(find.text('黄果类'));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-confirm')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    expect(result!.sites.single.section, 'huangguo');
    expect(result!.sites.single.category, 'video');
  });

  testWidgets('non-tvbox response falls back to the input address as a site',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    TvboxImportPlan? result;
    await tester.pumpWidget(
      importHost((context) async {
        result = await showTvboxImportDialog(
          context,
          // 取回的内容是合法 JSON 但不是 TVBox 配置（常见于直接填 CMS 接口）。
          fetcher: (url) async => '{"foo": "bar"}',
        );
      }),
    );
    await tester.tap(find.byKey(const Key('open-import')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const ValueKey('tvbox-import-input')),
      'https://cms.example.com/api.php/provide/vod/',
    );
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-parse')));
    await tester.pumpAndSettle();
    expect(find.textContaining('可导入：1 个站源 · 0 个直播源'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('tvbox-import-confirm')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    expect(result!.sites.single.url, 'https://cms.example.com');
    expect(result!.sites.single.category, 'shortDrama');
  });

  test('fallback helpers reject invalid input', () {
    expect(liveSubscriptionPlan('not-a-url'), isNull);
    expect(liveSubscriptionPlan('https://a.example.com/tvbox.json'), isNull);
    expect(
      liveSubscriptionPlan('https://a.example.com/live.m3u'),
      isNotNull,
    );
    expect(cmsSitePlan('ftp://a.example.com'), isNull);
    expect(cmsSitePlan('https://a.example.com/api.php/provide/vod/'),
        isNotNull);
    // 完整接口地址会归一化为站点根，避免核心拼出双段路径。
    expect(
      cmsSitePlan('https://a.example.com/api.php/provide/vod/')
          ?.sites
          .single
          .url,
      'https://a.example.com',
    );
  });

  test('local category is not selectable when adding a source by hand', () {
    expect(CustomSourceSpec.categories, isNot(contains('local')));
    expect(CustomSourceSpec.categories, containsAll(<String>['shortDrama', 'video', 'adult']));
  });

  test('fallback plan carries huangguo section override with content category', () async {
    // 选黄果类只改界面分区：底层内容类型保持所选值，导入后与管理页
    // 「修改分类」的 section 覆盖口径一致。
    final plan = cmsSitePlan(
      'https://a.example.com',
      category: 'video',
      section: 'huangguo',
    );
    expect(plan?.sites.single.section, 'huangguo');
    expect(plan?.sites.single.category, 'video');

    final store = await buildStore();
    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan!,
    );
    expect(outcome.sitesAdded, 1);
    final spec = store.customSources.single;
    expect(spec.section, 'huangguo');
    expect(spec.category, 'video');
    // 非黄果类选择不产生分区覆盖。
    final plain = cmsSitePlan('https://b.example.com', category: 'shortDrama');
    expect(plain?.sites.single.section, '');
  });

  test('local package sites land in the local category', () async {
    final store = await buildStore();
    final plan = TvboxConfigParser.parse(_config, localPackage: true);
    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan,
    );
    expect(outcome.sitesAdded, 2);
    expect(store.customSources.every((source) => source.localPackage), isTrue);

    final spec = store.customSources.first;
    final site = SourceSite.byId(spec.id)!;
    expect(site.category, SourceCategory.local);
    expect(site.isLocalSource, isTrue);
    expect(store.customSources.where((s) => s.toSourceSite().isLocalSource),
        hasLength(2));

    // 下发给 Go 核心的 payload 不带本机标记，category 仍是解析出的真实类型。
    final payload = spec.toPayload();
    expect(payload.containsKey('localPackage'), isFalse);
    expect(payload['category'], 'video');

    // 持久化往返保留标记，重启后仍归本地类。
    final restored = CustomSourceSpec.fromJson(spec.toJson());
    expect(restored, isNotNull);
    expect(restored!.localPackage, isTrue);
    expect(restored.sourceCategory, SourceCategory.local);
  });

  testWidgets('import dialog accepts a local config file package',
      (tester) async {
    tester.view.physicalSize = const Size(1200, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    TvboxImportPlan? result;
    await tester.pumpWidget(
      importHost((context) async {
        result = await showTvboxImportDialog(
          context,
          fileLoader: () async => const TvboxConfigFile(
            name: 'mybox.json',
            content: _config,
          ),
        );
      }),
    );
    await tester.tap(find.byKey(const Key('open-import')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('tvbox-import-pick-file')));
    await tester.pumpAndSettle();
    expect(
      find.byKey(const ValueKey('tvbox-import-local-source')),
      findsOneWidget,
    );
    expect(find.textContaining('mybox.json'), findsOneWidget);
    expect(find.textContaining('可导入：2 个站源 · 2 个直播源'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('tvbox-import-confirm')));
    await tester.pumpAndSettle();
    expect(result, isNotNull);
    expect(result!.localPackage, isTrue);
    expect(result!.sites, hasLength(2));
  });

  test('ext url sites download their rule file before being added', () async {
    final store = await buildStore();
    final plan = TvboxConfigParser.parse(
      jsonEncode({
        'sites': [
          {
            'key': 'xbpq1',
            'name': '网址规则站',
            'api': 'csp_XBPQ',
            'ext': 'https://rules.example.com/abc.json',
          },
        ],
      }),
    );
    final requestedUrls = <String>[];
    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan,
      // 替身下载器：返回带「主页url」的规则，验证站点地址被覆盖。
      fetchExt: (url) {
        requestedUrls.add(url);
        return Future.value(
          jsonEncode({
            '主页url': 'https://real.example.com',
            '分类url': 'https://real.example.com/type',
            '数组': '\$["list"]',
          }),
        );
      },
    );
    expect(outcome.sitesAdded, 1);
    expect(requestedUrls, ['https://rules.example.com/abc.json']);
    final spec = store.customSources.single;
    expect(spec.url, 'https://real.example.com');
    expect(spec.rule, isNotEmpty);
    expect(jsonDecode(spec.rule)['主页url'], 'https://real.example.com');
    // 下发 Go 核心的 payload 携带规则字段。
    expect(spec.toPayload()['rule'], spec.rule);
  });

  test('failed ext downloads are skipped with an error, not added', () async {
    final store = await buildStore();
    final plan = TvboxConfigParser.parse(
      jsonEncode({
        'sites': [
          {
            'key': 'xbpq1',
            'name': '坏规则站',
            'api': 'csp_XBPQ',
            'ext': 'https://rules.example.com/broken.json',
          },
        ],
      }),
    );
    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan,
      fetchExt: (_) => Future.value('not-json'),
    );
    expect(outcome.sitesAdded, 0);
    expect(outcome.errors, hasLength(1));
    expect(outcome.errors.single, contains('坏规则站'));
    expect(store.customSources, isEmpty);
  });

  test('drpy script url sites download their script before being added',
      () async {
    final store = await buildStore();
    final plan = TvboxConfigParser.parse(
      jsonEncode({
        'sites': [
          {
            'key': 'drpy1',
            'name': '脚本网址站',
            'api': 'csp_drpy',
            'ext': 'https://scripts.example.com/drpy/demo.js',
          },
        ],
      }),
    );
    final requestedUrls = <String>[];
    const scriptBody = 'function home() { return {class: []}; }';
    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan,
      // 替身下载器：返回带环节函数的脚本正文。
      fetchExt: (url) {
        requestedUrls.add(url);
        return Future.value(scriptBody);
      },
    );
    expect(outcome.sitesAdded, 1);
    expect(requestedUrls, ['https://scripts.example.com/drpy/demo.js']);
    final spec = store.customSources.single;
    expect(spec.script, scriptBody);
    expect(spec.rule, isEmpty);
    // 下发 Go 核心的 payload 携带脚本字段。
    expect(spec.toPayload()['script'], scriptBody);
  });

  test('drpy script downloads without phase functions are skipped', () async {
    final store = await buildStore();
    final plan = TvboxConfigParser.parse(
      jsonEncode({
        'sites': [
          {
            'key': 'drpy1',
            'name': '坏脚本站',
            'api': 'csp_drpy',
            'ext': 'https://scripts.example.com/drpy/broken.js',
          },
        ],
      }),
    );
    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan,
      // 下载到的正文没有 drpy 环节函数：视为无效脚本，跳过该条。
      fetchExt: (_) => Future.value('var x = 1;'),
    );
    expect(outcome.sitesAdded, 0);
    expect(outcome.errors, hasLength(1));
    expect(outcome.errors.single, contains('坏脚本站'));
    expect(store.customSources, isEmpty);
  });

  test('probe blocks unreachable sites and lists them in the outcome',
      () async {
    final store = await buildStore();
    final plan = TvboxConfigParser.parse(jsonEncode({
      'sites': [
        {'key': 'ok1', 'name': '活站', 'api': 'https://ok.example.com/api.php'},
        {'key': 'dead1', 'name': '死站', 'api': 'https://dead.example.com/api.php'},
        {
          'key': 'drpy1',
          'name': '脚本站',
          'api': 'csp_drpy',
          'ext': 'https://scripts.example.com/a.js',
        },
      ],
    }));
    final probed = <String>[];
    Future<Map<String, TvboxSiteProbe>> probe(List<TvboxSite> sites) async {
      probed.addAll([for (final site in sites) site.url]);
      return {
        // 脚本站不参与预检：只探测「地址即站点」的条目（键 = 规范化后的站点地址）。
        'https://ok.example.com':
            const TvboxSiteProbe(state: TvboxProbeState.reachable),
        'https://dead.example.com': const TvboxSiteProbe(
          state: TvboxProbeState.unreachable,
          reason: 'HTTP 502',
        ),
      };
    }

    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan,
      fetchExt: (_) => Future.value('var rule = {title:"x"};'),
      probe: probe,
    );
    expect(probed, ['https://ok.example.com', 'https://dead.example.com'],
        reason: 'drpy 脚本源不参与预检；站点地址按解析后的根地址探测');
    expect(outcome.sitesAdded, 2, reason: '活站与脚本站正常导入');
    expect(outcome.unreachableSites, hasLength(1));
    expect(outcome.unreachableSites.single, contains('死站'));
    expect(outcome.unreachableSites.single, contains('HTTP 502'));
    expect(
      [for (final source in store.customSources) source.name],
      isNot(contains('死站')),
    );
    expect(outcome.summary, contains('失联 1 个'));
  });

  test('probe defaults to null so tests and file imports stay offline',
      () async {
    final store = await buildStore();
    final plan = TvboxConfigParser.parse(jsonEncode({
      'sites': [
        {'key': 'a1', 'name': '任意站', 'api': 'https://x.example.com/api.php'},
      ],
    }));
    final outcome = await applyTvboxImport(
      store: store,
      publish: (_) async {},
      plan: plan,
    );
    expect(outcome.sitesAdded, 1, reason: '未开启预检时不做网络探测');
  });
}
