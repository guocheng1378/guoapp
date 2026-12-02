import 'dart:async';

import 'package:flutter/foundation.dart';

import 'core_bridge.dart';
import 'models.dart';

class PlaybackPreloader extends ChangeNotifier {
  PlaybackPreloader(this.repository, {DateTime Function()? now})
    : _now = now ?? DateTime.now;

  final AppRepository repository;
  final DateTime Function() _now;
  PlaybackPlan? _ready;
  String? _identity;
  Timer? _delay;
  DateTime _expires = DateTime(2000), _retryAt = DateTime(2000);
  int _generation = 0;
  bool _closed = false, loading = false;
  // 当前身份是否已经实际发起过准备（成功失败都算）：播放页的片尾窗口
  // 门控靠它区分「首次准备」与「过期重签」，身份变更时重置。
  bool _attempted = false;
  String error = '';
  void _release(PlaybackPlan plan) =>
      unawaited(repository.release(plan.session).catchError((Object _) {}));

  String get status {
    if (_ready != null && _now().isBefore(_expires)) {
      final bytes = _ready!.prefetchedBytes;
      return _ready!.local
          ? '下一集已下载'
          : bytes > 0
          ? '下一集已准备 · 预取 ${(bytes / 1024).ceil()} KB'
          : '下一集正在后台准备';
    }
    if (loading || _delay != null) return '正在准备下一集';
    if (error.isNotEmpty) return '下一集预加载暂不可用，切集时会重新获取';
    // 计划还在但凭证已过期：不会立刻重签，等播进片尾窗口再自动重备
    // （见 shouldPrepare 的窗口门控），避免长视频整集反复解析+预取。
    if (_ready != null) return '下一集已就绪，片尾自动重备';
    return '播放后段提前准备下一集';
  }

  /// 是否已有未过期的就绪计划：播放页无需再做任何准备动作。
  bool get hasReady => _ready != null && _now().isBefore(_expires);

  /// 当前身份是否已尝试过准备（成功失败都算），身份变更时重置。
  bool get attempted => _attempted;

  /// 播放页同步预载的窗口门控：当前进度该不该发起（重）准备。
  ///
  /// 混合策略——首次准备总是放行（开播 2 秒就备，保住短剧手动切集
  /// 秒开）；但预载凭证只有 2 分钟有效期，长视频会在整集内反复过期，
  /// 若每次同步都重签，45 分钟的片子要白白解析+预取 20 多次。所以
  /// 「已尝试过」的重签只放行到片尾窗口：剩余时间进入
  /// min(18s, 一半时长) 后再备，备好即切，几乎不浪费。
  bool shouldPrepare({required int durationMs, required int positionMs}) {
    if (hasReady) return false;
    if (!_attempted) return true;
    final endWindowMs = (durationMs ~/ 2).clamp(0, 18000);
    return durationMs - positionMs <= endWindowMs;
  }

  String _key(Drama drama, Episode episode, int quality, bool online) =>
      '${drama.id}\u0000${episode.number}\u0000$quality\u0000$online';

  void prepare(
    Drama drama,
    Episode episode, {
    int quality = 0,
    bool online = false,
  }) {
    if (_closed) return;
    final identity = _key(drama, episode, quality, online);
    if (_identity != identity) {
      clear();
      _identity = identity;
      // 换了下一集（或清晰度/线路）：窗口门控按新身份重新计数。
      _attempted = false;
    }
    if (_ready != null && !_now().isBefore(_expires)) {
      final expired = _ready!;
      _ready = null;
      _release(expired);
    }
    if (_ready != null ||
        loading ||
        _delay != null ||
        _now().isBefore(_retryAt)) {
      return;
    }
    final ticket = _generation;
    // 延后 1.5 秒再预取下一集：切集要等这一集准备就绪，延后太久会让切集
    // 重新走一遍解析（红果解析已改成零网络构造，但首字节仍要排队）。
    // 1.5 秒既能让本集先出画面，也不会让预取与当前播放争太久。
    _delay = Timer(const Duration(milliseconds: 1500), () async {
      _delay = null;
      loading = true;
      // 延迟到期、真正发起解析才算「已尝试」：中途 pause 取消的尝试
      // 不占名额，条件恢复后会照常重试。
      _attempted = true;
      notifyListeners();
      try {
        final plan = await repository.preload(
          drama,
          episode,
          quality: quality,
          online: online,
        );
        if (_closed || ticket != _generation) {
          if (plan != null) await repository.release(plan.session);
          return;
        }
        if (plan == null || plan.url.isEmpty) throw AppFailure('未取得预加载结果');
        var expires = _now().add(const Duration(minutes: 2));
        if (plan.expiresAt > 0) {
          final authorizationExpiry = DateTime.fromMillisecondsSinceEpoch(
            plan.expiresAt,
          ).subtract(const Duration(seconds: 5));
          if (authorizationExpiry.isBefore(expires)) {
            expires = authorizationExpiry;
          }
        }
        if (!expires.isAfter(_now())) {
          _release(plan);
          throw AppFailure('下一集播放凭证即将过期');
        }
        _ready = plan;
        _expires = expires;
        error = '';
      } catch (failure) {
        if (_closed || ticket != _generation) return;
        error = failure.toString();
        _retryAt = _now().add(const Duration(seconds: 30));
      } finally {
        if (!_closed && ticket == _generation) {
          loading = false;
          notifyListeners();
        }
      }
    });
    notifyListeners();
  }

  PlaybackPlan? take(
    Drama drama,
    Episode episode, {
    int quality = 0,
    bool online = false,
  }) {
    final result =
        _identity == _key(drama, episode, quality, online) &&
            _now().isBefore(_expires)
        ? _ready
        : null;
    if (result != null) _ready = null;
    clear();
    return result;
  }

  void pause() {
    final changed = loading || _delay != null;
    _generation++;
    _delay?.cancel();
    _delay = null;
    if (loading) {
      unawaited(repository.cancelPreload().catchError((Object _) {}));
    }
    loading = false;
    if (changed && !_closed) notifyListeners();
  }

  void clear() {
    pause();
    final old = _ready;
    _ready = null;
    _identity = null;
    _retryAt = DateTime(2000);
    error = '';
    if (old != null) _release(old);
    if (!_closed) notifyListeners();
  }

  @override
  void dispose() {
    _closed = true;
    clear();
    super.dispose();
  }
}
