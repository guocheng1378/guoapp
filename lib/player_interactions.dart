import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:media_kit/media_kit.dart';

import 'haptics.dart';
import 'motion_tokens.dart';
import 'screen_brightness.dart';
import 'widgets.dart';

enum SwipeAction { none, brightness, volume, seek, episode }

/// 手势被外部事件打断的原因。取消路径只有一套，但标明原因能保证
/// 每种打断（来电、切集、弹面板……）都被审计过清理是否完整。
enum GestureInterruptReason {
  pointerCancel,
  multiTouch,
  focusLost,
  lifecyclePause,
  audioFocusLost,
  pipEntered,
  dialogOpened,
  episodeSwitch,
  screenLock,
  manualSpeedChange,
  backExit,
  playbackPaused,
}

class GestureHudState {
  const GestureHudState({
    this.type = SwipeAction.none,
    this.value = 0.0,
    this.position,
    this.label,
  });
  final SwipeAction type;
  final double value; // 0.0 ~ 1.0，亮度/音量比例；episode 时存方向(1 下一集/-1 上一集)
  final Duration? position; // seek 目标位置
  final String? label; // episode 切换提示文案
}

class PlayerInteractions extends ChangeNotifier {
  PlayerInteractions({
    required this.player,
    required this.available,
    required this.baseSpeed,
    required this.onTogglePlayback,
    this.onFullscreen,
    this.onEpisode,
    this.episodeAvailable,
    this.onSeek,
    this.initialBrightness = 1.0,
    this.initialVolume,
    this.onGestureStart,
  }) {
    _brightness = initialBrightness.clamp(.05, 1.0);
    _volumeMemory = (initialVolume ?? 100).clamp(0.0, 100.0);
    _playing = player.stream.playing.listen((playing) {
      // 滑动快进期间主动暂停画面做冻结预览，不视为外部打断
      if (!playing && !_pausedForSeek) {
        cancel(GestureInterruptReason.playbackPaused);
      }
    });
  }

  final Player player;
  final bool Function() available;
  final double Function() baseSpeed;
  final VoidCallback onTogglePlayback;
  final VoidCallback? onFullscreen;
  final String Function(int direction)? onEpisode;

  /// 该方向是否还有可切的分集：边界时竖滑改走橡皮筋阻尼，别让人误以为能切。
  /// 不传（旧调用方/测试）视为总是可切。
  final bool Function(int direction)? episodeAvailable;
  final Future<void> Function(Duration)? onSeek;

  /// 跨剧沿用的手感：遮罩亮度与播放器音量
  final double initialBrightness;
  final double? initialVolume;

  /// 手指按下即通知（连播倒计时等外部状态据此让位）
  final VoidCallback? onGestureStart;
  late final StreamSubscription<bool> _playing;
  Timer? _holdTimer;
  Timer? _hintTimer;
  Timer? _rateEaseTimer;
  Future<void> _rates = Future<void>.value();

  /// 竖屏全屏下「竖滑切集」的画面跟手位移（逻辑像素，上滑为正）。
  /// 只在竖屏全屏形态被画面层读取；其它形态手势照常切集、不产生位移。
  final ValueNotifier<double> episodeDrag = ValueNotifier<double>(0);
  Timer? _dragRelease;

  /// 手势单独开关（个性化页可关，进页时由 PlayerScreen 按偏好赋值）：
  /// 双击快进快退 / 长按倍速 / 长按上滑锁定倍速。
  bool doubleTapSeekEnabled = true;
  bool longPressSpeedEnabled = true;
  bool swipeLockEnabled = true;

  /// 松手后把画面弹回原位。测试环境直接归零，避免 fake-async 残留 timer。
  void _releaseEpisodeDrag() {
    _dragRelease?.cancel();
    _dragRelease = null;
    final start = episodeDrag.value;
    if (start.abs() < 1 || Motion.inTest) {
      episodeDrag.value = 0;
      return;
    }
    final began = DateTime.now();
    _dragRelease = Timer.periodic(const Duration(milliseconds: 16), (timer) {
      final double t = (DateTime.now().difference(began).inMilliseconds / 170)
          .clamp(0.0, 1.0)
          .toDouble();
      if (t >= 1) {
        episodeDrag.value = 0;
        timer.cancel();
        _dragRelease = null;
      } else {
        final remaining = 1 - t;
        episodeDrag.value = start * remaining * remaining;
      }
    });
  }

  final Set<int> _pointers = {};
  int? _pointer;
  Offset? _origin;
  Offset? _lastPosition;
  Offset? _lastTapOrigin;
  bool _swipeEnabled = false;
  bool _moved = false;
  bool _held = false;
  bool _boosting = false;
  bool _keyboardHold = false;
  bool _cancelUntilRelease = false;
  bool _disposed = false;
  double _unmutedVolume = 100;
  String _feedback = '';
  DateTime _ignoreTapUntil = DateTime(2000);
  SwipeAction _swipeAction = SwipeAction.none;
  GestureHudState _hudState = const GestureHudState();
  double _brightness = 1.0;
  bool _brightnessViaSystem = false;
  bool _pausedForSeek = false;
  bool _wasPlayingBeforeSeek = false;
  double _initialBrightness = 0.5;
  double _initialVolume = 100;
  double _volumeMemory = 100;
  double _originPositionMs = 0;
  double _viewHeight = 0.0;
  double _viewWidth = 0.0;

  /// 竖滑手势的方向在起手时锁一次：中途回拖只收位移，不允许方向翻转
  /// （否则预览会在上一集/下一集之间跳，看着像「弹回来」）。
  bool? _episodeForward;
  bool _episodeThresholdBuzzed = false;
  Timer? _hudTimer;

  // —— 长按倍速：横向换档 + 顶部区域锁定（交互对齐 HGhubX mobileHold）——
  /// 倍速档位：短剧场景拉大跨度更实用，取 1.5 / 3 / 6 三档。
  static const List<double> _speedSteps = [1.5, 3, 6];
  /// 每档横向位移（逻辑像素）：滑满一格换一档。
  static const double _speedNotchPx = 28.0;
  /// 转向判定防抖：位移超过该值才算真实调头，从极值点重算锚点。
  static const double _reversalSlopPx = 6.0;
  /// 锁定区：顶部 36% 全宽固定区域（替代旧 -48dp 触发 / -36dp 回滞）。
  static const double _lockZoneFraction = 0.36;
  /// 区内起手需主动上移约 8dp 才进入待锁，原地长按松手不锁定。
  static const double _lockInZoneTravelPx = 8.0;
  /// 区外上滑进入「接近锁定」的纵向阈值：以纵向为主（rise ≥ 1.2|dx|）。
  static const double _lockApproachPx = 22.0;
  /// 接近锁定后的续程阈值：放宽横向容差（|dx| ≤ 88）。
  static const double _lockRetreatPx = 14.0;
  static const double _lockApproachSidePx = 88.0;
  bool _speedLockReady = false;
  bool _speedLocked = false;
  /// 上滑接近锁定区途中：倍速冻结不动档，松手点在区内才落锁。
  bool _speedLockApproaching = false;
  /// 当前档位索引（_speedSteps 下标）；长按触发时按原速选起步档。
  int _holdStep = 1;
  /// 换档锚点 / 转向极值 / 方向：反向调档从转向点重算，不退回旧档位。
  double _holdAnchorX = 0;
  double _holdExtremeX = 0;
  int _holdDirection = 0;
  /// 当前横向调速行程的参考点：斜滑（横向为主）也计入换档位移。
  double _holdLaneX = 0;
  double _holdLaneY = 0;
  /// 手指最低点（最靠下位置）：区内起手用它判断是否真的向上走了。
  double _holdLowY = 0;
  double _holdLowX = 0;

  // —— 连点快进组合窗（同侧 650ms 内的连续双击逐次累计）——
  static const int _multiTapWindowMs = 650;
  static const int multiTapSeekSeconds = 10;
  int _multiTapSteps = 0;
  bool? _multiTapForward;
  DateTime _multiTapLastAt = DateTime(2000);
  Timer? _multiTapWindow;

  GestureHudState get hudState => _hudState;
  double get brightness => _brightness;

  /// 当前音量（0~100），供播放页持久化后跨剧沿用
  double get volume => _volumeMemory;
  bool get isBrightnessActive => _hudState.type == SwipeAction.brightness;
  Offset? get lastTapOrigin => _lastTapOrigin;
  double get viewWidth => _viewWidth;

  void setBrightnessDirect(double value) {
    if (_disposed) return;
    _applyBrightness(value);
    _showHud(SwipeAction.brightness, _brightness);
  }

  /// 亮度统一出口：Android 走窗口真实亮度（与系统同一套背光，不突兀），
  /// 平台不支持时退回画面遮罩模拟。
  void _applyBrightness(double value) {
    _brightness = value.clamp(0.01, 1.0);
    if (_brightnessViaSystem) {
      unawaited(ScreenBrightness.apply(_brightness));
    }
  }

  /// 以系统当前亮度为起点，并把后续调节切到「真实亮度」模式。
  Future<void> adoptSystemBrightness(double systemValue) async {
    if (_disposed) return;
    _brightness = systemValue.clamp(0.01, 1.0);
    final ok = await ScreenBrightness.apply(_brightness);
    if (_disposed) return;
    // 通道不可用时保持遮罩模拟，保证亮度依然可调
    _brightnessViaSystem = ok;
    notifyListeners();
  }

  /// 退出播放器：恢复「跟随系统亮度」，别把用户的系统亮度留在被改过的状态。
  Future<void> releaseBrightness() async {
    if (_disposed) return;
    if (_brightnessViaSystem) await ScreenBrightness.followSystem();
  }

  /// 亮度是否已交给系统背光（true 时画面不该再叠黑纱）。
  bool get brightnessViaSystem => _brightnessViaSystem;

  void dismissBrightnessHud() {
    _scheduleDismissHud();
  }

  /// 进入安静期：滑动调进度提交后调用，期间提示不再唤出工具栏。
  void enterQuietPeriod() {
    _quietUntil = DateTime.now().add(const Duration(milliseconds: 1600));
  }

  String get feedback => _feedback;
  bool get boosting => _boosting;

  /// 倍速是否处于「锁定」态：锁定后轻点画面恢复原速，而不是切控制栏。
  bool get speedLocked => _speedLocked;

  /// 锁定预备态：上滑超过阈值、松手即锁定（供倍速胶囊切强调样式）。
  bool get speedLockReady => _speedLockReady;

  /// 长按倍速的当前速率：跟随横向换档实时变化（锁定后保留锁定档位，
  /// 供倍速胶囊展示；未在倍速流程中时胶囊不展示，取值无副作用）。
  double get boostSpeed => _speedSteps[_holdStep];

  /// 倍速档位表与当前档下标：胶囊刻度药丸据此渲染，随换档同步点亮。
  List<double> get speedDetents => _speedSteps;
  int get activeSpeedStep => _holdStep;

  /// 锁定倍速后的轻点恢复：走与长按松手同一套回落曲线，避免速率跳变。
  void restoreFromLock() {
    if (_disposed || !_speedLocked) return;
    _speedLocked = false;
    _easeRateBack();
    _quietUntil = DateTime.now().add(const Duration(milliseconds: 800));
    hint('恢复 ${baseSpeed()} 倍速');
  }

  /// 记一次同侧双击步进，返回含本次的累计秒数；换侧或超出 650ms 窗口
  /// 重新从一步计起。窗口到期由定时器清零，连点节奏由调用方维持。
  int registerMultiTap({required bool forward}) {
    if (_disposed) return 0;
    final now = DateTime.now();
    final continuing =
        _multiTapForward == forward &&
        now.difference(_multiTapLastAt).inMilliseconds <= _multiTapWindowMs;
    _multiTapSteps = continuing ? _multiTapSteps + 1 : 1;
    _multiTapForward = forward;
    _multiTapLastAt = now;
    _multiTapWindow?.cancel();
    _multiTapWindow = Timer(
      const Duration(milliseconds: _multiTapWindowMs),
      () {
        _multiTapSteps = 0;
        _multiTapForward = null;
      },
    );
    return _multiTapSteps * multiTapSeekSeconds;
  }

  /// 外部打断（切集、弹面板等）时连同组合窗一起清掉。
  void _resetMultiTap() {
    _multiTapWindow?.cancel();
    _multiTapWindow = null;
    _multiTapSteps = 0;
    _multiTapForward = null;
  }

  /// 安静期：滑动调进度刚结束时，提示照弹但不该把工具栏唤出来，
  /// 否则「快进至 xx」的提示会把控制条重新顶到画面上。
  bool get quiet => DateTime.now().isBefore(_quietUntil);
  DateTime _quietUntil = DateTime(2000);
  bool get suppressTap => DateTime.now().isBefore(_ignoreTapUntil);
  Future<void> get pendingRates => _rates;

  void hint(String message, {bool persistent = false}) {
    if (_disposed) return;
    _hintTimer?.cancel();
    if (_feedback != message) {
      _feedback = message;
      notifyListeners();
    }
    if (!persistent && message.isNotEmpty) {
      _hintTimer = Timer(const Duration(milliseconds: 1200), () {
        hint(
          _boosting ? '${_speedSteps[_holdStep]} 倍速 · 松开恢复' : '',
          persistent: true,
        );
      });
    }
  }

  Future<void> applySpeed() => _setRate(baseSpeed());

  Future<void> _setRate(double value) {
    _rates = _rates
        .catchError((Object _) {})
        .then((_) => player.setRate(value));
    unawaited(
      _rates.catchError((Object _) {
        hint('倍速调整失败，请重试');
      }),
    );
    return _rates;
  }

  // 滑动快进步长随片长自适应：滑满 1/3 屏宽 ≈ 片长的 1/6
  // （短剧 90 秒 → 约 15 秒/次；60 秒 → 10 秒；长视频封顶 120 秒防失控）
  double _seekSecondsPerThird() {
    final durationMs = player.state.duration.inMilliseconds;
    if (durationMs <= 0) return 5.0;
    return (durationMs / 6000.0).clamp(5.0, 120.0);
  }

  void _beginHold({bool keyboard = false}) {
    if (!available() || _holdTimer != null || _boosting) return;
    // 长按倍速被关掉时只保留键盘长按（方向键长按快进）路径。
    if (!longPressSpeedEnabled && !keyboard) return;
    _keyboardHold = keyboard;
    _holdTimer = Timer(const Duration(milliseconds: 350), () {
      _holdTimer = null;
      if (_disposed ||
          !available() ||
          !player.state.playing ||
          player.state.completed) {
        return;
      }
      _boosting = true;
      _held = true;
      _rateEaseTimer?.cancel();
      // 档位制起步：默认从 3.0 起步；原速已达 3.0 及以上时从 6.0 起步，
      // 避免「长按反而降速」的观感。锚点、行程与最低点一并复位。
      _holdStep = baseSpeed() >= 3 ? 2 : 1;
      _holdAnchorX = _holdExtremeX = _holdLaneX = _origin?.dx ?? 0;
      _holdLaneY = _holdLowY = _origin?.dy ?? 0;
      _holdLowX = _origin?.dx ?? 0;
      _holdDirection = 0;
      _speedLockReady = false;
      _speedLockApproaching = false;
      unawaited(_setRate(_speedSteps[_holdStep]));
      hint('${_speedSteps[_holdStep]} 倍速 · 松开恢复', persistent: true);
    });
  }

  void _endHold({bool tap = false, bool silent = false}) {
    final wasKeyboard = _keyboardHold;
    final boosted = _boosting;
    _holdTimer?.cancel();
    _holdTimer = null;
    _keyboardHold = false;
    _boosting = false;
    if (boosted) {
      _easeRateBack();
      if (!silent) {
        // 提示照弹，但安静期内不把工具栏顶出来（与滑动 seek 松手同一套
        // 机制），否则松开倍速的瞬间控制条又弹回画面上
        _quietUntil = DateTime.now().add(const Duration(milliseconds: 800));
        hint('恢复 ${baseSpeed()} 倍速');
      }
    } else if (tap && wasKeyboard) {
      seek(5);
    }
  }

  /// 长按倍速期间的移动处理（交互对齐 HGhubX moveSpeedHold）：
  /// 顶部 36% 全宽为锁定区——区外滑入即待锁、区内起手需上移约 8dp；
  /// 上滑接近锁定途中倍速冻结；其余按横向行程换档，斜滑（横向为主）同样计入。
  void _updateSpeedHold(Offset point) {
    final boundary = _viewHeight * _lockZoneFraction;
    final inUpperZone = _viewWidth > 0 &&
        _viewHeight > 0 &&
        point.dx >= 0 &&
        point.dx <= _viewWidth &&
        point.dy >= 0 &&
        point.dy <= boundary;
    // 最低点只降不升：区内起手用它判断是否真的向上走了。
    if (point.dy > _holdLowY) {
      _holdLowY = point.dy;
      _holdLowX = point.dx;
    }
    final upFromLow = _holdLowY - point.dy;
    // 待锁：区外滑入即成立；区内起手需主动上移且以纵向为主。
    // 上滑锁定被关掉时整段判定短路，长按只走横向调速。
    final armed =
        swipeLockEnabled &&
        inUpperZone &&
        (_speedLockReady ||
            _holdLowY > boundary ||
            (upFromLow >= _lockInZoneTravelPx &&
                upFromLow >= (point.dx - _holdLowX).abs() * 1.2));
    final dx = point.dx - _holdLaneX;
    final rise = _holdLaneY - point.dy;
    // 上滑接近锁定：进入段以纵向为主（rise ≥ 22 且 ≥ 1.2|dx|），
    // 续程放宽横向容差（rise ≥ 14 且 |dx| ≤ 88）。
    final approaching =
        swipeLockEnabled &&
        (armed ||
            (!_speedLockReady &&
                (_speedLockApproaching
                    ? rise >= _lockRetreatPx && dx.abs() <= _lockApproachSidePx
                    : rise >= _lockApproachPx && rise >= dx.abs() * 1.2)));
    if (approaching) {
      // 上滑途中冻结当前倍速：只更新待锁与提示，不动档位。
      _speedLockApproaching = true;
      if (!_speedLockReady && armed) {
        _speedLockReady = true;
        AppHaptics.selection();
        hint('${_speedSteps[_holdStep]} 倍速 · 松手锁定', persistent: true);
      }
      return;
    }
    if (_speedLockApproaching) {
      // 从上滑中退回：解除待锁，并以当前点重开一段横向调速行程。
      _speedLockApproaching = false;
      _speedLockReady = false;
      _holdAnchorX = _holdExtremeX = point.dx;
      _holdDirection = 0;
      _holdLaneX = point.dx;
      _holdLaneY = point.dy;
      if (inUpperZone) {
        // 区内重新横向调速时重置最低点，别让旧低点吞掉下一次上滑。
        _holdLowY = point.dy;
        _holdLowX = point.dx;
      }
      return;
    }
    // 横向调速行程：横向位移 ≥ 12 且以横向为主（含斜滑）才换档。
    final steer = dx.abs() >= 12 && (rise <= 0 || dx.abs() >= rise * 0.84);
    if (steer) {
      _holdLaneX = point.dx;
      _holdLaneY = point.dy;
      if (inUpperZone) {
        // 区内新的横向行程不计入下一次纵向起手判定。
        _holdLowY = point.dy;
        _holdLowX = point.dx;
      }
    }
    final step = _trackSpeedDetent(point.dx);
    if (step != _holdStep) {
      _holdStep = step;
      AppHaptics.selection();
      hint('${_speedSteps[_holdStep]} 倍速 · 松开恢复', persistent: true);
      unawaited(_setRate(_speedSteps[_holdStep]));
    }
  }

  /// 横向换档（对齐 HGhubX trackSpeedDetent）：小幅抖动保持原方向；
  /// 真实调头从极值点重算锚点，反向不必先退回上次换档位置；
  /// 滑到两端后锚点贴住极值，再反向立即从端点起算。
  int _trackSpeedDetent(double x) {
    final fromExtreme = x - _holdExtremeX;
    if (fromExtreme.abs() >= _reversalSlopPx &&
        (fromExtreme > 0 ? 1 : -1) != _holdDirection) {
      _holdAnchorX = _holdExtremeX;
      _holdDirection = fromExtreme > 0 ? 1 : -1;
    }
    if ((x - _holdExtremeX) * _holdDirection > 0) _holdExtremeX = x;
    final notches = ((x - _holdAnchorX) / _speedNotchPx).truncate();
    final maxStep = _speedSteps.length - 1;
    final step = (_holdStep + notches).clamp(0, maxStep);
    final atEnd = (_holdDirection == 1 && step == maxStep) ||
        (_holdDirection == -1 && step == 0);
    _holdAnchorX = atEnd
        ? _holdExtremeX
        : _holdAnchorX + (step - _holdStep) * _speedNotchPx;
    return step;
  }

  // 松开长按加速后先回 1.5 倍再回正常倍速，避免速率瞬间跳变
  void _easeRateBack() {
    _rateEaseTimer?.cancel();
    final base = baseSpeed();
    if (base >= 1.5) {
      unawaited(_setRate(base));
      return;
    }
    unawaited(_setRate(1.5));
    _rateEaseTimer = Timer(const Duration(milliseconds: 160), () {
      if (!_disposed) unawaited(_setRate(baseSpeed()));
    });
  }

  // 滑动快进时冻结画面：暂停播放让画面停在当前帧，预览更直观
  void _pauseForSeekPreview() {
    if (_pausedForSeek || !player.state.playing) return;
    _pausedForSeek = true;
    _wasPlayingBeforeSeek = true;
    unawaited(player.pause());
  }

  void _resumeAfterSeek() {
    if (!_pausedForSeek) return;
    _pausedForSeek = false;
    if (_wasPlayingBeforeSeek && !_disposed) unawaited(player.play());
  }

  void cancel([
    GestureInterruptReason reason = GestureInterruptReason.pointerCancel,
  ]) {
    if (_disposed) return;
    _dragRelease?.cancel();
    _dragRelease = null;
    episodeDrag.value = 0;
    // 任何打断都退出锁定/预备态：锁定中的倍速直接回原速，不留悬空状态。
    _speedLockReady = false;
    _speedLockApproaching = false;
    if (_speedLocked) {
      _speedLocked = false;
      unawaited(_setRate(baseSpeed()));
    }
    _resetMultiTap();
    if (_pointers.isNotEmpty) {
      _cancelUntilRelease = true;
      _ignoreTapUntil = DateTime.now().add(const Duration(milliseconds: 600));
    }
    _pointer = null;
    _origin = null;
    _lastPosition = null;
    _hudTimer?.cancel();
    if (_hudState.type != SwipeAction.none) {
      _hudState = const GestureHudState();
      notifyListeners();
    }
    _endHold(silent: true);
    _resumeAfterSeek();
    hint('');
  }

  void pointerDown(
    PointerDownEvent event, {
    required bool swipeEnabled,
    double width = 0.0,
    required double height,
    bool suppressHold = false,
  }) {
    _pointers.add(event.pointer);
    if (_pointers.length != 1 || _cancelUntilRelease) {
      // 第二根手指按下属多点触控打断；其余走默认指针取消路径。
      cancel(
        _pointers.length > 1
            ? GestureInterruptReason.multiTouch
            : GestureInterruptReason.pointerCancel,
      );
      return;
    }
    if (!available() || event.buttons != kPrimaryButton) return;
    onGestureStart?.call();
    _pointer = event.pointer;
    _origin = _lastPosition = _lastTapOrigin = event.localPosition;
    _viewHeight = height;
    _viewWidth = width;
    // 左右边缘留出系统返回手势禁区，避免与滑动快进/快退冲突
    _swipeEnabled =
        swipeEnabled &&
        event.kind == PointerDeviceKind.touch &&
        (width <= 0 ||
            (event.localPosition.dx > 24 &&
                event.localPosition.dx < width - 24));
    _moved = _held = false;
    _swipeAction = SwipeAction.none;
    _episodeForward = null;
    _episodeThresholdBuzzed = false;
    _dragRelease?.cancel();
    _dragRelease = null;
    episodeDrag.value = 0;

    if (_swipeEnabled && width > 0) {
      // 记录起始值，后续在 pointerMove 里根据方向选择分支
      _initialBrightness = _brightness;
      // 音量以记忆值为起点（换源后播放器音量会被重置），并同步回记忆
      final currentVolume = player.state.volume;
      if (currentVolume > 0) _volumeMemory = currentVolume;
      _initialVolume = _volumeMemory;
      final pos = player.state.position.inMilliseconds;
      _originPositionMs = pos.isFinite ? pos.toDouble() : 0.0;
    }
    // 竖屏全屏下控制栏可见时，底部控制带也要放行竖滑切集。此时不能启动
    // 长按计时：否则用户按住控制栏按钮会被抢成 2 倍速。竖滑本身由
    // pointerMove 的方向锁判定，不依赖长按。
    if (!suppressHold) _beginHold();
  }

  void pointerMove(PointerMoveEvent event) {
    if (_pointer != event.pointer || _origin == null) return;
    _lastPosition = event.localPosition;
    final diff = event.localPosition - _origin!;
    if (diff.distance > 12) {
      _moved = true;
      // 倍速已触发时移动不再取消倍速：手指移动改走「上滑锁定」手势
      // （见下方 _boosting 分支）；未触发的长按照旧取消计时。
      if (!_boosting) _endHold();
    }
    // 长按倍速期间：移动只用于横向换档与顶部区域锁定，不进入滑动分支
    // ——倍速与滑动天然互斥（移动会先取消未触发的长按）。
    if (_boosting) {
      _updateSpeedHold(event.localPosition);
      return;
    }
    if (!_swipeEnabled || !_moved || _viewHeight <= 0 || _viewWidth <= 0)
      return;

    // 首次进入时根据位移方向锁定分支
    if (_swipeAction == SwipeAction.none) {
      final absDx = diff.dx.abs();
      final absDy = diff.dy.abs();
      // 水平位移显著大于垂直 → seek。
      if (absDx > absDy * 1.2 && absDx > 15) {
        _swipeAction = SwipeAction.seek;
        _pauseForSeekPreview();
      } else if (absDy > absDx * 1.2 && absDy > 15) {
        // 垂直位移：左 25% 亮度 / 右 25% 音量，中间竖滑切上/下集
        final x = event.localPosition.dx;
        if (x < _viewWidth * 0.25) {
          _swipeAction = SwipeAction.brightness;
          _initialBrightness = _brightness;
        } else if (x > _viewWidth * 0.75) {
          _swipeAction = SwipeAction.volume;
        } else if (onEpisode != null) {
          _swipeAction = SwipeAction.episode;
        }
      }
    }
    if (_swipeAction == SwipeAction.none) return;

    if (_swipeAction == SwipeAction.brightness) {
      final dy = _origin!.dy - event.localPosition.dy; // 向上滑动 = 变亮
      final deltaRatio = dy / (_viewHeight * 0.35);
      // 亮度：Android 直接改窗口真实亮度，其他平台退回遮罩模拟
      _applyBrightness(_initialBrightness + deltaRatio);
      _showHud(SwipeAction.brightness, _brightness);
    } else if (_swipeAction == SwipeAction.volume) {
      final dy = _origin!.dy - event.localPosition.dy; // 向上滑动 = 加音量
      final deltaRatio = dy / (_viewHeight * 0.35);
      final newVol = (_initialVolume + deltaRatio * 100).clamp(0.0, 100.0);
      unawaited(player.setVolume(newVol));
      if (newVol > 0) {
        _unmutedVolume = newVol;
        _volumeMemory = newVol;
      }
      _showHud(SwipeAction.volume, newVol / 100.0);
    } else if (_swipeAction == SwipeAction.seek) {
      // 水平滑动：向右 = 快进，向左 = 后退；步长随片长自适应
      final dx = event.localPosition.dx - _origin!.dx;
      final secondsDelta = (dx / (_viewWidth * 0.33)) * _seekSecondsPerThird();
      final durationMs = player.state.duration.inMilliseconds;
      var target = (_originPositionMs + secondsDelta * 1000).round();
      if (durationMs > 0) target = target.clamp(0, durationMs);
      target = target.clamp(0, const Duration(hours: 10).inMilliseconds);
      final targetDur = Duration(milliseconds: target);
      final progress = durationMs > 0 ? target / durationMs : 0.0;
      // 滑动过程只刷新 HUD 预览（数值由手指位移直接算出，天然跟手），
      // 不做真实 seek——逐帧 seek 会让解码器反复缓冲、画面追不上手；
      // 最终位置在 pointerUp 一次性提交。
      _showHud(SwipeAction.seek, progress, position: targetDur);
    } else if (_swipeAction == SwipeAction.episode) {
      // 竖滑切集：拖动全程只做「跟手位移 + 目标集预览」，真正换集推迟
      // 到 pointerUp。旧实现在越过阈值那一帧就调 onEpisode → _play 里
      // 同步走 cancel()，把 episodeDrag 归零、_origin 置空，画面当场
      // 弹回原位、手势后半程还失效——正是「有时还会弹回来」。
      final dy = _origin!.dy - event.localPosition.dy; // 上滑为正
      _episodeForward ??= dy >= 0;
      final forward = _episodeForward!;
      // 沿锁定方向的净位移：中途反向回拖只收位移，不翻方向。
      final signed = forward ? dy : -dy;
      final available = episodeAvailable?.call(forward ? 1 : -1) ?? true;
      // 边界用橡皮筋：位移压到约 1/3 且封顶 8% 屏高，明显「拉不动」，
      // 配合预览里的「已经是最后一集」，不再误导用户以为还能切。
      final factor = available ? 0.85 : 0.25;
      final limit = _viewHeight * (available ? 0.32 : 0.08);
      final magnitude = (signed * factor).clamp(0.0, limit);
      episodeDrag.value = forward ? magnitude : -magnitude;
      final crossed = signed >= _viewHeight * 0.20;
      if (crossed != _episodeThresholdBuzzed) {
        _episodeThresholdBuzzed = crossed;
        if (crossed) {
          AppHaptics.selection();
          _showHud(
            SwipeAction.episode,
            forward ? 1 : -1,
            label: available
                ? (forward ? '松手看下一集' : '松手看上一集')
                : (forward ? '已经是最后一集' : '已经是第一集'),
          );
        }
      }
    }
  }

  void pointerUp(PointerUpEvent event) {
    _pointers.remove(event.pointer);
    final origin = _origin;
    final forward = _episodeForward ?? true;
    final dy = origin != null
        ? origin.dy - (_lastPosition ?? event.localPosition).dy
        : 0.0;
    final signed = forward ? dy : -dy;
    // 松手才决定要不要换集：拖动中不碰播放器状态，全程画面跟手。
    final episodeSwitch =
        !_cancelUntilRelease &&
        _pointer == event.pointer &&
        origin != null &&
        _swipeAction == SwipeAction.episode &&
        onEpisode != null &&
        signed >= _viewHeight * 0.20 &&
        (episodeAvailable?.call(forward ? 1 : -1) ?? true);
    if (episodeSwitch) {
      // _play 里的 cancel() 会同步把位移归零（新集从原位出画），
      // 不能同时跑弹簧回弹，否则会看到「先弹回再切」的两次位移。
      _dragRelease?.cancel();
      _dragRelease = null;
    } else {
      // 松手即开始回弹，所有收尾分支（含取消/异常）都不会留下位移。
      _releaseEpisodeDrag();
    }
    if (_cancelUntilRelease) {
      _ignoreTapUntil = DateTime.now().add(const Duration(milliseconds: 600));
      if (_pointers.isEmpty) _cancelUntilRelease = false;
      return;
    }
    if (_pointer != event.pointer || origin == null) return;
    final delta = (_lastPosition ?? event.localPosition) - origin;

    if (_swipeAction == SwipeAction.seek) {
      // 提交最终的 seek 位置（与滑动预览同一套自适应步长，保证所见即所得）
      final dx = delta.dx;
      final secondsDelta = (dx / (_viewWidth * 0.33)) * _seekSecondsPerThird();
      final durationMs = player.state.duration.inMilliseconds;
      var target = (_originPositionMs + secondsDelta * 1000).round();
      if (durationMs > 0) target = target.clamp(0, durationMs);
      target = target.clamp(0, const Duration(hours: 10).inMilliseconds);
      if ((target - _originPositionMs).abs() > 100) {
        unawaited((onSeek ?? player.seek)(Duration(milliseconds: target)));
      }
      _resumeAfterSeek();
      _scheduleDismissHud();
      enterQuietPeriod();
    } else if (_swipeAction == SwipeAction.brightness ||
        _swipeAction == SwipeAction.volume) {
      _scheduleDismissHud();
    } else if (_swipeAction == SwipeAction.episode) {
      if (episodeSwitch) {
        onEpisode!(forward ? 1 : -1);
        // 宿主 _play 通常已用 cancel() 归零；状态守卫直接返回时也必须
        // 收尾，不能把画面留在偏移位置或留下回弹定时器。
        _dragRelease?.cancel();
        _dragRelease = null;
        episodeDrag.value = 0;
      } else {
        // 到了边界或没滑够：轻震一下，明确「这次没有切集」。
        if (signed >= _viewHeight * 0.20) AppHaptics.light();
        _scheduleDismissHud();
      }
    }

    if (_moved || _held) {
      _ignoreTapUntil = DateTime.now().add(const Duration(milliseconds: 600));
    }
    _pointer = null;
    _origin = null;
    // 长按倍速区域锁定：待锁且松手点仍在顶部区内才落锁，保持当前档位
    // 等待轻点恢复；滑出区外松手照常回落原速。清 _boosting 让 _endHold 跳过恢复。
    if (_boosting && _speedLockReady) {
      final release = _lastPosition ?? event.localPosition;
      final releaseInZone = _viewHeight > 0 &&
          release.dy >= 0 &&
          release.dy <= _viewHeight * _lockZoneFraction &&
          (_viewWidth <= 0 ||
              (release.dx >= 0 && release.dx <= _viewWidth));
      if (releaseInZone) {
        _speedLocked = true;
        _speedLockReady = false;
        _speedLockApproaching = false;
        _boosting = false;
        _quietUntil = DateTime.now().add(const Duration(milliseconds: 800));
        hint('${_speedSteps[_holdStep]} 倍速已锁定 · 轻点恢复', persistent: true);
      }
    }
    _endHold();
  }

  void pointerCancel(PointerCancelEvent event) {
    _pointers.remove(event.pointer);
    cancel();
    _ignoreTapUntil = DateTime.now().add(const Duration(milliseconds: 600));
    if (_pointers.isEmpty) _cancelUntilRelease = false;
  }

  void _showHud(
    SwipeAction action,
    double value, {
    Duration? position,
    String? label,
  }) {
    if (_disposed) return;
    _hudTimer?.cancel();
    _hudState = GestureHudState(
      type: action,
      value: value,
      position: position,
      label: label,
    );
    notifyListeners();
  }

  void _scheduleDismissHud() {
    _hudTimer?.cancel();
    _hudTimer = Timer(const Duration(milliseconds: 1000), () {
      if (_disposed) return;
      _hudState = const GestureHudState();
      notifyListeners();
    });
  }

  void seek(int seconds) {
    if (!available() || player.state.duration <= Duration.zero) return;
    _endHold();
    final target = (player.state.position.inMilliseconds + seconds * 1000)
        .clamp(0, player.state.duration.inMilliseconds);
    unawaited((onSeek ?? player.seek)(Duration(milliseconds: target)));
    hint('${seconds > 0 ? '快进至' : '后退至'} ${formatPosition(target / 1000)}');
  }

  void changeVolume(double delta) {
    if (!available()) return;
    final volume = (player.state.volume + delta).clamp(0.0, 100.0);
    unawaited(player.setVolume(volume));
    if (volume > 0) {
      _unmutedVolume = volume;
      _volumeMemory = volume;
    }
    hint(volume == 0 ? '已静音' : '音量 ${volume.round()}%');
  }

  void toggleMute() {
    if (!available()) return;
    final current = player.state.volume;
    if (current > 0) {
      _unmutedVolume = current;
      _volumeMemory = current;
    }
    final target = current > 0 ? 0.0 : _unmutedVolume;
    unawaited(player.setVolume(target));
    hint(target == 0 ? '已静音' : '音量 ${target.round()}%');
  }

  KeyEventResult key(KeyEvent event) {
    final key = event.logicalKey;
    if (event is KeyUpEvent) {
      if (key == LogicalKeyboardKey.arrowRight && _keyboardHold) {
        _endHold(tap: available());
        return KeyEventResult.handled;
      }
      return KeyEventResult.ignored;
    }
    final hardware = HardwareKeyboard.instance;
    if (hardware.isAltPressed ||
        hardware.isMetaPressed ||
        hardware.isShiftPressed) {
      cancel();
      return KeyEventResult.ignored;
    }
    if (key == LogicalKeyboardKey.f11 || key == LogicalKeyboardKey.keyF) {
      if (event is KeyDownEvent && onFullscreen != null) {
        cancel();
        onFullscreen!();
      }
      return KeyEventResult.handled;
    }
    if (hardware.isControlPressed || !available()) {
      return KeyEventResult.ignored;
    }
    if (key != LogicalKeyboardKey.arrowRight) _endHold();
    if (key == LogicalKeyboardKey.arrowRight) {
      if (event is KeyDownEvent) _beginHold(keyboard: true);
    } else if (key == LogicalKeyboardKey.arrowLeft) {
      seek(-5);
    } else if (key == LogicalKeyboardKey.arrowUp) {
      changeVolume(5);
    } else if (key == LogicalKeyboardKey.arrowDown) {
      changeVolume(-5);
    } else if (key == LogicalKeyboardKey.space ||
        key == LogicalKeyboardKey.mediaPlayPause) {
      if (event is KeyDownEvent) onTogglePlayback();
    } else if (key == LogicalKeyboardKey.keyM) {
      if (event is KeyDownEvent) toggleMute();
    } else if (key == LogicalKeyboardKey.mediaTrackNext ||
        key == LogicalKeyboardKey.mediaTrackPrevious ||
        key == LogicalKeyboardKey.keyN ||
        key == LogicalKeyboardKey.keyP ||
        key == LogicalKeyboardKey.pageDown ||
        key == LogicalKeyboardKey.pageUp) {
      if (event is KeyDownEvent && onEpisode != null) {
        final next =
            key == LogicalKeyboardKey.mediaTrackNext ||
            key == LogicalKeyboardKey.keyN ||
            key == LogicalKeyboardKey.pageDown;
        hint(onEpisode!(next ? 1 : -1));
      }
    } else {
      return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  void dispose() {
    _disposed = true;
    _dragRelease?.cancel();
    _dragRelease = null;
    episodeDrag.dispose();
    _holdTimer?.cancel();
    _hintTimer?.cancel();
    _hudTimer?.cancel();
    _rateEaseTimer?.cancel();
    _multiTapWindow?.cancel();
    _multiTapWindow = null;
    if (_boosting || _speedLocked) unawaited(_setRate(baseSpeed()));
    _boosting = false;
    _speedLocked = false;
    _playing.cancel();
    _pointers.clear();
    super.dispose();
  }
}
