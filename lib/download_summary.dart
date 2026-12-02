library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import 'core_bridge.dart';
import 'local_store.dart';
import 'media_pipeline.dart';
import 'models.dart';
import 'motion.dart';

/// 下载完成/失败的全局汇总。
///
/// 下载由原生引擎执行，Dart 侧只能通过 [AppRepository.downloads] 轮询
/// 观察任务状态。这里维护一个轻量差量轮询：
/// - 仅当存在活跃任务（或刚有任务入队/刚绑定）时才发起拉取，其余时刻
///   定时器空转，零开销；
/// - 对任务状态做差量：任务从非完成态变为完成态、从非失败态变为失败态
///   时累计未读计数，驱动底栏下载入口的徽标；
/// - 一批任务全部结束（活跃任务清零）且确有新增时，产出一句话汇总文案
///   供首页弹提示（「N 个下载完成」/「M 个下载失败」）。
///
/// 进入下载页时调用 [markSeen] 清零徽标，避免用户正看着下载页还累计。
class DownloadSummary extends ChangeNotifier {
  DownloadSummary._();

  static final DownloadSummary instance = DownloadSummary._();

  static const _interval = Duration(seconds: 2);

  AppRepository? _repository;
  LocalStore? _store;
  Timer? _timer;
  int _epoch = -1;
  bool _ticking = false;
  bool _watching = false;
  bool _primed = false;

  // 任务状态快照：id -> state。
  Map<String, String> _states = const {};
  // 已计过数的事件：无论完成还是失败，一个任务只计一次首个终态事件，
  // 防止「失败→重试→完成」被反复累计。
  final _counted = <String>{};

  // 离线弹幕自动补缓存：下载完成且偏好开启的任务进入串行队列，
  // 逐个解析时长后调用核心缓存；失败静默，下载页手动入口可重试。
  final _danmakuQueue = <DownloadJob>[];
  bool _danmakuPumping = false;

  /// 自上次 [markSeen] 以来的完成数。
  int completed = 0;

  /// 自上次 [markSeen] 以来的失败数。
  int failed = 0;

  /// 批次结束事件的序号（每产出一次汇总文案 +1），消费方据此去重。
  int batch = 0;

  /// 最近一次批次结束的汇总文案；空串表示暂无。
  String batchText = '';

  int get unread => completed + failed;

  /// 绑定仓库与本地存储并启动轮询；完成首次基线拉取后返回。
  /// 重复绑定以最后一次为准。首页侧用 unawaited 调用即可。
  Future<void> bind(AppRepository repository, LocalStore store) async {
    _repository = repository;
    _store = store;
    // widget test 的 fake-async 下不挂常驻周期 timer：它会在 teardown
    // 报「A Timer is still pending」，让所有挂载首页/下载页的用例变红。
    // 真机行为不变；首次基线拉取（下面的 tick）仍照常执行。
    if (!Motion.inTest) {
      _timer ??= Timer.periodic(_interval, (_) => unawaited(tick()));
    }
    _watching = true;
    await tick();
  }

  /// 通知有任务入队或被操作（重试、恢复等）：下一次轮询会拉取最新状态。
  /// 置位是同步幂等的，实际拉取由周期定时器执行（最迟一个间隔），避免
  /// 与在途拉取竞态。
  void poke() {
    _watching = true;
  }

  /// 进入下载页：清空未读徽标。
  void markSeen() {
    if (completed == 0 && failed == 0) return;
    completed = 0;
    failed = 0;
    notifyListeners();
  }

  void _resetForEpoch() {
    _states = const {};
    _counted.clear();
    _primed = false;
    completed = 0;
    failed = 0;
    batch = 0;
    batchText = '';
  }

  Future<void> tick() async {
    final repository = _repository;
    final store = _store;
    if (repository == null ||
        store == null ||
        _ticking ||
        !repository.supportsDownloads ||
        !store.canDownload) {
      return;
    }
    if (store.profileEpoch != _epoch) {
      // 换用户档：旧档任务与本档无关，全部重来。
      _epoch = store.profileEpoch;
      _resetForEpoch();
      _watching = true;
    } else if (!_watching) {
      return;
    }
    _ticking = true;
    try {
      final jobs = await repository.downloads();
      var changed = false;
      var hadActive = false;
      final states = <String, String>{};
      for (final job in jobs) {
        states[job.id] = job.state;
        if (job.active) hadActive = true;
        final previous = _states[job.id];
        if (previous == null) {
          // 冷启动首次拉取（_primed=false）只记基线快照，不把存量任务
          // 当成新结果；此后新出现的任务（入队后立即可见）若是终态则计数。
          if (_primed && !job.active) {
            completed += job.completed ? 1 : 0;
            failed += job.state == 'failed' ? 1 : 0;
            _counted.add(job.id);
            changed = true;
            _maybeQueueDanmaku(job);
          }
          continue;
        }
        if (_counted.contains(job.id)) continue;
        if (job.completed && previous != 'completed') {
          completed++;
          _counted.add(job.id);
          changed = true;
          _maybeQueueDanmaku(job);
        } else if (job.state == 'failed' && previous != 'failed') {
          failed++;
          _counted.add(job.id);
          changed = true;
        }
      }
      _states = states;
      _primed = true;
      // 活跃任务从有到无：一批结束，若确有未读则产出一次汇总文案。
      if (_watching && !hadActive && (completed > 0 || failed > 0)) {
        batch++;
        batchText = switch ((completed, failed)) {
          (0, final fails) => '$fails 个下载失败',
          (final done, 0) => '$done 个下载完成',
          (final done, final fails) => '$done 个下载完成，$fails 个失败',
        };
        changed = true;
      }
      _watching = hadActive;
      if (changed) notifyListeners();
    } catch (_) {
      // 轮询失败静默：下一轮重试。
    } finally {
      _ticking = false;
    }
  }

  /// 下载完成且偏好开启时入队自动补缓存；测试环境跳过（fake 仓库没有
  /// 真实本地文件，探测只会白跑，还会拖慢用例）。
  void _maybeQueueDanmaku(DownloadJob job) {
    if (Motion.inTest || !job.completed || job.danmakuCached) return;
    final store = _store;
    if (store == null || !store.downloadPreferences.downloadDanmaku) return;
    if (!_danmakuQueue.any((entry) => entry.id == job.id)) {
      _danmakuQueue.add(job);
    }
    unawaited(_pumpDanmakuQueue());
  }

  /// 串行消费补缓存队列：一次只处理一集，避免并发探测挤占解码器。
  Future<void> _pumpDanmakuQueue() async {
    final repository = _repository;
    if (_danmakuPumping || repository == null) return;
    _danmakuPumping = true;
    try {
      while (_danmakuQueue.isNotEmpty) {
        final job = _danmakuQueue.removeAt(0);
        await _cacheDanmakuQuietly(repository, job);
      }
    } finally {
      _danmakuPumping = false;
    }
  }

  /// 静默补缓存一集：任务被清理/已缓存则跳过，时长缺失时用本地文件
  /// 探测兜底；任何失败都不打扰用户（自动补缓存是尽力而为）。
  Future<void> _cacheDanmakuQuietly(
    AppRepository repository,
    DownloadJob job,
  ) async {
    try {
      // 重新拉取最新任务状态：入队到执行之间任务可能已被删除或手动补过。
      final current = (await repository.downloads())
          .where((entry) => entry.id == job.id)
          .firstOrNull;
      if (current == null || !current.completed || current.danmakuCached) {
        return;
      }
      var durationMs = current.durationMs;
      if (durationMs <= 0) {
        final plan = await repository.localPlayback(
          current.drama,
          current.episode,
        );
        if (plan == null) return;
        try {
          final probe = await FFmpegExecutor().probe(plan.url);
          if (probe.duration <= 0) return;
          durationMs = (probe.duration * 1000).round();
        } finally {
          // 探测用的本地会话用完即还，避免占着播放通道。
          if (plan.session.isNotEmpty) {
            unawaited(repository.release(plan.session));
          }
        }
      }
      await repository.cacheDownloadDanmaku(current.id, durationMs: durationMs);
    } catch (_) {
      // 静默：失败留给下载页手动「缓存弹幕」重试。
    }
  }

  /// 测试辅助：解除绑定并清空全部状态（含停掉定时器）。
  @visibleForTesting
  void unbind() {
    _timer?.cancel();
    _timer = null;
    _repository = null;
    _store = null;
    _watching = false;
    _ticking = false;
    _danmakuQueue.clear();
    _epoch = -1;
    _resetForEpoch();
  }

  @override
  void dispose() {
    _timer?.cancel();
    _timer = null;
    super.dispose();
  }
}
