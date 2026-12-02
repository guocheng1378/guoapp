import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'custom_sources.dart';
import 'http_headers.dart';
import 'live_source_entry.dart';
import 'local_profiles.dart';
import 'local_snapshot.dart';
import 'local_snapshot_files.dart';
import 'models.dart';
import 'player_skip_marks.dart';
import 'playback_preferences.dart';
import 'personalization_preferences.dart';
import 'download_preferences.dart';
import 'catalog_sort.dart';
import 'follow_state.dart';
import 'hongguo_series.dart';
import 'lan_sync_models.dart';
import 'ui_scale.dart';

part 'local_store_sync.dart';

/// 观看历史落盘/内存上限（updatedAt 降序取前 N）。
const int _watchHistoryLimit = 300;

class LocalStore extends ChangeNotifier {
  LocalStore(this.preferences, {SnapshotFiles? files})
    : files = files ?? createDefaultSnapshotFiles() {
    _initialize();
  }

  final SharedPreferences preferences;

  /// 剧库重键（收藏/历史等大块数据）的文件层。生产传入指向应用支持目录的
  /// [DirectorySnapshotFiles]；测试注入 [MemorySnapshotFiles] 或临时目录实现。
  final SnapshotFiles files;
  LocalSnapshot? _snapshot;
  LanDocument? _lanDocumentCache;
  int _lanRevision = 0;
  int _lanUrgentRevision = 0;
  int get lanRevision => _lanRevision;
  int get lanUrgentRevision => _lanUrgentRevision;
  final Map<String, WatchEntry> _history = {};
  // per-episode 续播进度：dramaId → (集号 → 进度)。恢复点不再只认
  // 「最后一集」，换集/回头重看互不覆盖（见 episodeWatched）。
  final Map<String, Map<String, EpisodeProgress>> _episodeProgress = {};
  final Map<String, Drama> _favorites = {};
  final Map<String, FollowState> _followStates = {};
  // 后台追剧检查记录（FollowUpdater 轮转/去重/退避的依据），按用户隔离。
  final Map<String, FollowCheck> _followChecks = {};
  final Map<String, Drama> _seriesCandidates = {};
  final Map<String, bool> _sourceSwitches = {};
  final List<LiveSourceEntry> _liveSources = [];
  final List<CustomSourceSpec> _customSources = [];
  Future<void> _writes = Future<void>.value();
  List<LocalProfile> _profiles = [];
  String _current = 'default';
  bool _locked = false;
  bool _disposed = false;
  String? _configurationError;

  /// customSources 原文解析失败：禁止任何写入，否则空表会覆盖用户手写的站源。
  bool _customSourcesBroken = false;
  int _epoch = 0;
  int _failures = 0;
  DateTime _retryAfter = DateTime(2000);

  /// 站源使用次数：分组内按使用频率排序（用户 2026-11-18 定调，不再硬排）。
  final Map<String, int> _sourceUsage = {};

  void _loadSourceSwitches() {
    try {
      final raw = _string('sourceSwitches');
      if (raw != null) {
        final decoded = Map<String, bool>.from(jsonDecode(raw) as Map);
        _sourceSwitches.addAll(decoded);
      }
    } catch (_) {
      _sourceSwitches.clear();
    }
  }

  void _loadSourceUsage() {
    try {
      final raw = _string('sourceUsage');
      if (raw == null) return;
      final decoded = jsonDecode(raw);
      if (decoded is! Map) return;
      _sourceUsage.clear();
      for (final entry in decoded.entries) {
        final value = entry.value;
        if (value is int && value > 0) {
          _sourceUsage[entry.key.toString()] = value;
        }
      }
    } catch (_) {
      _sourceUsage.clear();
    }
  }

  /// 站源手动序上限：与上游 guoapp #186 一致，防异常备份撑爆快照。
  static const _sourceOrderLimit = 100;

  /// 站源手动序（管理员拖动产生，设备级全局配置，随备份保存）。
  List<String> _sourceOrder = const [];

  void _loadSourceOrder() {
    try {
      final raw = _string('sourceOrder');
      final decoded = raw == null ? null : jsonDecode(raw);
      if (decoded is! List) {
        _sourceOrder = const [];
        return;
      }
      _sourceOrder = [
        for (final id in decoded)
          if (id is String && id.isNotEmpty) id,
      ];
      if (_sourceOrder.length > _sourceOrderLimit) {
        _sourceOrder = _sourceOrder.sublist(0, _sourceOrderLimit);
      }
    } catch (_) {
      _sourceOrder = const [];
    }
    // 回灌进 SourceSite 静态表：values 立即按手动序输出，菜单/管理页/
    // 筛选无需逐点感知（见 SourceSite.arrange 注释）。
    SourceSite.arrange(_sourceOrder);
  }

  void _initialize() {
    try {
      _snapshot = LocalSnapshot(preferences, files: files);
      // 快照就位后再读站源开关；此前在快照赋值前调用，开关永远读空，
      // 重启后用户显式设置的开/关状态会全部回落到默认值。
      _loadSourceSwitches();
      _loadSourceUsage();
      _loadSourceOrder();
      _loadLiveSources();
      _loadCustomSources();
      final raw = _snapshot!.getString('profiles');
      if (raw == null &&
          (_snapshot!.getString('activeProfile') != null ||
              _snapshot!.values.keys.any(
                (key) => key.startsWith('profile.'),
              ))) {
        throw const FormatException('已有用户配置缺失');
      }
      _profiles = raw == null
          ? [const LocalProfile(id: 'default', name: '管理员', admin: true)]
          : _readProfiles(jsonDecode(raw));
      _current = _snapshot!.getString('activeProfile') ?? 'default';
      if (!_profiles.any((profile) => profile.id == _current)) {
        _current = _profiles.firstWhere((profile) => profile.admin).id;
      }
      _configurationError = null;
      _locked = forceLogin && profile.protected;
      _loadLibrary();
      // 界面缩放：把落盘倍率灌进全局通知器（应用外壳监听它重建）。
      UiScale.current.value = uiScale;
    } catch (_) {
      _block('本地用户配置损坏，已锁定访问。原始记录已保留，请重新读取或从备份恢复。');
    }
  }

  static List<LocalProfile> _readProfiles(dynamic records) {
    final profiles = (records as List)
        .map(
          (row) => LocalProfile.fromJson(Map<String, dynamic>.from(row as Map)),
        )
        .toList();
    if (profiles.isEmpty ||
        profiles.length > 20 ||
        profiles.map((profile) => profile.id).toSet().length !=
            profiles.length ||
        profiles.where((profile) => profile.admin).length != 1 ||
        (profiles.length > 1 &&
            !profiles.firstWhere((profile) => profile.admin).protected)) {
      throw const FormatException('用户配置无效');
    }
    return profiles;
  }

  void _block(String message) {
    _configurationError = message;
    _locked = true;
    _profiles = [
      const LocalProfile(id: 'default', name: '配置待恢复', download: false),
    ];
    _current = 'default';
    _history.clear();
    _favorites.clear();
    _followStates.clear();
    _followChecks.clear();
    _seriesCandidates.clear();
    _epoch++;
  }

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  String? _string(String key) => _snapshot?.getString(key);
  bool? _bool(String key) => _snapshot?.getBool(key);
  String _key(String key, [String? id]) =>
      (id ?? _current) == 'default' ? key : 'profile.${id ?? _current}.$key';
  String? get configurationError => _configurationError;
  List<LocalProfile> get profiles => List.unmodifiable(_profiles);
  LocalProfile get profile =>
      _profiles.firstWhere((profile) => profile.id == _current);
  bool get locked => _locked || _configurationError != null;
  int get profileEpoch => _epoch;
  bool get forceLogin {
    if (_configurationError != null) return true;
    final admin = _profiles.firstWhere((profile) => profile.admin);
    return _bool('forceLogin') ?? admin.protected;
  }

  bool get canDownload => !locked && (profile.admin || profile.download);
  bool allowsSource(String source) =>
      !locked &&
      SourceSite.isAvailable(source) &&
      profile.allows(source) &&
      sourceEnabled(source);
  List<SourceSite> get sources =>
      SourceSite.values.where((site) => allowsSource(site.id)).toList();

  /// 站源使用次数（分组排序依据；随切换站源累加，用户档级持久化）。
  Map<String, int> get sourceUsage => Map.unmodifiable(_sourceUsage);

  /// 记录一次站源使用。分组内按次数降序排列，次数相同保持原顺序。
  Future<void> recordSourceUse(String sourceId) {
    if (sourceId.isEmpty || !SourceSite.isAvailable(sourceId)) {
      return Future.value();
    }
    final epoch = _epoch;
    return _queue(() async {
      if (locked || epoch != _epoch) return;
      final next = {..._sourceUsage};
      next[sourceId] = (next[sourceId] ?? 0) + 1;
      await _commit({_key('sourceUsage'): jsonEncode(next)});
      _sourceUsage
        ..clear()
        ..addAll(next);
      _notify();
    });
  }

  List<SourceSite> get permittedSources => [
    for (final site in SourceSite.values)
      if (!locked && profile.allows(site.id)) site,
  ];

  /// 默认只启用两个核心源：红果（短剧类主力）+ 真果·鉴（视频类主力）。
  /// 其余站源默认关闭，用户在「站源管理」里按需开启——站源菜单保持精简，
  /// 不再一次铺开二十多个源。受限源（黄果系/成人）仍需管理员密码开启。
  static const _defaultEnabledSources = <String>{'hongguo', 'dongpiandi'};

  /// 模块装卸后让界面重新读取站源列表：`SourceSite.values` 是全局静态表，
  /// 模块注册/卸载后不会自动通知，需要显式触发一次重建。
  void refreshSourceSites() => notifyListeners();

  bool sourceEnabled(String source) =>
      _sourceSwitches[source] ??
      (_defaultEnabledSources.contains(source) &&
          !SourceSite.isRestricted(source) &&
          !SourceSite.isLoginRequired(source));

  Future<void> setSourceEnabled(String source, bool enabled) {
    if (!SourceSite.isAvailable(source)) {
      return Future.error(StateError('站源无效'));
    }
    return setSourceSwitches({source: enabled});
  }

  /// 批量写入站源开关（一次提交、一次通知）。忽略当前版本不存在的站源，
  /// 使旧配置里的残留 id 不会污染开关表。
  Future<void> setSourceSwitches(Map<String, bool> values) {
    final clean = <String, bool>{
      for (final entry in values.entries)
        if (SourceSite.isAvailable(entry.key)) entry.key: entry.value,
    };
    final epoch = _epoch;
    return _queue(() async {
      _requireAdmin();
      if (epoch != _epoch) throw StateError('当前用户已变更，请重试');
      final switches = {..._sourceSwitches, ...clean};
      await _commit({'sourceSwitches': jsonEncode(switches)});
      _sourceSwitches.clear();
      _sourceSwitches.addAll(switches);
      _notify();
    });
  }

  /// 站源手动序（只读视图；空列表表示未设置，界面按使用频率/定义序展示）。
  List<String> get sourceOrder => List.unmodifiable(_sourceOrder);

  /// 写入站源手动序（管理员在站源管理页拖动产生）。
  ///
  /// 新序里的 id 必须是当前可用的站源；已有手动序里的残留 id（模块暂时
  /// 卸载）保留原位，重装模块后顺序不丢。重复 id 以首次出现为准，超过
  /// [_sourceOrderLimit] 截断。写入后回灌 [SourceSite.arrange]，菜单/
  /// 管理页/筛选立即跟随（对齐上游 guoapp #186 的 setSourceOrder 语义）。
  Future<void> setSourceOrder(List<String> order) {
    final known = <String>{for (final site in SourceSite.values) site.id};
    final merged = <String>[];
    for (final id in order) {
      final keep = id.isNotEmpty &&
          !merged.contains(id) &&
          (known.contains(id) || _sourceOrder.contains(id));
      if (keep) merged.add(id);
    }
    if (merged.length > _sourceOrderLimit) {
      merged.removeRange(_sourceOrderLimit, merged.length);
    }
    final epoch = _epoch;
    return _queue(() async {
      _requireAdmin();
      if (epoch != _epoch) throw StateError('当前用户已变更，请重试');
      await _commit({'sourceOrder': jsonEncode(merged)});
      _sourceOrder = merged;
      SourceSite.arrange(merged);
      _notify();
    });
  }

  void _loadLiveSources() {
    // 快照仍是单个 JSON 字符串；元素兼容旧版纯 URL 与新版描述对象。
    _liveSources
      ..clear()
      ..addAll(LiveSourceEntry.decodeList(_string('liveSources')));
  }

  /// 旧消费点沿用：只取订阅 URL。
  List<String> get liveSourceUrls =>
      List.unmodifiable([for (final entry in _liveSources) entry.url]);

  /// 完整订阅信息（UA / 请求头 / 内联正文），下发给 Go 核心。
  List<LiveSourceEntry> get liveSourceEntries =>
      List.unmodifiable(_liveSources);

  Future<void> setLiveSourceUrls(List<String> urls) => setLiveSourceEntries([
    for (final url in urls)
      if (url.trim().isNotEmpty) LiveSourceEntry(url: url.trim()),
  ]);

  Future<void> setLiveSourceEntries(List<LiveSourceEntry> entries) {
    final clean = <LiveSourceEntry>[
      for (final entry in entries)
        if (entry.url.trim().isNotEmpty) entry,
    ];
    for (final entry in clean) {
      final error = validateHttpHeaders(
        mergeUserAgent(entry.headers, entry.agent),
      );
      if (error != null) return Future.error(StateError(error));
    }
    final epoch = _epoch;
    return _queue(() async {
      _requireAdmin();
      if (epoch != _epoch) throw StateError('当前用户已变更，请重试');
      await _commit({'liveSources': LiveSourceEntry.encodeList(clean)});
      _liveSources
        ..clear()
        ..addAll(clean);
      _notify();
    });
  }

  void _loadCustomSources() {
    try {
      final raw = _string('customSources');
      if (raw != null) {
        final decoded = jsonDecode(raw) as List;
        final specs = <CustomSourceSpec>[];
        for (final row in decoded) {
          final spec = CustomSourceSpec.fromJson(row);
          if (spec != null) specs.add(spec);
        }
        _customSources
          ..clear()
          ..addAll(specs);
      }
    } catch (_) {
      // 原文损坏时不能把内存里的空表当权威：任何一次新增/删除/备份恢复都会
      // 用空列表覆盖用户手写的站源。这里只锁定写入，原文仍留在快照里等导出
      // 恢复；也不注册空表，避免站源菜单被顺带清空。
      _customSources.clear();
      _customSourcesBroken = true;
      return;
    }
    _syncCustomSites();
  }

  void _syncCustomSites() {
    SourceSite.registerCustomSites([
      for (final source in _customSources) source.toSourceSite(),
    ]);
  }

  /// 自定义站源列表（设备级，上限 16，管理员维护）。
  List<CustomSourceSpec> get customSources => List.unmodifiable(_customSources);

  /// 新增自定义站源：本地校验（与 Go 端同规则）→ 管理员门控 → 提交落盘 →
  /// 注册进 SourceSite（站源菜单/管理页即时可见）。调用方随后应调用
  /// repository.setCustomSources 全量下发 Go 核心。
  Future<void> addCustomSource({
    required String name,
    required String url,
    String category = 'shortDrama',
    String typeId = '',
    String agent = '',
    Map<String, String> headers = const <String, String>{},
    bool localPackage = false,
    String rule = '',
    // drpy 脚本站源：与 rule 互斥，非空时走 Go 侧 drpySource 引擎。
    String script = '',
    // 界面分区覆盖：''（按 category 归类）或 'huangguo'（强制黄果类分区，
    // category 保持内容类型不变），与 updateCustomSourceClassification 口径一致。
    String section = '',
  }) {
    final error = CustomSourceSpec.validate(
      name: name,
      url: url,
      category: category,
      typeId: typeId,
      agent: agent,
      headers: headers,
    );
    if (error != null) {
      return Future.error(StateError(error));
    }
    final cleanName = name.trim();
    final cleanUrl = url.trim();
    if (_customSources.any((source) => source.url == cleanUrl)) {
      return Future.error(StateError('该站源地址已添加'));
    }
    if (_customSources.length >= CustomSourceSpec.maxSources) {
      return Future.error(
        StateError('自定义站源最多 ${CustomSourceSpec.maxSources} 个'),
      );
    }
    final next = [
      ..._customSources,
      CustomSourceSpec(
        id: CustomSourceSpec.idFor(cleanUrl),
        name: cleanName,
        url: cleanUrl,
        category: category,
        typeId: typeId.trim(),
        agent: sanitizeUserAgent(agent),
        headers: parseHttpHeaders(headers),
        localPackage: localPackage,
        rule: rule,
        script: script,
        section: section == 'huangguo' ? 'huangguo' : '',
      ),
    ];
    return _commitCustomSources(next);
  }

  /// 修改自定义站源归类（自动识别兜底不了时的手动纠正口）：category 仅
  /// 接受标准三值；section 仅接受 ''（按 category 归类）或 'huangguo'
  /// （强制黄果类分区，此时 category 保持原内容类型不变）。
  /// 未找到时静默成功保持幂等。调用方随后应调用
  /// repository.setCustomSources 全量下发 Go 核心。
  Future<void> updateCustomSourceClassification(
    String id, {
    required String category,
    required String section,
  }) {
    if (!CustomSourceSpec.categories.contains(category)) {
      return Future.error(StateError('未知的站源分类'));
    }
    if (section != '' && section != 'huangguo') {
      return Future.error(StateError('未知的站源分区'));
    }
    final next = [
      for (final source in _customSources)
        if (source.id == id)
          source.copyWithClassification(category, section)
        else
          source,
    ];
    return _commitCustomSources(next);
  }

  /// 删除自定义站源（未找到时静默成功，保持幂等）。
  Future<void> removeCustomSource(String id) {
    final next = [
      for (final source in _customSources)
        if (source.id != id) source,
    ];
    return _commitCustomSources(next);
  }

  Future<void> _commitCustomSources(List<CustomSourceSpec> next) {
    if (_customSourcesBroken) {
      // 原文解析失败时不允许写：写入会用「内存里的空/残缺表」覆盖原配置。
      return Future.error(StateError('自定义站源配置已损坏，无法写入；请从备份恢复或清空后重建'));
    }
    final epoch = _epoch;
    return _queue(() async {
      _requireAdmin();
      if (epoch != _epoch) throw StateError('当前用户已变更，请重试');
      await _commit({
        'customSources': jsonEncode([
          for (final source in next) source.toJson(),
        ]),
      });
      _customSources
        ..clear()
        ..addAll(next);
      _syncCustomSites();
      _notify();
    });
  }

  /// 配置损坏后的唯一出口：管理员显式清空并解除写入锁定。
  Future<void> clearCustomSources() {
    final epoch = _epoch;
    return _queue(() async {
      _requireAdmin();
      if (epoch != _epoch) throw StateError('当前用户已变更，请重试');
      await _commit({'customSources': jsonEncode(const <Object>[])});
      _customSources.clear();
      _customSourcesBroken = false;
      _syncCustomSites();
      _notify();
    });
  }

  void _loadLibrary() {
    _lanDocumentCache = null;
    _history.clear();
    _episodeProgress.clear();
    _favorites.clear();
    _followStates.clear();
    _followChecks.clear();
    _seriesCandidates.clear();
    if (_configurationError != null) return;
    for (final row in readJsonList(_string(_key('history')))) {
      try {
        final entry = WatchEntry.fromJson(row);
        _history[entry.drama.id] = entry;
      } catch (_) {}
    }
    _loadEpisodeProgress(_string(_key('episodeProgress')));
    for (final row in readJsonList(_string(_key('favorites')))) {
      try {
        final drama = Drama.fromJson(row);
        _favorites[drama.id] = drama;
      } catch (_) {}
    }
    Map<String, dynamic> states = {};
    try {
      states = Map<String, dynamic>.from(
        jsonDecode(_string(_key('followStates')) ?? '{}') as Map,
      );
    } catch (_) {}
    for (final drama in _favorites.values) {
      try {
        _followStates[drama.id] = FollowState.fromJson(
          Map<String, dynamic>.from(states[drama.id] as Map),
        );
      } catch (_) {
        _followStates[drama.id] = FollowState.initial(
          drama,
          _history[drama.id],
        );
      }
    }
    // 追剧检查记录：只保留仍在追的剧（取消追剧即失效），逐条防御解析。
    Map<String, dynamic> checks = {};
    try {
      checks = Map<String, dynamic>.from(
        jsonDecode(_string(_key('followChecks')) ?? '{}') as Map,
      );
    } catch (_) {}
    for (final drama in _favorites.values) {
      final check = FollowCheck.fromJson(checks[drama.id]);
      if (check != null) _followChecks[drama.id] = check;
    }
    for (final row in readJsonList(_string(_key('seriesCandidates')))) {
      try {
        final drama = Drama.fromJson(row);
        if (drama.source == SourceSite.hongguo.id) {
          _seriesCandidates[drama.id] = drama;
        }
      } catch (_) {}
    }
  }

  List<WatchEntry> get history =>
      _history.values
          .where((entry) => allowsSource(entry.drama.source))
          .toList()
        ..sort((a, b) => b.updatedAt.compareTo(a.updatedAt));
  List<Drama> get favorites => _favorites.values
      .where((drama) => allowsSource(drama.source))
      .toList()
      .reversed
      .toList();
  WatchEntry? watched(String id) {
    WatchEntry? entry = _history[id];
    if (entry == null && isFavorite(id)) {
      try {
        entry = lanDocument.records[id]?.watch;
      } catch (_) {}
    }
    return entry != null && allowsSource(entry.drama.source) ? entry : null;
  }

  bool isFavorite(String id) =>
      _favorites[id] != null && allowsSource(_favorites[id]!.source);
  FollowState? following(String id) =>
      isFavorite(id) ? _followStates[id] : null;

  /// 后台追剧检查记录副本（FollowUpdater 读取后原地更新再整体保存）。
  Map<String, FollowCheck> get followChecks => Map.of(_followChecks);

  /// 保存后台追剧检查记录：只保留仍在追的剧，防取消追剧后残留无限增长。
  Future<void> saveFollowChecks(Map<String, FollowCheck> checks, {int? epoch}) {
    final current = epoch ?? _epoch;
    return _queue(() async {
      if (locked || current != _epoch) return;
      final kept = <String, FollowCheck>{
        for (final entry in checks.entries)
          if (_favorites.containsKey(entry.key)) entry.key: entry.value,
      };
      await _commit({
        _key('followChecks'): jsonEncode({
          for (final entry in kept.entries) entry.key: entry.value.toJson(),
        }),
      });
      _loadLibrary();
      _notify();
    });
  }

  List<Drama> seriesDramasFor(Drama anchor) {
    if (!allowsSource(SourceSite.hongguo.id) ||
        anchor.source != SourceSite.hongguo.id) {
      return const [];
    }
    final items = <String, Drama>{};
    for (final drama in _seriesCandidates.values) {
      if (allowsSource(drama.source)) items[drama.id] = drama;
    }
    for (final drama in _favorites.values) {
      if (allowsSource(drama.source)) items[drama.id] = drama;
    }
    for (final entry in _history.values) {
      if (allowsSource(entry.drama.source)) items[entry.drama.id] = entry.drama;
    }
    final notices = <SeriesSeasonNotice>[
      ...?_followStates[anchor.id]?.seriesSeasons.values,
      for (final state in _followStates.values)
        if (state.seriesSeasons.containsKey(anchor.id))
          state.seriesSeasons[anchor.id]!,
    ];
    for (final notice in notices) {
      items.putIfAbsent(
        notice.id,
        () => Drama(
          id: notice.id,
          source: SourceSite.hongguo.id,
          sourceId: notice.id.substring(SourceSite.hongguo.id.length + 1),
          title: notice.title,
        ),
      );
    }
    final current = items.remove(anchor.id) ?? anchor;
    final rest = items.values.toList()
      ..sort((a, b) => naturalTitleCompare(a.title, b.title));
    return [current, ...rest];
  }

  bool get hideVip =>
      _configurationError == null ? _bool(_key('hideVip')) ?? true : true;

  /// 黄果类/成人类站源默认整组隐藏，仅在「关于」浮卡上连点 5 次
  /// 触发彩蛋后显示。设备级全局开关（不随用户档分离）。
  bool get restrictedUnlocked => _configurationError == null
      ? _bool('restrictedUnlocked') ?? false
      : false;
  Future<void> setRestrictedUnlocked(bool value) =>
      _setting('restrictedUnlocked', value);

  /// 真果·鉴「仅官方线路」：开启后站点第三方直连线路一律不参与（没有官方
  /// 票据的集会提示不可播）。设备级全局开关，默认关闭（官方优先 + 三方兜底）。
  bool get dongpiandiOfficialOnly => _configurationError == null
      ? _bool('dongpiandiOfficialOnly') ?? false
      : false;
  Future<void> setDongpiandiOfficialOnly(bool value) =>
      _setting('dongpiandiOfficialOnly', value);

  /// 匿名使用统计开关（设备级，默认开启）：与 UsageStats 共用同一偏好键，
  /// 关闭后桥接层停止计数、启动时也不再上报。见 usage_stats.dart。
  bool get usageStatsEnabled => _configurationError == null
      ? _bool('usage.stats.enabled.v1') ?? true
      : true;
  Future<void> setUsageStatsEnabled(bool value) =>
      _setting('usage.stats.enabled.v1', value);

  /// 模糊封面按源记忆：源 id → 该源是否糊封面（设备级）。
  /// 不同源各记各的：在红果糊着，切到影视工厂不该跟着糊（用户要求）。
  Map<String, bool> get blurCoversBySource {
    if (_configurationError != null) return const {};
    final raw = _string('blurCoversBySource');
    if (raw == null || raw.isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! Map) return const {};
      return {
        for (final entry in decoded.entries)
          if (entry.value is bool) entry.key.toString(): entry.value as bool,
      };
    } catch (_) {
      return const {};
    }
  }

  /// 某个源是否模糊封面。顶栏眼睛按钮与设置里的两个开关已移除，
  /// 改由「已装模块」页按分组统一开关，这里只按源记忆（无记忆即不糊）。
  bool blurCoversFor(String source) => blurCoversBySource[source] ?? false;

  /// 点播线路记忆：`源|剧id` → 用户手动选中的线路显示名。切集时按名字
  /// 对齐线路表沿用用户的选择；官方线自动热切换只对无记忆的剧生效，
  /// 两者互不覆盖（手动选线即接管，重进剧集记忆仍在）。
  Map<String, String> get routeMemoryByDrama {
    if (_configurationError != null) return const {};
    final raw = _string('routeMemoryByDrama');
    if (raw == null || raw.isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! Map) return const {};
      return {
        for (final entry in decoded.entries)
          if (entry.value is String)
            entry.key.toString(): entry.value as String,
      };
    } catch (_) {
      return const {};
    }
  }

  /// 某部剧记住的手动线路名；无记忆返回空串。
  String routeMemoryLabel(String key) => routeMemoryByDrama[key] ?? '';

  Future<void> setRouteMemoryLabel(String key, String label) {
    if (key.isEmpty) return Future.value();
    final epoch = _epoch;
    return _queue(() async {
      if (locked || epoch != _epoch) return;
      final next = {...routeMemoryByDrama, key: label};
      await _commit({'routeMemoryByDrama': jsonEncode(next)});
      _notify();
    });
  }

  Future<void> setBlurCoversFor(String source, bool value) {
    if (source.isEmpty) return Future.value();
    final epoch = _epoch;
    return _queue(() async {
      if (locked || epoch != _epoch) return;
      final next = {...blurCoversBySource, source: value};
      await _commit({'blurCoversBySource': jsonEncode(next)});
      _notify();
    });
  }

  /// 界面缩放倍率（1.0 = 系统默认）。存字符串：本地快照校验只认布尔与
  /// 字符串两类值，用 double 落盘会整份拒绝。
  double get uiScale {
    if (_configurationError != null) return 1;
    final parsed = double.tryParse(_string('uiScale') ?? '');
    if (parsed == null || !parsed.isFinite) return 1;
    return parsed.clamp(0.85, 1.3).toDouble();
  }

  Future<void> setUiScale(double value) {
    final scale = value.isFinite ? value.clamp(0.85, 1.3) : 1.0;
    // 先通知再落盘：调用方（设置页/电视档位）不必各自记得 preview，
    // 界面也不会出现「已经写盘但画面没变」的中间态。
    UiScale.current.value = scale;
    return _setting('uiScale', scale.toStringAsFixed(2));
  }

  /// 电视播放页标题行右侧的实时网速（移植自上游 64688c8），默认开。
  bool get showNetworkSpeed =>
      _configurationError == null ? _bool('showNetworkSpeed') ?? true : true;
  Future<void> setShowNetworkSpeed(bool value) =>
      _setting('showNetworkSpeed', value);

  /// 电视播放页标题行右侧的时钟，默认开。
  bool get showClock =>
      _configurationError == null ? _bool('showClock') ?? true : true;
  Future<void> setShowClock(bool value) => _setting('showClock', value);
  String get displayMode {
    final value = _configurationError == null ? _string('displayMode') : null;
    return {'auto', 'television', 'standard'}.contains(value) ? value! : 'auto';
  }

  String get themeMode {
    final value = _configurationError == null ? _string('themeMode') : null;
    return {'light', 'dark', 'system'}.contains(value) ? value! : 'system';
  }

  bool get autoExport => !locked && (_bool('autoExport') ?? false);
  bool get exportPosters => !locked && (_bool('exportPosters') ?? false);
  String get source {
    if (locked) return '';
    final value = _string(_key('source')) ?? '';
    return sources.any((site) => site.id == value)
        ? value
        : sources.firstOrNull?.id ?? '';
  }

  /// 分组记忆：分组 id（如 `cat-short`/`cat-video`）→ 上次在该分组里
  /// 选中的站源 id。切走再切回分组要回到原来那个源，而不是该组第一个。
  Map<String, String> get groupSources {
    if (locked) return const {};
    final raw = _string(_key('groupSources'));
    if (raw == null || raw.isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! Map) return const {};
      return {
        for (final entry in decoded.entries)
          if (entry.value is String)
            entry.key.toString(): entry.value as String,
      };
    } catch (_) {
      return const {};
    }
  }

  /// 某分组上次选中的站源；不记得（或该源已不可用）返回 null，
  /// 由调用方回落到该组首个可用源。
  String? sourceForGroup(String groupId) {
    final remembered = groupSources[groupId];
    if (remembered == null || !allowsSource(remembered)) return null;
    return remembered;
  }

  Future<void> rememberGroupSource(String groupId, String sourceId) {
    if (groupId.isEmpty) return Future.value();
    final epoch = _epoch;
    return _queue(() async {
      if (locked || epoch != _epoch) return;
      final current = groupSources;
      if (current[groupId] == sourceId) return;
      await _commit({
        _key('groupSources'): jsonEncode({...current, groupId: sourceId}),
      });
      _notify();
    });
  }

  DownloadPreferences get downloadPreferences {
    if (locked) return const DownloadPreferences();
    try {
      return DownloadPreferences.fromJson(
        jsonDecode(_string(_key('downloadPreferences')) ?? '{}')
            as Map<String, dynamic>,
      );
    } catch (_) {
      return const DownloadPreferences();
    }
  }

  PlaybackPreferences get playbackPreferences {
    if (locked) return const PlaybackPreferences();
    try {
      return PlaybackPreferences.fromJson(
        jsonDecode(_string(_key('playback')) ?? '{}') as Map<String, dynamic>,
      );
    } catch (_) {
      return const PlaybackPreferences();
    }
  }

  /// 个性化偏好：看剧习惯全局默认 + 按站源分类覆盖，坏数据宽容回退默认值。
  PersonalizationPreferences get personalization {
    if (locked) return const PersonalizationPreferences();
    try {
      return PersonalizationPreferences.fromJson(
        jsonDecode(_string(_key('personalization')) ?? '{}')
            as Map<String, dynamic>,
      );
    } catch (_) {
      return const PersonalizationPreferences();
    }
  }

  CatalogView get catalogView {
    if (locked) return const CatalogView();
    try {
      return CatalogView.fromJson(
        Map<String, dynamic>.from(
          jsonDecode(_string(_key('catalogView')) ?? '{}') as Map,
        ),
      );
    } catch (_) {
      return const CatalogView();
    }
  }

  List<String> get recentSearches {
    if (locked) return const [];
    try {
      return (jsonDecode(_string(_key('recentSearches')) ?? '[]') as List)
          .whereType<String>()
          .take(20)
          .toList();
    } catch (_) {
      return const [];
    }
  }

  /// 片头/片尾标记：整份 Map（剧 id -> 标记）。
  Map<String, EpisodeSkipMarks> get skipMarks {
    if (locked) return const {};
    final raw = _string(_key('skipMarks'));
    if (raw == null || raw.isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! Map) return const {};
      return decoded.map(
        (key, value) => MapEntry(
          key.toString(),
          EpisodeSkipMarks.fromJson(
            value is Map ? Map<String, dynamic>.from(value) : const {},
          ),
        ),
      );
    } catch (_) {
      return const {};
    }
  }

  /// 某部剧（或本地视频 id）的片头/片尾标记，没标定过就是空标记。
  EpisodeSkipMarks skipMarksOf(String id) =>
      skipMarks[id] ?? const EpisodeSkipMarks();

  /// 写一份标记；传空标记等于删掉这部剧的标定。
  Future<void> setSkipMarks(String id, EpisodeSkipMarks value) {
    final entries = Map<String, EpisodeSkipMarks>.of(skipMarks);
    if (value.isEmpty) {
      entries.remove(id);
    } else {
      entries[id] = value;
    }
    return _setting(
      _key('skipMarks'),
      jsonEncode(entries.map((key, marks) => MapEntry(key, marks.toJson()))),
    );
  }

  Future<void> setCatalogView(CatalogView value) =>
      _setting(_key('catalogView'), jsonEncode(value.toJson()));

  Future<void> setCatalogSource(String source, {required bool allSources}) {
    final epoch = _epoch;
    return _queue(() async {
      if (!allowsSource(source) || epoch != _epoch) {
        throw StateError('当前用户没有此站源权限');
      }
      final usage = {..._sourceUsage};
      usage[source] = (usage[source] ?? 0) + 1;
      await _commit({
        _key('source'): source,
        _key('catalogView'): jsonEncode(
          catalogView.copyWith(allSources: allSources).toJson(),
        ),
        _key('sourceUsage'): jsonEncode(usage),
      });
      _sourceUsage
        ..clear()
        ..addAll(usage);
      _notify();
    });
  }

  Future<void> rememberSearch(String text) {
    final query = text.trim();
    if (query.isEmpty || query.runes.length > 80) return Future.value();
    final epoch = _epoch;
    return _queue(() async {
      if (locked || epoch != _epoch) return;
      final entries = [
        query,
        ...recentSearches.where(
          (entry) => normalizedSearchText(entry) != normalizedSearchText(query),
        ),
      ].take(20).toList();
      await _commit({_key('recentSearches'): jsonEncode(entries)});
      _notify();
    });
  }

  Future<void> clearRecentSearches() => _setting(_key('recentSearches'), '[]');

  Future<void> _commit(
    Map<String, Object> changes, {
    Iterable<String> remove = const [],
    bool replace = false,
    bool trackSync = true,
    bool syncUrgent = true,
    Set<String> clearSyncProgress = const {},
  }) async {
    final snapshot = _snapshot;
    if (snapshot == null) throw StateError('请先恢复本地配置');
    final values = replace ? <String, Object>{} : snapshot.values;
    for (final key in remove) {
      values.remove(key);
    }
    values.addAll(changes);
    if (trackSync && !replace) {
      _trackLanChanges(
        values,
        keys: {...changes.keys, ...remove},
        clearProgress: clearSyncProgress,
      );
    }
    values.putIfAbsent(
      'profiles',
      () => jsonEncode(_profiles.map((profile) => profile.toJson()).toList()),
    );
    values.putIfAbsent('activeProfile', () => _current);
    try {
      await snapshot.commit(values);
      if (trackSync &&
          !replace &&
          {...changes.keys, ...remove}.any(
            (key) =>
                key == _key('favorites') ||
                key == _key('history') ||
                key == _key('followStates'),
          )) {
        _lanRevision++;
        if (syncUrgent) _lanUrgentRevision++;
      }
    } on SnapshotRecoveryRequired catch (error) {
      _block(error.toString());
      _notify();
      rethrow;
    }
  }

  Future<void> _setting(String key, Object value, {bool admin = false}) {
    final epoch = _epoch;
    return _queue(() async {
      if (admin) _requireAdmin();
      if (locked || epoch != _epoch) throw StateError('当前用户已变更，请重试');
      await _commit({key: value});
      _notify();
    });
  }

  Future<void> setExportPosters(bool value) =>
      _setting('exportPosters', value, admin: true);

  /// 首次进播放器的手势引导是否已展示过（看一次就不再打扰）。
  bool get gestureHintSeen => _bool('gestureHintSeen') ?? false;

  /// 标记手势引导已展示。
  Future<void> setGestureHintSeen() => _setting('gestureHintSeen', true);
  Future<void> setAutoExport(bool value) =>
      _setting('autoExport', value, admin: true);
  Future<void> setForceLogin(bool value) =>
      _setting('forceLogin', value, admin: true);
  Future<void> setHideVip(bool value) => _setting(_key('hideVip'), value);
  Future<void> setSource(String value) {
    if (!allowsSource(value)) return Future.error(StateError('当前用户没有此站源权限'));
    return _setting(_key('source'), value).then((_) => recordSourceUse(value));
  }

  Future<void> setDisplayMode(String value) =>
      {'auto', 'television', 'standard'}.contains(value)
      ? _setting('displayMode', value)
      : Future.value();
  Future<void> setThemeMode(String value) =>
      {'light', 'dark', 'system'}.contains(value)
      ? _setting('themeMode', value)
      : Future.value();
  Future<void> setPlaybackPreferences(PlaybackPreferences value) {
    PlaybackPreferences.fromJson(value.toJson());
    return _setting(_key('playback'), jsonEncode(value.toJson()));
  }

  /// 个性化偏好落盘：先走一遍 fromJson 校验（坏值回退），再整份写入。
  Future<void> setPersonalization(PersonalizationPreferences value) {
    PersonalizationPreferences.fromJson(value.toJson());
    return _setting(_key('personalization'), jsonEncode(value.toJson()));
  }

  Future<void> setDownloadPreferences(DownloadPreferences value) {
    DownloadPreferences.fromJson(value.toJson());
    return _setting(_key('downloadPreferences'), jsonEncode(value.toJson()));
  }

  Future<void> toggleFavorite(Drama drama) {
    final epoch = _epoch;
    return _queue(() async {
      if (!allowsSource(drama.source) || epoch != _epoch) return;
      final entries = Map.of(_favorites);
      final states = Map.of(_followStates);
      if (entries.containsKey(drama.id)) {
        entries.remove(drama.id);
        states.remove(drama.id);
      } else {
        if (entries.length >= 20000) throw StateError('追剧数量已达上限，请先整理追剧');
        entries[drama.id] = drama;
        states[drama.id] = FollowState.initial(drama, _history[drama.id]);
      }
      await _commit({
        _key('favorites'): jsonEncode(
          entries.values.map((entry) => entry.toJson()).toList(),
        ),
        _key('followStates'): _encodeFollowStates(states),
      });
      _loadLibrary();
      _notify();
    });
  }

  String _encodeFollowStates(Map<String, FollowState> states) => jsonEncode({
    for (final entry in states.entries) entry.key: entry.value.toJson(),
  });

  Future<void> setFollowStatus(Drama drama, FollowStatus status) {
    final epoch = _epoch;
    return _queue(() async {
      if (!allowsSource(drama.source) || epoch != _epoch) return;
      if (!_favorites.containsKey(drama.id) && _favorites.length >= 20000) {
        throw StateError('追剧数量已达上限，请先整理追剧');
      }
      final current = _favorites[drama.id]?.merge(drama) ?? drama;
      final entries = Map.of(_favorites)..[drama.id] = current;
      final state =
          (_followStates[drama.id] ??
                  FollowState.initial(current, _history[drama.id]))
              .observe(current)
              .withStatus(status);
      final states = Map.of(_followStates)..[drama.id] = state;
      await _commit({
        _key('favorites'): jsonEncode(
          entries.values.map((entry) => entry.toJson()).toList(),
        ),
        _key('followStates'): _encodeFollowStates(states),
      });
      _loadLibrary();
      _notify();
    });
  }

  Future<void> markUpdatesRead(String id) {
    final epoch = _epoch;
    return _queue(() async {
      if (!isFavorite(id) || epoch != _epoch) return;
      final states = Map.of(_followStates)
        ..[id] = _followStates[id]!.markRead();
      await _commit({_key('followStates'): _encodeFollowStates(states)});
      _loadLibrary();
      _notify();
    });
  }

  Future<void> markSeriesSeasonRead(String id, String seasonId) {
    final epoch = _epoch;
    return _queue(() async {
      if (!isFavorite(id) || epoch != _epoch) return;
      final current = _followStates[id]!;
      final updated = current.markSeriesSeasonRead(seasonId);
      if (identical(current, updated)) return;
      final states = Map.of(_followStates)..[id] = updated;
      await _commit({_key('followStates'): _encodeFollowStates(states)});
      _loadLibrary();
      _notify();
    });
  }

  /// 保存观看进度。
  ///
  /// 播放页每 5 秒调用一次（[notify] 默认 false）：只做单条内存增量更新 +
  /// 落盘，不再全量重解析与整树通知。退出播放页 / 切集 / 播完自动下一集等
  /// 「继续观看」可见时机由调用方传 `notify: true` 主动刷新。
  Future<void> saveWatch(WatchEntry entry, {bool notify = false}) {
    final epoch = _epoch;
    return _queue(() async {
      if (!allowsSource(entry.drama.source) || epoch != _epoch) return;
      final previous = _history[entry.drama.id]?.drama;
      final current = previous == null
          ? entry
          : WatchEntry(
              drama: previous.merge(entry.drama),
              episode: entry.episode,
              position: entry.position,
              duration: entry.duration,
              updatedAt: entry.updatedAt,
            );
      // 超出上限时才排序裁剪一次（绝大多数用户远低于 300 条）。
      final trim = _history.length >= _watchHistoryLimit;
      final entries = trim
          ? (Map.of(_history)..[entry.drama.id] = current)
          : (_history..[entry.drama.id] = current);
      final following = _followStates[entry.drama.id];
      final nextState = following?.afterPlayback(current);
      final nextFavorite = following == null
          ? null
          : _favorites[entry.drama.id]?.merge(current.drama);
      // per-episode 进度：顺带写入（剧, 集）粒度表，随同一次 commit 落盘。
      final progress = _trimEpisodeProgress(
        Map.of(_episodeProgress)
          ..[entry.drama.id] = {
            ...?_episodeProgress[entry.drama.id],
            entry.episode.toString(): EpisodeProgress(
              position: current.position,
              duration: current.duration,
              updatedAt: current.updatedAt,
            ),
          },
      );
      await _commit({
        _key('history'): jsonEncode(
          trim
              ? (entries.values.toList()
                      ..sort((a, b) => b.updatedAt.compareTo(a.updatedAt)))
                    .take(_watchHistoryLimit)
                    .map((entry) => entry.toJson())
                    .toList()
              : entries.values.map((entry) => entry.toJson()).toList(),
        ),
        _key('episodeProgress'): _encodeEpisodeProgress(progress),
        if (nextState != null) ...{
          _key('followStates'): _encodeFollowStates(
            Map.of(_followStates)..[entry.drama.id] = nextState,
          ),
        },
        if (nextFavorite != null) ...{
          _key('favorites'): jsonEncode(
            (Map.of(_favorites)..[entry.drama.id] = nextFavorite).values
                .map((entry) => entry.toJson())
                .toList(),
          ),
        },
      }, syncUrgent: false);
      if (trim) {
        final sorted = entries.entries.toList()
          ..sort((a, b) => b.value.updatedAt.compareTo(a.value.updatedAt));
        _history
          ..clear()
          ..addEntries(sorted.take(_watchHistoryLimit));
      }
      if (nextState != null) _followStates[entry.drama.id] = nextState;
      if (nextFavorite != null) _favorites[entry.drama.id] = nextFavorite;
      _episodeProgress
        ..clear()
        ..addEntries(progress.entries);
      _lanDocumentCache = null;
      if (notify) _notify();
    });
  }

  /// 读取某剧某集的续播进度；无记录返回 null。
  ///
  /// 旧版本只存 per-drama 单条（[watched]）：迁移期兜底——单条记录的集数
  /// 与查询集一致时直接把它当该集进度，升级后首个续播点不丢。
  EpisodeProgress? episodeWatched(String dramaId, int episodeNumber) {
    final progress = _episodeProgress[dramaId]?[episodeNumber.toString()];
    if (progress != null) return progress;
    final entry = _history[dramaId];
    if (entry == null || entry.episode != episodeNumber) return null;
    return EpisodeProgress(
      position: entry.position,
      duration: entry.duration,
      updatedAt: entry.updatedAt,
    );
  }

  // per-episode 进度全局上限：超出按 updatedAt 淘汰最旧（本次写入的记录
  // 必然最新，永远保留）。每集一条紧凑列表，1200 条 ≈ 60KB，可控。
  static const int _episodeProgressLimit = 1200;

  Map<String, Map<String, EpisodeProgress>> _trimEpisodeProgress(
    Map<String, Map<String, EpisodeProgress>> table,
  ) {
    var total = 0;
    for (final episodes in table.values) {
      total += episodes.length;
    }
    if (total <= _episodeProgressLimit) return table;
    final rows = <MapEntry<String, EpisodeProgress>>[
      for (final drama in table.entries)
        for (final episode in drama.value.entries)
          MapEntry('${drama.key}\u0000${episode.key}', episode.value),
    ]..sort((a, b) => b.value.updatedAt.compareTo(a.value.updatedAt));
    final kept = rows.take(_episodeProgressLimit).map((row) => row.key).toSet();
    table.removeWhere((dramaId, episodes) {
      episodes.removeWhere(
        (episode, _) => !kept.contains('$dramaId\u0000$episode'),
      );
      return episodes.isEmpty;
    });
    return table;
  }

  String _encodeEpisodeProgress(
    Map<String, Map<String, EpisodeProgress>> table,
  ) => jsonEncode({
    for (final drama in table.entries)
      drama.key: {
        for (final episode in drama.value.entries)
          episode.key: episode.value.toJson(),
      },
  });

  void _loadEpisodeProgress(String? raw) {
    if (raw == null || raw.isEmpty) return;
    Map<String, dynamic> table;
    try {
      table = Map<String, dynamic>.from(jsonDecode(raw) as Map);
    } catch (_) {
      return;
    }
    for (final drama in table.entries) {
      final episodes = drama.value;
      if (episodes is! Map) continue;
      final row = <String, EpisodeProgress>{};
      for (final episode in episodes.entries) {
        try {
          final progress = EpisodeProgress.fromJson(episode.value);
          if (progress != null) row[episode.key.toString()] = progress;
        } catch (_) {}
      }
      if (row.isNotEmpty) _episodeProgress[drama.key.toString()] = row;
    }
  }

  WatchEntry? mediaWatched(String id) {
    if (!canDownload) return null;
    try {
      final data = jsonDecode(_string(_key('mediaHistory')) ?? '{}') as Map;
      final entry = data[id] == null
          ? null
          : WatchEntry.fromJson(Map<String, dynamic>.from(data[id] as Map));
      return entry != null && allowsSource(entry.drama.source) ? entry : null;
    } catch (_) {
      return null;
    }
  }

  Future<void> saveMediaWatch(String id, WatchEntry entry) {
    final epoch = _epoch;
    return _queue(() async {
      if (!canDownload ||
          !allowsSource(entry.drama.source) ||
          epoch != _epoch) {
        return;
      }
      final data = jsonDecode(_string(_key('mediaHistory')) ?? '{}') as Map;
      data.remove(id);
      data[id] = entry.toJson();
      while (data.length > 300) {
        data.remove(data.keys.first);
      }
      await _commit({_key('mediaHistory'): jsonEncode(data)});
    });
  }

  Future<void> clearHistory() {
    final epoch = _epoch;
    return _queue(() async {
      if (locked || epoch != _epoch) return;
      await _commit(
        {},
        remove: [_key('history'), _key('episodeProgress')],
        clearSyncProgress: {..._history.keys, ...lanDocument.records.keys},
      );
      _loadLibrary();
      _notify();
    });
  }

  Future<void> removeHistory(String id) {
    final epoch = _epoch;
    return _queue(() async {
      if (watched(id) == null || epoch != _epoch) return;
      final entries = Map.of(_history)..remove(id);
      await _commit(
        {
          _key('history'): jsonEncode(
            entries.values.map((entry) => entry.toJson()).toList(),
          ),
          // 从「最近观看」移除该剧：分集续播进度一并清掉（_loadLibrary
          // 会重载，内存随落盘自动收敛）。
          _key('episodeProgress'): _encodeEpisodeProgress(
            Map.of(_episodeProgress)..remove(id),
          ),
        },
        clearSyncProgress: {id},
      );
      _loadLibrary();
      _notify();
    });
  }

  Future<void> refreshDrama(Drama drama) =>
      _refreshDramas([drama], cacheSeriesCandidates: false);

  Future<void> refreshDramas(Iterable<Drama> dramas) =>
      _refreshDramas(dramas, cacheSeriesCandidates: true);

  Future<void> _refreshDramas(
    Iterable<Drama> dramas, {
    required bool cacheSeriesCandidates,
  }) {
    final epoch = _epoch;
    final updates = dramas.toList();
    return _queue(() async {
      if (locked || epoch != _epoch) return;
      final changes = <String, Object>{};
      final favorites = Map.of(_favorites);
      final history = Map.of(_history);
      final states = Map.of(_followStates);
      final seriesCandidates = Map.of(_seriesCandidates);
      for (final drama in updates) {
        if (!allowsSource(drama.source)) continue;
        if (cacheSeriesCandidates && drama.source == SourceSite.hongguo.id) {
          seriesCandidates[drama.id] = (seriesCandidates[drama.id] ?? drama)
              .merge(drama);
        }
        final favorite = favorites[drama.id];
        if (favorite != null) {
          favorites[drama.id] = favorite.merge(drama);
          states[drama.id] = states[drama.id]!.observe(favorites[drama.id]!);
        }
        final watched = history[drama.id];
        if (watched != null) {
          history[drama.id] = WatchEntry(
            drama: watched.drama.merge(drama),
            episode: watched.episode,
            position: watched.position,
            duration: watched.duration,
            updatedAt: watched.updatedAt,
          );
        }
      }
      final candidates = <String, Drama>{
        for (final entry in history.values) entry.drama.id: entry.drama,
        ...favorites,
        for (final drama in updates)
          if (allowsSource(drama.source)) drama.id: drama,
      };
      for (final state in states.values) {
        for (final notice in state.seriesSeasons.values) {
          candidates.putIfAbsent(
            notice.id,
            () => Drama(
              id: notice.id,
              source: SourceSite.hongguo.id,
              sourceId: notice.id.substring(SourceSite.hongguo.id.length + 1),
              title: notice.title,
            ),
          );
        }
      }
      final favoriteIds = favorites.keys.toSet();
      for (final favorite in favorites.values) {
        if (favorite.source != SourceSite.hongguo.id ||
            states[favorite.id] == null) {
          continue;
        }
        states[favorite.id] = observeHongguoSeriesSeasons(
          anchor: favorite,
          state: states[favorite.id]!,
          candidates: candidates.values,
          favoriteIds: favoriteIds,
        );
      }
      final favoriteJson = jsonEncode(
        favorites.values.map((entry) => entry.toJson()).toList(),
      );
      final historyJson = jsonEncode(
        history.values.map((entry) => entry.toJson()).toList(),
      );
      final statesJson = _encodeFollowStates(states);
      final seriesCandidateJson = cacheSeriesCandidates
          ? jsonEncode(
              (seriesCandidates.values.toList()
                    ..sort((a, b) => a.id.compareTo(b.id)))
                  .take(2000)
                  .map((entry) => entry.toJson())
                  .toList(),
            )
          : null;
      if (favoriteJson !=
          jsonEncode(
            _favorites.values.map((entry) => entry.toJson()).toList(),
          )) {
        changes[_key('favorites')] = favoriteJson;
      }
      if (historyJson !=
          jsonEncode(_history.values.map((entry) => entry.toJson()).toList())) {
        changes[_key('history')] = historyJson;
      }
      if (statesJson != _encodeFollowStates(_followStates)) {
        changes[_key('followStates')] = statesJson;
      }
      if (seriesCandidateJson != null &&
          seriesCandidateJson !=
              jsonEncode(
                (_seriesCandidates.values.toList()
                      ..sort((a, b) => a.id.compareTo(b.id)))
                    .take(2000)
                    .map((entry) => entry.toJson())
                    .toList(),
              )) {
        changes[_key('seriesCandidates')] = seriesCandidateJson;
      }
      if (changes.isEmpty) return;
      await _commit(changes);
      _loadLibrary();
      _notify();
    });
  }

  void _requireAdmin() {
    if (locked || !profile.admin) throw StateError('仅管理员可以修改此设置');
  }

  Future<String?> verifyAdminPin(String pin) async {
    final admin = _profiles.firstWhere((p) => p.admin);
    if (!admin.protected) {
      return '尚未设置管理员密码，请先在"用户管理"中设置';
    }
    try {
      await _checkPin(admin, pin);
      return null;
    } on StateError catch (e) {
      return e.message;
    } catch (_) {
      return '密码不正确';
    }
  }

  Future<void> _checkPin(LocalProfile target, String pin) async {
    if (DateTime.now().isBefore(_retryAfter)) {
      throw StateError('密码输入过于频繁，请稍后再试');
    }
    if (!await checkProfilePin(target, pin)) {
      _failures++;
      if (_failures >= 3) {
        _retryAfter = DateTime.now().add(
          Duration(seconds: (_failures * 2).clamp(0, 30)),
        );
      }
      throw StateError('密码不正确');
    }
    _failures = 0;
  }

  Future<void> switchProfile(String id, {String pin = ''}) => _queue(() async {
    if (_configurationError != null) throw StateError('本地用户配置损坏，请先恢复');
    final target = _profiles.firstWhere((profile) => profile.id == id);
    await _checkPin(target, pin);
    await _commit({'activeProfile': id});
    _current = id;
    _locked = false;
    _loadLibrary();
    _epoch++;
    _notify();
  });
  void lock() {
    if (!profile.protected) return;
    _locked = true;
    _epoch++;
    _notify();
  }

  Future<void> saveProfile({
    String? id,
    required String name,
    required List<String> sources,
    required bool download,
    String? pin,
  }) => _queue(() async {
    _requireAdmin();
    final old = _profiles.where((profile) => profile.id == id).firstOrNull;
    final targetId = old?.id ?? randomProfileToken();
    final cleanName = name.trim();
    if (cleanName.isEmpty || cleanName.length > 40) {
      throw StateError('用户名需要 1 至 40 个字符');
    }
    if (sources.any((source) => !SourceSite.isKnown(source))) {
      throw StateError('站源无效');
    }
    if (targetId != 'default' &&
        !_profiles.firstWhere((profile) => profile.admin).protected) {
      throw StateError('请先为管理员设置密码，再创建或修改其他用户');
    }
    if (old == null && _profiles.length >= 20) {
      throw StateError('最多支持 20 个本地用户');
    }
    var salt = old?.salt ?? '', hash = old?.pinHash ?? '';
    if (pin != null) {
      if (pin.isEmpty) {
        if (targetId == 'default' && _profiles.length > 1) {
          throw StateError('存在其他用户时不能取消管理员密码');
        }
        salt = '';
        hash = '';
      } else {
        if (pin.length < 6 || pin.length > 128) {
          throw StateError('密码需要 6 至 128 个字符');
        }
        salt = randomProfileToken();
        hash = await hashProfilePin(pin, salt);
      }
    }
    _requireAdmin();
    final updated = LocalProfile(
      id: targetId,
      name: cleanName,
      admin: targetId == 'default',
      sources: sources.toSet().toList(),
      download: download,
      salt: salt,
      pinHash: hash,
    );
    final profiles =
        [
          for (final profile in _profiles)
            if (profile.id != targetId) profile,
          updated,
        ]..sort(
          (a, b) => a.admin
              ? -1
              : b.admin
              ? 1
              : a.name.compareTo(b.name),
        );
    await _commit({
      'profiles': jsonEncode(
        profiles.map((profile) => profile.toJson()).toList(),
      ),
    });
    _profiles = profiles;
    _notify();
  });
  Future<void> deleteProfile(String id) => _queue(() async {
    _requireAdmin();
    if (id == 'default') throw StateError('不能删除管理员');
    final profiles = _profiles.where((profile) => profile.id != id).toList();
    await _commit({
      'profiles': jsonEncode(
        profiles.map((profile) => profile.toJson()).toList(),
      ),
    }, remove: LocalSnapshot.libraryKeys.map((key) => _key(key, id)));
    _profiles = profiles;
    _notify();
  });

  Future<String> exportBackup() async {
    await _writes.catchError((Object _) {});
    _requireAdmin();
    final content = jsonEncode({
      'schema': 1,
      'app': 'zhenguojian',
      'profiles': _profiles.map((profile) => profile.toJson()).toList(),
      'displayMode': displayMode,
      'themeMode': themeMode,
      'autoExport': autoExport,
      'exportPosters': exportPosters,
      'forceLogin': forceLogin,
      // 设备级全局键：旧版备份没有这两段，恢复时用当前值兜底，避免被 replace 清空。
      'liveSources': _string('liveSources') ?? '[]',
      'customSources': _string('customSources') ?? '[]',
      // 站源手动序随备份走：旧版备份没有该键，恢复时用当前值兜底。
      'sourceOrder': _string('sourceOrder') ?? '[]',
      'libraries': {
        for (final profile in _profiles)
          profile.id: {
            ..._backupFollowSync(profile.id),
            'history': readJsonList(_string(_key('history', profile.id))),
            'favorites': readJsonList(_string(_key('favorites', profile.id))),
            'followStates': jsonDecode(
              _string(_key('followStates', profile.id)) ?? '{}',
            ),
            'seriesCandidates': readJsonList(
              _string(_key('seriesCandidates', profile.id)),
            ),
            'mediaHistory': jsonDecode(
              _string(_key('mediaHistory', profile.id)) ?? '{}',
            ),
            'episodeProgress': jsonDecode(
              _string(_key('episodeProgress', profile.id)) ?? '{}',
            ),
            'source': _string(_key('source', profile.id)) ?? '',
            'hideVip': _bool(_key('hideVip', profile.id)) ?? true,
            'playback': jsonDecode(
              _string(_key('playback', profile.id)) ?? '{}',
            ),
            'personalization': jsonDecode(
              _string(_key('personalization', profile.id)) ?? '{}',
            ),
            'downloadPreferences': jsonDecode(
              _string(_key('downloadPreferences', profile.id)) ?? '{}',
            ),
            'catalogView': jsonDecode(
              _string(_key('catalogView', profile.id)) ?? '{}',
            ),
            'recentSearches': jsonDecode(
              _string(_key('recentSearches', profile.id)) ?? '[]',
            ),
          },
      },
    });
    if (utf8.encode(content).length > 64 * 1024 * 1024) {
      throw StateError('备份超过 64 MiB 保存上限，请先整理记录；尚未写出备份文件');
    }
    validateBackup(content);
    return content;
  }

  Map<String, dynamic> validateBackup(String content) {
    if (utf8.encode(content).length > 64 * 1024 * 1024) {
      throw const FormatException('备份文件过大');
    }
    final data = jsonDecode(content) as Map<String, dynamic>;
    if (data['schema'] != 1 || data['app'] != 'zhenguojian') {
      throw const FormatException('不支持的备份格式');
    }
    final profiles = _readProfiles(data['profiles']);
    if (data.containsKey('themeMode') &&
        !{'light', 'dark', 'system'}.contains(data['themeMode'])) {
      throw const FormatException('备份主题设置无效');
    }
    if (data.containsKey('forceLogin') && data['forceLogin'] is! bool) {
      throw const FormatException('备份登录设置无效');
    }
    for (final key in const ['liveSources', 'customSources']) {
      if (data.containsKey(key) && data[key] is! String) {
        throw const FormatException('备份站源配置无效');
      }
    }
    if (data.containsKey('sourceOrder')) {
      if (data['sourceOrder'] is! String) {
        throw const FormatException('备份站源配置无效');
      }
      // 手动序内容校验：必须是字符串 id 列表，条数不超上限；坏数据
      // 整份备份作废，与 liveSources 同款严格口径。
      final Object? decoded;
      try {
        decoded = jsonDecode(data['sourceOrder'] as String);
      } on FormatException {
        throw const FormatException('备份站源配置无效');
      }
      if (decoded is! List ||
          decoded.length > _sourceOrderLimit ||
          decoded.any((id) => id is! String || id.isEmpty)) {
        throw const FormatException('备份站源配置无效');
      }
    }
    final libraries = data['libraries'] as Map;
    for (final profile in profiles) {
      final library = libraries[profile.id] as Map;
      final history = library['history'] as List,
          favorites = library['favorites'] as List;
      final media = library['mediaHistory'] as Map? ?? {};
      if (media.length > 300 ||
          history.length > 300 ||
          favorites.length > 20000) {
        throw const FormatException('备份记录过多');
      }
      for (final row in [...history, ...media.values]) {
        WatchEntry.fromJson(Map<String, dynamic>.from(row as Map));
      }
      for (final row in favorites) {
        Drama.fromJson(Map<String, dynamic>.from(row as Map));
      }
      final states = library['followStates'] as Map? ?? {};
      final seriesCandidates = library['seriesCandidates'] as List? ?? [];
      // per-episode 续播进度：上限与运行时裁剪口径一致（1200 条），逐条
      // 防御解析，单条损坏整份备份作废。
      final episodeProgress = library['episodeProgress'] as Map? ?? {};
      var episodeProgressCount = 0;
      for (final episodes in episodeProgress.values) {
        if (episodes is! Map) {
          throw const FormatException('备份剧集进度无效');
        }
        episodeProgressCount += episodes.length;
        for (final row in episodes.values) {
          if (EpisodeProgress.fromJson(row) == null) {
            throw const FormatException('备份剧集进度无效');
          }
        }
      }
      if (episodeProgressCount > _episodeProgressLimit) {
        throw const FormatException('备份剧集进度过多');
      }
      final favoriteIds = favorites.map((row) => (row as Map)['id']).toSet();
      _readBackupFollowSync(library);
      if (states.length > 20000 ||
          states.keys.any((id) => id is! String || !favoriteIds.contains(id))) {
        throw const FormatException('备份追剧状态无效');
      }
      for (final row in states.values) {
        FollowState.fromJson(Map<String, dynamic>.from(row as Map));
      }
      if (seriesCandidates.length > 2000) {
        throw const FormatException('备份系列候选过多');
      }
      for (final row in seriesCandidates) {
        Drama.fromJson(Map<String, dynamic>.from(row as Map));
      }
      if (library['hideVip'] is! bool || library['source'] is! String) {
        throw const FormatException('备份设置无效');
      }
      PlaybackPreferences.fromJson(
        Map<String, dynamic>.from(library['playback'] as Map? ?? {}),
      );
      // 个性化偏好随备份走：坏数据在恢复时同样宽容回退，不判废整份备份。
      PersonalizationPreferences.fromJson(
        Map<String, dynamic>.from(library['personalization'] as Map? ?? {}),
      );
      DownloadPreferences.fromJson(
        Map<String, dynamic>.from(library['downloadPreferences'] as Map? ?? {}),
      );
      CatalogView.fromJson(
        Map<String, dynamic>.from(library['catalogView'] as Map? ?? {}),
      );
      final searches = library['recentSearches'] as List? ?? [];
      if (searches.length > 20 ||
          searches.any(
            (value) => value is! String || value.runes.length > 80,
          )) {
        throw const FormatException('备份搜索记录无效');
      }
    }
    return data;
  }

  Future<void> _installBackup(Map<String, dynamic> data) async {
    final profiles = _readProfiles(data['profiles']);
    final values = <String, Object>{
      'profiles': jsonEncode(
        profiles.map((profile) => profile.toJson()).toList(),
      ),
      'activeProfile': profiles.firstWhere((profile) => profile.admin).id,
      'displayMode':
          {'auto', 'television', 'standard'}.contains(data['displayMode'])
          ? data['displayMode'] as String
          : 'auto',
      'themeMode': data['themeMode'] as String? ?? themeMode,
      'autoExport': data['autoExport'] == true,
      'exportPosters': data['exportPosters'] == true,
      'forceLogin': data['forceLogin'] is bool
          ? data['forceLogin'] as bool
          : profiles.firstWhere((profile) => profile.admin).protected,
      'liveSources': data['liveSources'] is String
          ? data['liveSources'] as String
          : (_string('liveSources') ?? '[]'),
      'customSources': data['customSources'] is String
          ? data['customSources'] as String
          : (_string('customSources') ?? '[]'),
      // 手动序随备份恢复：旧版备份没有该键时用当前值兜底（不丢已有排序）。
      'sourceOrder': data['sourceOrder'] is String
          ? data['sourceOrder'] as String
          : (_string('sourceOrder') ?? '[]'),
    };
    final libraries = data['libraries'] as Map;
    for (final profile in profiles) {
      final library = libraries[profile.id] as Map;
      final syncRecords = _readBackupFollowSync(library);
      values.addAll({
        if (syncRecords != null)
          _key('lanRecords', profile.id): jsonEncode(
            LanDocument(replica: lanID(), records: syncRecords).toJson(),
          ),
        _key('history', profile.id): jsonEncode(library['history']),
        _key('favorites', profile.id): jsonEncode(library['favorites']),
        _key('followStates', profile.id): jsonEncode(
          library['followStates'] ?? {},
        ),
        _key('seriesCandidates', profile.id): jsonEncode(
          library['seriesCandidates'] ?? [],
        ),
        _key('mediaHistory', profile.id): jsonEncode(
          library['mediaHistory'] ?? {},
        ),
        _key('episodeProgress', profile.id): jsonEncode(
          library['episodeProgress'] ?? {},
        ),
        _key('source', profile.id): library['source'] as String,
        _key('hideVip', profile.id): library['hideVip'] as bool,
        _key('playback', profile.id): jsonEncode(library['playback'] ?? {}),
        _key('personalization', profile.id): jsonEncode(
          library['personalization'] ?? {},
        ),
        _key('downloadPreferences', profile.id): jsonEncode(
          library['downloadPreferences'] ?? {},
        ),
        _key('catalogView', profile.id): jsonEncode(
          library['catalogView'] ?? {},
        ),
        _key('recentSearches', profile.id): jsonEncode(
          library['recentSearches'] ?? [],
        ),
      });
    }
    await _commit(values, replace: true);
    _profiles = profiles;
    _current = profiles.firstWhere((profile) => profile.admin).id;
    _configurationError = null;
    _locked = forceLogin && profile.protected;
    _loadLibrary();
    _loadLiveSources();
    _loadCustomSources();
    _loadSourceOrder();
    _epoch++;
    _notify();
  }

  Future<void> importBackup(String content, {String pin = ''}) =>
      _queue(() async {
        _requireAdmin();
        await _requireAdminPin(pin);
        await _installBackup(validateBackup(content));
      });

  /// 覆盖式操作（云端覆盖恢复、损坏态导出）要求管理员口令：只查 admin 身份
  /// 不够——设备未锁屏被借走时，任何管理员会话都能一键覆盖/导出整机数据。
  ///
  /// 管理员未设密码时无法验证，按「未设密码的档位不设防」的既有语义放行
  /// （与登录/切档一致）；一旦设了密码就必须校验。
  Future<void> _requireAdminPin(String pin, {LocalProfile? verifier}) async {
    final admin = verifier ?? _profiles.firstWhere((p) => p.admin);
    if (!admin.protected) return;
    await _checkPin(admin, pin);
  }

  /// 从磁盘原文解析原管理员（配置损坏时 [_profiles] 不可用）。
  LocalProfile? _recoveryAdmin() {
    try {
      final raw = preferences.getString(LocalSnapshot.storageKey);
      final values = raw == null
          ? null
          : (jsonDecode(raw) as Map)['values'] as Map;
      final records =
          jsonDecode(
                (values?['profiles'] as String?) ??
                    preferences.getString('profiles') ??
                    '[]',
              )
              as List;
      for (final row in records) {
        if (row is Map && row['admin'] == true) {
          return LocalProfile.fromJson(Map<String, dynamic>.from(row));
        }
      }
    } catch (_) {}
    return null;
  }

  Future<void> recoverBackup(String content, {required String pin}) =>
      _queue(() async {
        if (_configurationError == null) throw StateError('请从设置中恢复备份');
        final data = validateBackup(content);
        LocalProfile? originalAdmin;
        try {
          final raw = preferences.getString(LocalSnapshot.storageKey);
          final values = raw == null
              ? null
              : (jsonDecode(raw) as Map)['values'] as Map;
          final records =
              jsonDecode(
                    (values?['profiles'] as String?) ??
                        preferences.getString('profiles') ??
                        '[]',
                  )
                  as List;
          for (final row in records) {
            if (row is Map && row['admin'] == true) {
              originalAdmin = LocalProfile.fromJson(
                Map<String, dynamic>.from(row),
              );
            }
          }
        } catch (_) {}
        final backupAdmin = _readProfiles(
          data['profiles'],
        ).firstWhere((profile) => profile.admin);
        final verifier = originalAdmin?.protected == true
            ? originalAdmin!
            : backupAdmin;
        if (!verifier.protected) throw StateError('无法验证管理员身份，请使用包含管理员密码的备份恢复');
        await _checkPin(verifier, pin);
        _snapshot ??= LocalSnapshot.empty(preferences, files: files);
        await _installBackup(data);
      });

  Future<String> exportRecoveryData({String pin = ''}) async {
    if (_configurationError == null) throw StateError('请从设置中导出备份');
    final verifier = _recoveryAdmin();
    // 损坏态可能连 profile 表都读不出，此时无法验证身份；只有拿到原文
    // 且用户真的填了口令才校验——灾难恢复不能因为「忘密码」把数据锁死。
    if (pin.isNotEmpty && verifier != null && verifier.protected) {
      await _requireAdminPin(pin, verifier: verifier);
    }
    // 损坏恢复时重键多半已迁出 blob（prefs 里没有），必须从文件层并回。
    Map<String, String> fileValues = const {};
    if (files.isReady) {
      try {
        fileValues = files.loadAll();
      } catch (_) {}
    }
    return jsonEncode({
      'app': 'zhenguojian',
      'recovery': true,
      'values': {
        for (final key in preferences.getKeys())
          if (LocalSnapshot.owns(key) || key == LocalSnapshot.storageKey)
            key: preferences.get(key),
        // 文件层是重键的权威存储：后置展开覆盖 blob 中的陈旧残留。
        for (final entry in fileValues.entries)
          if (LocalSnapshot.owns(entry.key) &&
              LocalSnapshot.isHeavyKey(entry.key))
            entry.key: entry.value,
      },
    });
  }

  Future<void> reload() => _queue(() async {
    final previousProfiles = _configurationError == null
        ? _string('profiles')
        : null;
    final previousId = _current;
    final previousLocked = locked;
    await preferences.reload();
    _initialize();
    if (_configurationError == null &&
        previousProfiles == _string('profiles') &&
        previousId == _current) {
      _locked = previousLocked;
    } else {
      _epoch++;
    }
    _notify();
  });

  /// 泛型化：允许队列中的动作携带返回值（如 mergeCloudRecords 的变更计数）。
  /// 错误不阻塞后续动作：链上先 catchError 吞掉旧错误再执行下一个动作。
  Future<T> _queue<T>(Future<T> Function() action) {
    final result = _writes.catchError((Object _) {}).then((_) => action());
    // 写链副本必须当场吞错（onError），否则写失败时该 Future 无人监听，
    // 在测试 zone 下成为 unhandled async error 误伤「期望抛错」的用例。
    _writes = result.then<void>((_) {}, onError: (Object _) {});
    return result;
  }

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }
}
