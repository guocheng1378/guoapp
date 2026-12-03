// 模块更新提醒：启动后后台核对已装模块与在线索引的版本，有新版本时弹一次
// 轻量提醒。设计口径：
// - 只提醒不自动更新（用户定调「不自动」）；「去更新」跳模块页手动更。
// - 每模块每个商店 tag 只提醒一次：提醒过（无论选哪个按钮）就记住 tag，
//   商店发新 tag 才会再提醒，避免每次启动都烦人。
// - 提醒时机避开启动公告弹窗与播放页：等导航回到根路由再弹（轮询，超时放弃，
//   下次启动再试），不打断正在进行的交互。
// - 索引拉取失败、无更新、全部已提醒都静默返回，与模块页的「可更新 N」
//   徽标互不影响（那边是进页面才看的被动提示，这里是主动弹一次）。
import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'core_bridge.dart';
import 'js_module_screen.dart';

/// 已提醒过的模块 tag 落盘键：JSON 对象 {模块id: 商店tag}。
const String moduleUpdateRemindedPrefsKey = 'moduleUpdateRemindedTags';

/// 启动后延迟多久开始核对（给首帧渲染与启动链路让路）。
const Duration _startupDelay = Duration(seconds: 5);

/// 等导航回根路由的轮询间隔与上限：上限内一直有路由压着（比如停在播放页）
/// 就放弃本轮，下次启动再核对。
const Duration _rootWaitPoll = Duration(milliseconds: 500);
const Duration _rootWaitTimeout = Duration(seconds: 90);

/// 一条待提醒的模块更新。
class ModuleUpdateCandidate {
  const ModuleUpdateCandidate({
    required this.id,
    required this.name,
    required this.installedVersion,
    required this.storeVersion,
    required this.tag,
  });

  final String id;
  final String name;
  final String installedVersion;
  final String storeVersion;
  final String tag;
}

/// 包在首页外层的触发器：启动后延迟核对一次，有未提醒过的模块更新就弹窗。
class ModuleUpdateReminderTrigger extends StatefulWidget {
  const ModuleUpdateReminderTrigger({
    super.key,
    required this.repository,
    required this.child,
    this.debugInfos,
    this.debugStore,
    this.debugStartupDelay,
  });

  final AppRepository repository;
  final Widget child;

  /// 测试注入：已装模块信息（非空时跳过真实桥接调用）。
  final List<Map<String, dynamic>>? debugInfos;

  /// 测试注入：在线索引条目（非空时跳过真实桥接调用）。
  final List<Map<String, dynamic>>? debugStore;

  /// 测试注入：启动延迟（默认 5 秒，测试传 Duration.zero 立即核对）。
  final Duration? debugStartupDelay;

  @override
  State<ModuleUpdateReminderTrigger> createState() =>
      _ModuleUpdateReminderTriggerState();
}

class _ModuleUpdateReminderTriggerState
    extends State<ModuleUpdateReminderTrigger> {
  /// 启动核对定时器：dispose 时取消，避免组件卸载后仍触发核对。
  Timer? _pending;

  /// 是否带测试注入数据（注入时测试也要走完整核对流程）。
  bool get _hasTestInjection =>
      widget.debugInfos != null || widget.debugStore != null;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      // 测试环境无注入时直接跳过：真实桥接与挂起的定时器都会污染套件
      // （与 remote_notice 的 FLUTTER_TEST 占位同一坑）。
      if (!_hasTestInjection &&
          Platform.environment.containsKey('FLUTTER_TEST')) {
        return;
      }
      _pending = Timer(widget.debugStartupDelay ?? _startupDelay, _check);
    });
  }

  @override
  void dispose() {
    _pending?.cancel();
    super.dispose();
  }

  /// 等导航回到根路由：公告弹窗、播放页等压在首页上时先不弹，避免打断。
  Future<void> _waitForRootRoute() async {
    final navigator = Navigator.of(context);
    final deadline = DateTime.now().add(_rootWaitTimeout);
    while (navigator.canPop()) {
      if (!mounted || DateTime.now().isAfter(deadline)) return;
      await Future<void>.delayed(_rootWaitPoll);
    }
  }

  Future<void> _check() async {
    if (!mounted) return;
    await _waitForRootRoute();
    if (!mounted) return;

    final candidates = await _collectCandidates();
    if (candidates.isEmpty || !mounted) return;

    final prefs = await SharedPreferences.getInstance();
    final reminded = _loadReminded(prefs);
    // 过滤掉已提醒过同 tag 的模块：商店没发新 tag 就不再烦人。
    final pending = candidates
        .where((candidate) => reminded[candidate.id] != candidate.tag)
        .toList();
    if (pending.isEmpty || !mounted) return;

    await _showReminderDialog(pending, reminded: reminded, prefs: prefs);
  }

  /// 汇总可更新的模块：已装版本与在线索引按语义比较，索引缺失/解析失败
  /// 一律不算更新（与模块页「可更新」同口径，避免镜像滞后引导降级）。
  Future<List<ModuleUpdateCandidate>> _collectCandidates() async {
    final infos = widget.debugInfos ?? await _infosSafely();
    final store = widget.debugStore ?? await _storeSafely();
    if (infos.isEmpty || store.isEmpty) return const [];
    final storeById = <String, Map<String, dynamic>>{
      for (final entry in store)
        if ((entry['id'] as String? ?? '').isNotEmpty)
          entry['id'] as String: entry,
    };
    final candidates = <ModuleUpdateCandidate>[];
    for (final info in infos) {
      final id = info['id'] as String? ?? '';
      final installedVersion = info['version'] as String?;
      final entry = storeById[id];
      if (id.isEmpty || installedVersion == null || entry == null) continue;
      final storeVersion = entry['version'] as String?;
      if (!isModuleVersionNewer(storeVersion, installedVersion)) continue;
      candidates.add(ModuleUpdateCandidate(
        id: id,
        name: (entry['name'] as String?) ?? id,
        installedVersion: installedVersion,
        storeVersion: storeVersion!,
        tag: (entry['tag'] as String?) ?? storeVersion,
      ));
    }
    return candidates;
  }

  /// 桥接方法挂在 [NativeRepository] 上（与模块页同款向下转型）：
  /// 仓库不是原生实现时（如纯测试桩）按空数据处理，静默不提醒。
  NativeRepository? get _native =>
      widget.repository is NativeRepository
          ? widget.repository as NativeRepository
          : null;

  Future<List<Map<String, dynamic>>> _infosSafely() async {
    final native = _native;
    if (native == null) return const [];
    try {
      return await native.jsModuleInfos();
    } on Object {
      return const [];
    }
  }

  Future<List<Map<String, dynamic>>> _storeSafely() async {
    final native = _native;
    if (native == null) return const [];
    try {
      return await native.jsModuleStore();
    } on Object {
      return const [];
    }
  }

  /// 弹提醒卡：「下次再说」与「去更新」都记录本轮 tag（每版本只提醒一次），
  /// 「去更新」记录后跳模块页让用户手动更。
  Future<void> _showReminderDialog(
    List<ModuleUpdateCandidate> pending, {
    required Map<String, String> reminded,
    required SharedPreferences prefs,
  }) async {
    final names = pending.map((candidate) => candidate.name).join('、');
    final choice = await showDialog<String>(
      context: context,
      barrierDismissible: false,
      builder: (dialogContext) => AlertDialog(
        title: const Text('模块有更新'),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              pending.length == 1
                  ? '$names 有新版本可以更新。'
                  : '以下 $names ${pending.length} 个模块有新版本。',
            ),
            const SizedBox(height: 8),
            for (final candidate in pending)
              Text(
                '${candidate.name}：${candidate.installedVersion} → ${candidate.storeVersion}',
                style: const TextStyle(fontSize: 13),
              ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop('later'),
            child: const Text('下次再说'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogContext).pop('update'),
            child: const Text('去更新'),
          ),
        ],
      ),
    );
    if (choice == null) return;
    // 记录本轮全部待提醒模块的 tag：无论选哪个按钮，同 tag 不再提醒。
    final updated = Map<String, String>.of(reminded);
    for (final candidate in pending) {
      updated[candidate.id] = candidate.tag;
    }
    await prefs.setString(
      moduleUpdateRemindedPrefsKey,
      jsonEncode(_pruned(updated, pending)),
    );
    if (choice == 'update' && mounted) {
      await Navigator.of(context).push(
        MaterialPageRoute<void>(
          builder: (_) => JsModuleScreen(repository: widget.repository),
        ),
      );
    }
  }

  /// 裁剪已提醒记录：只留本轮仍在索引里的模块，防止映射无限增长。
  Map<String, String> _pruned(
    Map<String, String> reminded,
    List<ModuleUpdateCandidate> pending,
  ) {
    final liveIds = pending.map((candidate) => candidate.id).toSet();
    return {
      for (final entry in reminded.entries)
        if (liveIds.contains(entry.key)) entry.key: entry.value,
    };
  }

  static Map<String, String> _loadReminded(SharedPreferences prefs) {
    final raw = prefs.getString(moduleUpdateRemindedPrefsKey);
    if (raw == null || raw.isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! Map) return const {};
      return {
        for (final entry in decoded.entries)
          if (entry.key is String && entry.value is String)
            entry.key as String: entry.value as String,
      };
    } on Object {
      return const {};
    }
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
