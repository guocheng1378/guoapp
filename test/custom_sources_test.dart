import 'dart:convert';

import 'package:duanju_app/custom_sources.dart';
import 'package:duanju_app/local_snapshot.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

final _idPattern = RegExp(r'^custom-[0-9a-f]{12}$');

Future<LocalStore> _buildStore([
  Map<String, Object> initial = const {},
]) async {
  SharedPreferences.setMockInitialValues(initial);
  final store = LocalStore(await SharedPreferences.getInstance());
  addTearDown(store.dispose);
  return store;
}

void main() {
  setUp(() {
    // SourceSite._customSites 是进程级静态注册表，测试间先清空防串扰。
    SourceSite.registerCustomSites(const []);
  });

  test('corrupted customSources stays read-only instead of being overwritten',
      () async {
    final store = await _buildStore({'customSources': '{broken'});
    expect(store.customSources, isEmpty);

    // 写入必须被拒：否则一次新增/删除就会用空表覆盖用户手写的站源。
    await expectLater(
      store.addCustomSource(name: '新源', url: 'https://new.example.com'),
      throwsA(isA<StateError>()),
    );

    final prefs = await SharedPreferences.getInstance();
    expect(
      prefs.getString('customSources'),
      '{broken',
      reason: '解析失败时原文必须保留，留给备份恢复',
    );
  });

  group('CustomSourceSpec.normalizeCategory 分类自动归一', () {
    test('标准值直接认', () {
      expect(CustomSourceSpec.normalizeCategory('video', '随便'), 'video');
      expect(CustomSourceSpec.normalizeCategory('shortDrama', '随便'), 'shortDrama');
      expect(CustomSourceSpec.normalizeCategory('adult', '随便'), 'adult');
    });

    test('常见别名归一（movie/电影/影视/duanju/r18…）', () {
      expect(CustomSourceSpec.normalizeCategory('movie', '随便'), 'video');
      expect(CustomSourceSpec.normalizeCategory('电影', '随便'), 'video');
      expect(CustomSourceSpec.normalizeCategory('影视', '随便'), 'video');
      expect(CustomSourceSpec.normalizeCategory('duanju', '随便'), 'shortDrama');
      expect(CustomSourceSpec.normalizeCategory('r18', '随便'), 'adult');
      expect(CustomSourceSpec.normalizeCategory(' MOVIE ', '随便'), 'video');
    });

    test('字段认不出按名称关键词猜', () {
      expect(CustomSourceSpec.normalizeCategory(null, '爱看机器人影视'), 'video');
      expect(CustomSourceSpec.normalizeCategory('未知类型', '某某短剧库'), 'shortDrama');
      expect(CustomSourceSpec.normalizeCategory('', '某福利站'), 'adult');
    });

    test('全缺回落短剧（与 Go 端默认一致）', () {
      expect(CustomSourceSpec.normalizeCategory(null, '某某站'), 'shortDrama');
    });

    test('fromJson 非标准 category 归一后入 spec', () {
      final spec = CustomSourceSpec.fromJson({
        'id': 'custom-a1b2c3d4e5f6',
        'name': '爱看机器人影视',
        'url': 'https://example.com',
        'category': 'movie',
      });
      expect(spec, isNotNull);
      expect(spec!.category, 'video');
      expect(spec.sourceCategory, SourceCategory.video);
    });
  });

  group('CustomSourceSpec.validate', () {
    test('accepts a valid maccms source', () {
      expect(
        CustomSourceSpec.validate(
          name: '我的源',
          url: 'https://api.example.com/provide/vod/',
          category: 'video',
          typeId: '1',
        ),
        isNull,
      );
      // LocalStore.addCustomSource 才有分类缺省值；validate 侧必填。
      expect(
        CustomSourceSpec.validate(
          name: '我的源',
          url: 'http://api.example.com/at/xml.php',
          category: 'shortDrama',
        ),
        isNull,
      );
    });

    test('rejects blank or oversized names', () {
      expect(
        CustomSourceSpec.validate(
          name: '  ',
          url: 'https://a.com/vod',
          category: 'shortDrama',
        ),
        '请填写站源名称',
      );
      expect(
        CustomSourceSpec.validate(
          name: 'x' * 33,
          url: 'https://a.com/vod',
          category: 'shortDrama',
        ),
        '站源名称不能超过 32 个字符',
      );
    });

    test('rejects urls without http(s) scheme or host', () {
      const invalid = {
        '缺少协议': 'api.example.com/provide/vod/',
        '不支持 ftp': 'ftp://api.example.com/vod',
        '没有主机': 'https:///vod',
        '空地址': '',
      };
      for (final url in invalid.values) {
        expect(
          CustomSourceSpec.validate(
            name: '源',
            url: url,
            category: 'shortDrama',
          ),
          '请填写合法的 http(s) 站源地址',
          reason: 'url=[$url] 应被拒绝',
        );
      }
    });

    test('rejects unknown category', () {
      expect(
        CustomSourceSpec.validate(
          name: '源',
          url: 'https://a.com/vod',
          category: 'movie',
        ),
        '请选择站源分类',
      );
    });

    test('rejects malformed type ids', () {
      expect(
        CustomSourceSpec.validate(
          name: '源',
          url: 'https://a.com/vod',
          category: 'shortDrama',
          typeId: '动作 1',
        ),
        '分类 ID 仅支持字母数字下划线短横线（不超过 32 位）',
      );
      expect(
        CustomSourceSpec.validate(
          name: '源',
          url: 'https://a.com/vod',
          category: 'shortDrama',
          typeId: 't' * 33,
        ),
        '分类 ID 仅支持字母数字下划线短横线（不超过 32 位）',
      );
      // 合法 typeId。
      expect(
        CustomSourceSpec.validate(
          name: '源',
          url: 'https://a.com/vod',
          category: 'shortDrama',
          typeId: 'type_20-1',
        ),
        isNull,
      );
    });
  });

  group('CustomSourceSpec identity', () {
    test('idFor derives a stable custom id from the url', () {
      final id = CustomSourceSpec.idFor('https://api.example.com/vod');
      expect(_idPattern.hasMatch(id), isTrue, reason: 'id=$id');
      expect(
        CustomSourceSpec.idFor('https://api.example.com/vod'),
        id,
        reason: '同一地址必须得到同一 ID（去重依据）',
      );
      expect(
        CustomSourceSpec.idFor('https://api.example.com/vod2'),
        isNot(id),
      );
    });
  });

  group('CustomSourceSpec json', () {
    test('toJson/toPayload round-trips through fromJson', () {
      const spec = CustomSourceSpec(
        id: 'custom-0123456789ab',
        name: '本地源',
        url: 'https://api.example.com/provide/vod/',
        category: 'video',
        typeId: '20',
      );
      final restored = CustomSourceSpec.fromJson(jsonDecode(jsonEncode(spec)));
      expect(restored, isNotNull);
      expect(restored!.id, spec.id);
      expect(restored.name, spec.name);
      expect(restored.url, spec.url);
      expect(restored.category, spec.category);
      expect(restored.typeId, spec.typeId);
      expect(restored.toPayload(), spec.toJson());
    });

    test('section 持久化往返：toJson 带 section，toPayload 不下发', () {
      const spec = CustomSourceSpec(
        id: 'custom-0123456789ab',
        name: '分区源',
        url: 'https://api.example.com/provide/vod/',
        category: 'video',
        section: 'huangguo',
      );
      final restored = CustomSourceSpec.fromJson(jsonDecode(jsonEncode(spec)));
      expect(restored, isNotNull);
      expect(restored!.section, 'huangguo');
      expect(restored.category, 'video');
      // section 只落本机盘，不下发 Go 核心。
      expect(spec.toJson()['section'], 'huangguo');
      expect(spec.toPayload().containsKey('section'), isFalse);
      // 非法 section 一律回落按 category 归类。
      final fallback = CustomSourceSpec.fromJson({
        'id': 'custom-0123456789ab',
        'name': '分区源',
        'url': 'https://api.example.com/provide/vod/',
        'category': 'video',
        'section': 'local',
      });
      expect(fallback!.section, '');
    });

    test('fromJson rejects malformed rows', () {
      expect(CustomSourceSpec.fromJson(null), isNull);
      expect(CustomSourceSpec.fromJson('custom-1'), isNull);
      expect(CustomSourceSpec.fromJson(<String, String>{}), isNull);
      expect(
        CustomSourceSpec.fromJson({'name': '源', 'url': 'https://a.com'}),
        isNull,
      );
      expect(
        CustomSourceSpec.fromJson({
          'id': 'official-x',
          'name': '源',
          'url': 'https://a.com',
        }),
        isNull,
        reason: '非 custom- 前缀的 ID 一律拒绝',
      );
      expect(
        CustomSourceSpec.fromJson({
          'id': 'custom-0123456789ab',
          'name': '   ',
          'url': 'https://a.com',
        }),
        isNull,
      );
    });

    test('fromJson falls back to defaults for bad optional fields', () {
      final spec = CustomSourceSpec.fromJson({
        'id': 'custom-0123456789ab',
        'name': '源',
        'url': 'https://a.com',
        'category': 42,
        'typeId': 20,
      });
      expect(spec, isNotNull);
      expect(spec!.category, 'shortDrama');
      expect(spec.typeId, '');
    });

    test('toSourceSite carries the category override', () {
      const adult = CustomSourceSpec(
        id: 'custom-0123456789ab',
        name: '成人源',
        url: 'https://a.com/vod',
        category: 'adult',
      );
      final site = adult.toSourceSite();
      expect(site.id, adult.id);
      expect(site.category, SourceCategory.adult);
      expect(site.isAdultSource, isTrue);
      expect(site.isShortDrama, isFalse);
    });

    test('script field round-trips and marks the spec as a drpy source', () {
      const spec = CustomSourceSpec(
        id: 'custom-0123456789ab',
        name: '脚本源',
        url: 'https://scripts.example.com',
        script: 'function home() { return {class: []}; }',
      );
      final restored = CustomSourceSpec.fromJson(jsonDecode(jsonEncode(spec)));
      expect(restored, isNotNull);
      expect(restored!.script, spec.script);
      // 下发 Go 核心的 payload 携带脚本字段；规则字段保持为空。
      expect(spec.toPayload()['script'], spec.script);
      expect(spec.toPayload().containsKey('rule'), isFalse);
      // 站源描述区分 drpy 脚本源。
      expect(spec.toSourceSite().description, contains('drpy'));
    });
  });

  group('LocalStore updateCustomSourceClassification 改分类', () {
    test('改分类后落盘并即时可见，非法分类报错', () async {
      final store = await _buildStore();
      await store.addCustomSource(
        name: '爱看机器人',
        url: 'https://example.com/aikan',
        category: 'shortDrama',
      );
      final id = CustomSourceSpec.idFor('https://example.com/aikan');

      await store.updateCustomSourceClassification(
        id,
        category: 'video',
        section: '',
      );
      expect(
        store.customSources.firstWhere((s) => s.id == id).category,
        'video',
      );
      expect(
        store.customSources.firstWhere((s) => s.id == id).sourceCategory,
        SourceCategory.video,
      );

      // 非法分类拒绝且不落盘。
      await expectLater(
        store.updateCustomSourceClassification(
          id,
          category: 'movie',
          section: '',
        ),
        throwsA(isA<StateError>()),
      );
      expect(
        store.customSources.firstWhere((s) => s.id == id).category,
        'video',
      );
    });

    test('copyWithClassification 只改归类，其余字段原样', () {
      final spec = CustomSourceSpec(
        id: 'custom-a1b2c3d4e5f6',
        name: '测试源',
        url: 'https://example.com',
        category: 'shortDrama',
        typeId: '1',
        agent: 'UA',
        headers: const {'X-A': 'b'},
        rule: '{}',
      );
      final next = spec.copyWithClassification('video', '');
      expect(next.category, 'video');
      expect(next.section, '');
      expect(next.name, '测试源');
      expect(next.typeId, '1');
      expect(next.agent, 'UA');
      expect(next.headers, {'X-A': 'b'});
      expect(next.rule, '{}');
      expect(next.localPackage, isFalse);
      expect(next.script, '');
    });

    test('黄果类分区：只改界面分区，底层内容类型不变', () async {
      final store = await _buildStore();
      await store.addCustomSource(
        name: '爱看机器人',
        url: 'https://example.com/aikan2',
        category: 'shortDrama',
      );
      final id = CustomSourceSpec.idFor('https://example.com/aikan2');

      await store.updateCustomSourceClassification(
        id,
        category: 'shortDrama',
        section: 'huangguo',
      );
      final spec = store.customSources.firstWhere((s) => s.id == id);
      // 底层内容类型不变，界面分区强制黄果类。
      expect(spec.category, 'shortDrama');
      expect(spec.section, 'huangguo');
      expect(spec.sourceCategory, SourceCategory.shortDrama);
      final site = spec.toSourceSite();
      expect(site.classKey, 'huangguo');
      expect(SourceSite.classLabel(site.classKey), '黄果类');

      // 非法分区拒绝且不落盘。
      await expectLater(
        store.updateCustomSourceClassification(
          id,
          category: 'shortDrama',
          section: 'local',
        ),
        throwsA(isA<StateError>()),
      );
      expect(
        store.customSources.firstWhere((s) => s.id == id).section,
        'huangguo',
      );
    });

    test('黄果类分区跟随受限口径：移入后默认关闭需解锁', () async {
      final store = await _buildStore();
      await store.addCustomSource(
        name: '爱看机器人',
        url: 'https://example.com/aikan3',
        category: 'shortDrama',
      );
      final id = CustomSourceSpec.idFor('https://example.com/aikan3');
      // 移入前按内容类型归类，不受限。
      expect(SourceSite.isRestricted(id), isFalse);

      await store.updateCustomSourceClassification(
        id,
        category: 'shortDrama',
        section: 'huangguo',
      );
      // 移入黄果类分区后与模块同口径：界面隐藏 + 开启需管理员密码，
      // 否则未解锁用户能在黄果类分区看到自定义源，口径分裂。
      expect(SourceSite.isRestricted(id), isTrue);
    });
  });

  group('LocalStore custom sources', () {
    test('admin can add a source and it registers into SourceSite', () async {
      final store = await _buildStore();
      final before = SourceSite.values.length;
      await store.addCustomSource(
        name: '本地视频源',
        url: 'https://api.example.com/provide/vod/',
        category: 'video',
        typeId: '20',
      );

      expect(store.customSources, hasLength(1));
      final spec = store.customSources.single;
      expect(spec.name, '本地视频源');
      expect(spec.url, 'https://api.example.com/provide/vod/');
      expect(spec.category, 'video');
      expect(spec.typeId, '20');
      expect(_idPattern.hasMatch(spec.id), isTrue, reason: 'id=${spec.id}');

      // 站源菜单/管理页/授权等消费方通过注册表自动感知。
      expect(SourceSite.customSites, hasLength(1));
      expect(SourceSite.values.length, before + 1);
      expect(SourceSite.isAvailable(spec.id), isTrue);
      expect(SourceSite.isKnown(spec.id), isTrue);
      final site = SourceSite.byId(spec.id);
      expect(site, isNotNull);
      expect(site!.name, '本地视频源');
      expect(site.category, SourceCategory.video);
      // 非成人分类不受限。
      expect(SourceSite.isRestricted(spec.id), isFalse);
    });

    test('invalid spec is rejected without mutating state', () async {
      final store = await _buildStore();
      await expectLater(
        store.addCustomSource(
          name: '坏源',
          url: 'api.example.com/provide/vod/',
          category: 'video',
        ),
        throwsA(
          isA<StateError>().having(
            (error) => error.message,
            'message',
            '请填写合法的 http(s) 站源地址',
          ),
        ),
      );
      expect(store.customSources, isEmpty);
      expect(SourceSite.customSites, isEmpty);
    });

    test('duplicate url is rejected after trimming', () async {
      final store = await _buildStore();
      await store.addCustomSource(
        name: '源一',
        url: 'https://api.example.com/provide/vod/',
      );
      await expectLater(
        store.addCustomSource(
          name: '源二',
          url: '  https://api.example.com/provide/vod/  ',
        ),
        throwsA(
          isA<StateError>().having(
            (error) => error.message,
            'message',
            '该站源地址已添加',
          ),
        ),
      );
      expect(store.customSources, hasLength(1));
    });

    test('enforces the 16-source cap', () async {
      final store = await _buildStore();
      for (var i = 0; i < CustomSourceSpec.maxSources; i++) {
        await store.addCustomSource(
          name: '源$i',
          url: 'https://src$i.example.com/provide/vod/',
        );
      }
      expect(store.customSources, hasLength(CustomSourceSpec.maxSources));
      await expectLater(
        store.addCustomSource(
          name: '超出',
          url: 'https://overflow.example.com/provide/vod/',
        ),
        throwsA(
          isA<StateError>().having(
            (error) => error.message,
            'message',
            '自定义站源最多 ${CustomSourceSpec.maxSources} 个',
          ),
        ),
      );
      expect(store.customSources, hasLength(CustomSourceSpec.maxSources));
    });

    test('remove is idempotent and unregisters the site', () async {
      final store = await _buildStore();
      await store.addCustomSource(
        name: '源一',
        url: 'https://api.example.com/provide/vod/',
      );
      final id = store.customSources.single.id;

      await store.removeCustomSource(id);
      expect(store.customSources, isEmpty);
      expect(SourceSite.customSites, isEmpty);
      expect(SourceSite.isAvailable(id), isFalse);
      expect(SourceSite.byId(id), isNull);

      // 重复删除同一 ID 静默成功。
      await store.removeCustomSource(id);
      expect(store.customSources, isEmpty);
    });

    test('adult category source becomes restricted', () async {
      final store = await _buildStore();
      await store.addCustomSource(
        name: '成人源',
        url: 'https://adult.example.com/provide/vod/',
        category: 'adult',
      );
      await store.addCustomSource(
        name: '短剧源',
        url: 'https://short.example.com/provide/vod/',
      );

      final restricted = store.customSources.singleWhere(
        (source) => source.category == 'adult',
      );
      final normal = store.customSources.singleWhere(
        (source) => source.category == 'shortDrama',
      );
      expect(SourceSite.isRestricted(restricted.id), isTrue);
      expect(SourceSite.isRestricted(normal.id), isFalse);
      expect(SourceSite.byId(restricted.id)!.isAdultSource, isTrue);
    });

    test('non-admin cannot add or remove custom sources', () async {
      final store = await _buildStore();
      await store.saveProfile(
        id: 'default',
        name: '管理员',
        sources: ['hongguo'],
        download: true,
        pin: '123456',
      );
      await store.saveProfile(
        name: 'child',
        sources: ['hongguo'],
        download: true,
      );
      final child = store.profiles.firstWhere((profile) => !profile.admin);
      await store.switchProfile(child.id);

      await expectLater(
        store.addCustomSource(
          name: '越权源',
          url: 'https://api.example.com/provide/vod/',
        ),
        throwsA(
          isA<StateError>().having(
            (error) => error.message,
            'message',
            '仅管理员可以修改此设置',
          ),
        ),
      );
      await expectLater(
        store.removeCustomSource('custom-0123456789ab'),
        throwsA(isA<StateError>()),
      );
      expect(store.customSources, isEmpty);
    });

    test('custom sources survive a restart', () async {
      final prefs = await _preparePrefs();
      final store = LocalStore(await SharedPreferences.getInstance());
      addTearDown(store.dispose);
      await store.addCustomSource(
        name: '源一',
        url: 'https://one.example.com/provide/vod/',
        category: 'video',
        typeId: '1',
      );
      await store.addCustomSource(
        name: '源二',
        url: 'https://two.example.com/provide/vod/',
      );
      // 快照以单键 blob 落盘（localSnapshot.v1），customSources 在其内。
      final raw = prefs.getString(LocalSnapshot.storageKey);
      expect(raw, isNotNull);

      // 模拟重启：把落盘快照整体作为初始值重建 LocalStore。
      final restored = await _buildStore({LocalSnapshot.storageKey: raw!});
      expect(restored.customSources, hasLength(2));
      expect(restored.customSources[0].name, '源一');
      expect(restored.customSources[0].category, 'video');
      expect(restored.customSources[1].name, '源二');
      // 注册表在启动加载时同步恢复。
      expect(SourceSite.customSites, hasLength(2));
      expect(
        SourceSite.isAvailable(restored.customSources[0].id),
        isTrue,
      );
      // 损坏条目被防御性跳过而不是让启动失败。
      final broken = await _buildStore({
        'customSources': jsonEncode([
          store.customSources[0].toJson(),
          {'id': 'bad'},
          'not-a-map',
        ]),
      });
      expect(broken.customSources, hasLength(1));
    });
  });
}

Future<SharedPreferences> _preparePrefs() async {
  SharedPreferences.setMockInitialValues(<String, Object>{});
  return SharedPreferences.getInstance();
}
