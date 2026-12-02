import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/services.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';
import 'package:window_manager/window_manager.dart';

import 'app_layout.dart';
import 'app_orientation.dart';
import 'app_theme.dart';
import 'motion.dart';
import 'motion_tokens.dart';
import 'battery_level.dart';
import 'catalog_browser.dart' show dramaIsLongDrama;
import 'core_bridge.dart';
import 'danmaku_controller.dart';
import 'danmaku_overlay.dart';
import 'detail_screen.dart';
import 'download_picker.dart';
import 'haptics.dart';
import 'download_summary.dart';
import 'downloads_screen.dart';
import 'follow_state.dart';
import 'folme.dart';
import 'local_store.dart';
import 'models.dart';
import 'playback_loader.dart';
import 'playback_preloader.dart';
import 'playback_recovery.dart';
import 'playback_preferences.dart';
import 'personalization_preferences.dart';
import 'player_status.dart';
import 'related_catalog_screen.dart';
import 'related_dramas.dart';
import 'player_controls.dart';
import 'player_interactions.dart';
import 'player_menu.dart';
import 'player_side_panel.dart';
import 'player_skip_marks.dart';
import 'screen_brightness.dart';
import 'source_search.dart';
import 'spring_transition.dart';
import 'television_controls.dart';
import 'text_input_dismiss.dart';
import 'widgets.dart';
import 'sources_screen.dart';
import 'lan_controller.dart';
import 'lan_screen.dart';
import 'video_enhancement.dart';
import 'video_enhancement_mpv.dart';
import 'video_enhancement_settings.dart';
import 'video_output_size.dart';
import 'app_icons.dart';

/// 画面比例档位：自适应/铺满/拉伸直接换 Video 的 fit；带 aspect 的档位
/// 额外把画面裁进固定比例的框（cover），用来消黑边或统一画面形状。
enum _PlayerFitMode {
  contain('自适应', BoxFit.contain, null),
  cover('铺满裁剪', BoxFit.cover, null),
  fill('拉伸填满', BoxFit.fill, null),
  ratio16x9('16:9', BoxFit.cover, 16 / 9),
  ratio4x3('4:3', BoxFit.cover, 4 / 3),
  ratio9x16('9:16', BoxFit.cover, 9 / 16);

  const _PlayerFitMode(this.label, this.fit, this.aspect);

  final String label;
  final BoxFit fit;
  final double? aspect;
}

/// 播放视图状态：替代旧版 `_showFullscreen` + `_forceLandscape` 两个布尔互相
/// 纠缠的写法（那是「返回/全屏/旋转」三种语义混乱的根源）。
enum PlaybackViewMode {
  /// 视频 + 下方详情面板。
  inline,

  /// 竖屏沉浸（短剧默认形态，长剧也可手动进入）。
  portraitFullscreen,

  /// 横屏全屏。
  landscapeFullscreen,
}

class PlayerScreen extends StatefulWidget {
  const PlayerScreen({
    super.key,
    required this.detail,
    required this.initialIndex,
    required this.repository,
    required this.store,
    this.initialPosition = 0,
    this.localOnly = false,
    this.allowOnlineFallback = true,
    this.mediaId,
    this.playerFactory,
    this.videoBuilder,
    this.handoff,
    this.warmup,
  });
  final DramaDetail detail;
  final int initialIndex;
  final double initialPosition;
  final bool localOnly;
  final bool allowOnlineFallback;
  final String? mediaId;
  final AppRepository repository;
  final LocalStore store;
  final LanIncomingPlayback? handoff;

  /// 启动薄壳的并行取流结果：薄壳拿到详情后立刻在后台解析播放地址，
  /// 播放页建好后直接接手，省一次串行网络等待。只在首次 _play 消费；
  /// 没用上（提前退出）由 dispose 兜底释放会话。
  final Future<PlaybackPlan?>? warmup;
  @visibleForTesting
  final Player Function()? playerFactory;
  @visibleForTesting
  final Widget Function(Widget controls)? videoBuilder;
  @override
  State<PlayerScreen> createState() => _PlayerScreenState();
}

class _PlayerScreenState extends State<PlayerScreen>
    with WidgetsBindingObserver {
  late final Player _player;
  late final VideoController? _video;
  late final VideoEnhancementController _enhancement;
  late final PlaybackLoader _loader;
  late final PlaybackPreloader _preloader;

  /// 启动薄壳的并行取流结果，只在首次 _play 消费一次。
  Future<PlaybackPlan?>? _warmupFuture;
  bool _preloadEnabled = true;
  late final DanmakuController _danmaku;

  /// 解码方式偏好（auto/hw/sw），电视端「有声无画」排查用
  String _decodeMode = playbackDecodeAuto;
  int _seekSequence = 0;
  bool _danmakuEnabled = true;
  double _danmakuSpeed = 1;
  late final PlayerInteractions _interactions;
  double _savedBrightness = 1;
  double _savedVolume = 100;
  Timer? _mediaMemoryTimer;

  /// 播完一集到自动接下一集的等待秒数；0 = 播完立即连播，不显示倒计时。
  static const advanceCountdownSeconds = 0;
  int _advanceSeconds = 0;
  Timer? _advanceTimer;

  /// 最后一集播完的终点态：给「全剧已看完」卡片，提供重播/返回出口。
  bool _finishedAll = false;
  final _playerFocus = FocusNode(debugLabel: 'player-surface');
  final _videoPaneKey = GlobalKey();
  final _menuRevision = ValueNotifier<int>(0);
  final List<StreamSubscription<dynamic>> _subscriptions = [];
  final _recovery = PlaybackRecovery();
  Object _lanIdentity = Object();
  bool _handoffOwned = true;
  double? _lanFirstPosition;
  String? _savedProgressKey;
  // 最近一次 seek 的时间：周期存盘在 seek 后 1s 内挂起，避免把中间
  // 位置/duration 漂移写成分集进度（flush 保存不受此限，不丢进度）。
  DateTime? _lastSeekAt;
  // 本次播放是否已用 notify 通知过「继续观看」（周期保存静默，只在退出/切集时通知一次）。
  bool _watchNotified = false;
  // 位置流重活节流：上次执行时的播放位置（毫秒），-1 表示需要立刻执行一次。
  int _lastAppliedPositionMs = -1;
  // 打开后的首个位置事件只做节流基线：resume 初始位置（上次停留处）落在
  // 片头/片尾区间内不应自动拽走，跳片只对后续的播放推进生效。
  bool _positionPrimed = false;
  static const int _positionApplyStepMs = 150;
  final _health = PlaybackHealth();
  Timer? _saveTimer;
  Timer? _healthTimer;
  Timer? _errorTimer;
  Timer? _pictureInPictureExitTimer;
  Future<void> _operations = Future<void>.value();
  late int _index;
  late final int _profileEpoch;
  int _openedIndex = -1;
  int _generation = 0;
  int _requestedQuality = 0;
  bool _loading = true;
  // 切集两阶段：false=还在解析新地址（旧画面暂停定格在屏上），
  // true=地址已就绪、正在换源出首帧（此刻才允许整幅黑遮罩）。
  bool _swapping = false;
  bool _forceOnline = false;
  bool _localFailure = false;
  bool _fullscreen = false;
  bool _automaticFullscreenSuppressed = false;
  // 短剧竖屏播放：进入即竖屏全屏（_portraitFullscreenApplied 守卫只执行一次），
  // _forceLandscape=用户手动旋转到横屏，_forcePortrait=长剧手动进竖屏全屏。
  bool _forceLandscape = false;
  bool _forcePortrait = false;
  bool _portraitFullscreenApplied = false;
  // 「混入横屏视频自动退全屏」只判首集一次：切集时不再把形态踢回半屏。
  bool _portraitFallbackChecked = false;
  bool _panelOpen = false;
  int _mobileTab = 0;
  bool _autoAdvance = true;
  bool? _systemFullscreen;
  bool _exitImmersive = false;
  Orientation? _lastOrientation;
  bool _closed = false;
  bool _acceptErrors = false;
  bool _foreground = true;
  bool _playIntent = true;

  /// 因进后台而暂停播放，回前台要自动续上（用户自己按暂停的不算）
  bool _resumeAfterBackground = false;
  bool _showControlsOnPlaybackReady = true;
  bool _pendingError = false;
  bool _pictureInPictureSupported = false;
  bool _pictureInPictureActive = false;
  bool _pictureInPictureRequested = false;
  bool _pictureInPictureHandlerInstalled = false;
  AppLifecycleState _lifecycleState = AppLifecycleState.resumed;
  String _loadingMessage = '正在准备播放';
  String? _error;
  String? _saveWarning;
  PlaybackPlan? _plan;
  double _speed = 1;
  double _aspectRatio = 9 / 16;
  _PlayerFitMode _fitMode = _PlayerFitMode.contain;
  double _resumePosition = 0;

  /// 片头/片尾标记（按剧保存在 store 里，播放中据此自动跳过）。
  EpisodeSkipMarks _skipMarks = const EpisodeSkipMarks();

  /// 站源下发的社区跳过预设（秒，真果·鉴详情随播放计划下发）：
  /// 片头结束位置 / 片尾起点距结尾。手动标定优先，缺的段才用预设。
  int _skipIntroSeconds = 0;
  int _skipOutroFromEnd = 0;

  /// 当前这一集是否已跳过片头/片尾：保证一段播放里每段只生效一次。
  bool _introSkipped = false;
  bool _outroSkipped = false;

  /// 跳过倒计时（3 秒可取消）：进片头/片尾区间后先倒计时再执行，
  /// 期间可立即跳过或取消。剩余秒数走 [ValueNotifier] 100ms 一 tick，
  /// 不拖动整个播放页重建；null = 无进行中的倒计时。
  final ValueNotifier<(SkipMarkAction, double)?> _skipCountdown =
      ValueNotifier(null);
  Timer? _skipCountdownTimer;

  /// 标记的存储身份：在线剧按剧 id，本地媒体按 mediaId（两套命名空间）。
  String get _skipMarksId => widget.mediaId ?? widget.detail.drama.id;

  /// 个性化偏好（看剧习惯/手势开关/按分类覆盖）：进页时快照一份，
  /// 播放中途改设置下次进页生效，避免播放中状态被无声改写。
  late final PersonalizationPreferences _personalization = widget
      .store
      .personalization;

  bool _rotating = false;

  /// 首次播放手势引导卡（「双击快进/后退 · 长按倍速 · 上滑锁定」）：
  /// 只对没见过的用户展示一次，5 秒自动消失，点按可提前关闭。
  bool _gestureHintVisible = false;
  Timer? _gestureHintTimer;

  /// 横屏锁屏：锁定期间把屏幕朝向钉在当前方向（旋转设备画面不跟随）。
  bool _screenLocked = false;

  /// 竖屏全屏的选集面板是否已展开（底部滑入、推挤视频那种）。
  bool _episodeSheetOpen = false;
  bool _television = false;
  AppOrientationController? _orientationController;
  late final BatteryLevel _battery;
  bool get _pictureInPictureVisible =>
      _pictureInPictureActive || _pictureInPictureRequested;
  bool get _canUsePictureInPicture =>
      !_television &&
      defaultTargetPlatform == TargetPlatform.android &&
      _pictureInPictureSupported;
  bool get _mobile =>
      !_television &&
      (defaultTargetPlatform == TargetPlatform.android ||
          defaultTargetPlatform == TargetPlatform.iOS);

  /// 短剧竖屏播放形态：手机端且按**整剧**判定为短剧。
  /// 进入播放器直接竖屏全屏，视频保持原始比例；长剧走原行为。
  ///
  /// 判定信号（**不看时长**——时长会漂移：缓存里有无、详情回填自愈，
  /// 同一剧前后判定不一致会让形态在切集时跳变）：
  /// 1) 红果官方竖屏标记按**整剧**聚合：任一集为竖屏即整剧按短剧处理。
  ///    原先取「当前集」的标记，切集会翻转形态（底栏旋转键随之失效）。
  /// 2) 回退全局信号链（显式定性 / 分类标签 / 站源属性，与首页「长剧·短剧」
  ///    分类条同口径，见 catalog_browser.dramaIsLongDrama）。
  bool get _portraitDrama {
    if (!_mobile) return false;
    final verticals = widget.detail.episodes
        .map((episode) => episode.vertical)
        .whereType<bool>()
        .toList();
    if (verticals.isNotEmpty) return verticals.any((vertical) => vertical);
    return !dramaIsLongDrama(
      widget.detail.drama,
      SourceSite.byId(widget.detail.drama.source),
    );
  }

  VideoEnhancementController? get _enhancementForUi =>
      _enhancement.supported ? _enhancement : null;
  PlaybackPreferences get _preferences => PlaybackPreferences(
    speed: _speed,
    quality: _requestedQuality,
    autoAdvance: _autoAdvance,
    danmaku: _danmakuEnabled,
    danmakuSpeed: _danmakuSpeed,
    preload: _preloadEnabled,
    brightness: _interactions.brightness,
    volume: _interactions.volume,
    enhancement: _enhancement.preferences,
  );

  /// 工具行清晰度标签：显示「本集实际播放」的档位（用户定调：界面不再出现
  /// 「自动」这个选项）。站点根本没有画质档位（qualities 全空）时返回空串，
  /// 工具行就不渲染这颗按钮——否则挂个「高清」纯属误导。
  String get _qualityLabel {
    if (_plan?.local == true) return '本地原画';
    // 实际播放档位优先：偏好里存的 1080P 换到只有 720P 的源时，后端会退到
    // 720P 播放（nativePlaybackChoices 找不到该档就不过滤），此时按偏好显示
    // 「1080P」就是在骗人。2160/1440 显示「4K」「2K」。
    final actual = _plan?.quality ?? 0;
    if (actual > 0) return playbackQualityLabel(actual);
    // plan 还没回来（解析中/换源）时才用持久化偏好兜底，避免按钮闪一下消失。
    if (_requestedQuality > 0) return playbackQualityLabel(_requestedQuality);
    final selectable = (_plan?.qualities ?? const <int>[]).where((q) => q > 0);
    if (selectable.isEmpty) return '';
    return playbackQualityLabel(selectable.reduce((a, b) => a > b ? a : b));
  }

  String get _session => _plan?.session ?? '';
  double get _currentPosition =>
      _openedIndex == _index && _player.state.position.inMilliseconds > 0
      ? _player.state.position.inMilliseconds / 1000
      : _resumePosition;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    // 搜索 → 详情 → 播放、榜单/下载等入口会直推 PlayerScreen，不经过
    // 启动薄壳的焦点收口；首帧后再收一次键盘。这里只 hide、不 unfocus，
    // 否则会连播放页自己的遥控/键盘焦点一起移走。
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _closed) return;
      unawaited(hideTextInput());
    });
    // 首帧后再亮手势引导：只在用户没见过且非测试环境时出现。
    // 展示即记「已见」——就算用户 5 秒内杀掉 App，下次也不再打扰。
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _closed) return;
      if (widget.store.gestureHintSeen || Motion.inTest) return;
      setState(() => _gestureHintVisible = true);
      unawaited(widget.store.setGestureHintSeen());
      _gestureHintTimer = Timer(const Duration(seconds: 5), () {
        if (mounted) setState(() => _gestureHintVisible = false);
      });
    });
    _index = widget.initialIndex;
    _profileEpoch = widget.handoff?.profileEpoch ?? widget.store.profileEpoch;
    final preferences = widget.store.playbackPreferences;
    // 个性化：按站源分类覆盖优先（倍速/清晰度/弹幕/预载），缺省跟随播放偏好；
    // 省流模式把高于 720p 的请求压到 720p。
    final sourceClass = SourceSite.classKeyOfId(widget.detail.drama.source);
    _speed = _personalization.speedOverrideFor(sourceClass) ?? preferences.speed;
    _requestedQuality = _personalization.effectiveQuality(
      sourceClass,
      preferences.quality,
    );
    _autoAdvance = preferences.autoAdvance;
    _danmakuEnabled =
        _personalization.danmakuOverrideFor(sourceClass) ?? preferences.danmaku;
    _danmakuSpeed = preferences.danmakuSpeed;
    _preloadEnabled =
        _personalization.preloadOverrideFor(sourceClass) ?? preferences.preload;
    _decodeMode = preferences.decode;
    _skipMarks = widget.store.skipMarksOf(_skipMarksId);
    _loader = PlaybackLoader(widget.repository);
    _preloader = PlaybackPreloader(widget.repository);
    _warmupFuture = widget.warmup;
    _danmaku = DanmakuController(widget.repository)
      ..setEnabled(_danmakuEnabled);
    widget.store.addListener(_accessChanged);
    _player =
        widget.playerFactory?.call() ??
        Player(
          configuration: const PlayerConfiguration(
            // 缓冲 64MB：红果等站点的 CDN 首字节等待实测 0.3~16 秒，
            // 缓冲太小会在源站抖动时直接露底成「卡住」；一集短剧 360p
            // 约 10~30MB，64MB 足够把整集铺满。
            bufferSize: 64 * 1024 * 1024,
            logLevel: MPVLogLevel.error,
          ),
        );
    _video = widget.videoBuilder == null
        ? VideoController(
            _player,
            configuration: VideoControllerConfiguration(
              enableHardwareAcceleration: !Platform.isIOS,
              // 解码方式偏好：auto 传 null 走平台默认（Android=auto-safe），
              // hw=auto-safe / sw=no 在控制器创建时一并下发，避免竞态。
              // 直通档（Android）额外下发 vo=mediacodec_embed 零拷贝直出。
              vo: playbackDecodeVo(_decodeMode),
              hwdec: playbackDecodeHwdec(_decodeMode),
            ),
          )
        : null;
    _enhancement = VideoEnhancementController(
      player: _player,
      video: _video,
      preferences: preferences.enhancement,
      category: widget.detail.drama.category,
      tags: widget.detail.drama.tags,
    );
    _interactions = PlayerInteractions(
      player: _player,
      available: () =>
          !_closed &&
          widget.store.profileEpoch == _profileEpoch &&
          !_loading &&
          _error == null &&
          _foreground &&
          !_panelOpen,
      baseSpeed: () => _speed,
      onTogglePlayback: _togglePlayback,
      onSeek: _seekTo,
      onFullscreen: _fullscreenSupported ? _rotate : null,
      episodeAvailable: (direction) => direction > 0
          ? _index + 1 < widget.detail.episodes.length
          : _index > 0,
      onEpisode: (direction) {
        final next = _index + direction;
        if (next < 0) {
          AppHaptics.light();
          return '已经是第一集';
        }
        if (next >= widget.detail.episodes.length) {
          // 到最后一集（再往上滑）也要有反馈：轻一点，与换集成功的中档震动区分。
          AppHaptics.light();
          return '已经是最后一集';
        }
        unawaited(_play(next));
        return '第 ${widget.detail.episodes[next].number} 集';
      },
      initialBrightness: preferences.brightness,
      initialVolume: preferences.volume,
      // 连播倒计时中用户一碰屏幕就取消，避免和手势打架
      onGestureStart: _cancelAdvanceCountdown,
    );
    // 手势单独开关：双击快进快退 / 长按倍速 / 上滑锁定（个性化页可关）。
    _interactions.doubleTapSeekEnabled = _personalization.doubleTapSeek;
    _interactions.longPressSpeedEnabled = _personalization.longPressSpeed;
    _interactions.swipeLockEnabled = _personalization.swipeLock;
    // 亮度以系统当前亮度为起点：跟系统走才不突兀（之前是画面叠黑纱）
    ScreenBrightness.current().then((value) {
      if (!mounted || _closed || value == null) return;
      unawaited(_interactions.adoptSystemBrightness(value));
    });
    _interactions.addListener(_onInteractionChanged);
    _playerFocus.addListener(() {
      if (!_playerFocus.hasPrimaryFocus && !_closed) {
        _interactions.cancel(GestureInterruptReason.focusLost);
      }
    });
    // 状态区电池：10 秒轮询，读不到数据就整颗不渲染（不打扰播放）。
    _battery = BatteryLevel()..start();
    _configurePictureInPicture();
    _subscriptions.add(
      _player.stream.error.listen((error) {
        if (_enhancement.handlePlaybackError(error)) return;
        if (!_closed && _acceptErrors && mounted && error.trim().isNotEmpty) {
          _queueRecovery();
        }
      }),
    );
    _subscriptions.add(
      _player.stream.completed.listen((completed) {
        if (completed &&
            !_loading &&
            !_closed &&
            _acceptErrors &&
            _error == null) {
          final duration = _player.state.duration;
          // 短剧（几十秒）播完时解码器常停在末尾几秒前，固定 2 秒容差会把
          // 「正常播完」误判成「播放故障」而走进恢复流程；按片长比例放宽。
          final tolerance = Duration(
            milliseconds: (duration.inMilliseconds * .05).round().clamp(
              2000,
              10000,
            ),
          );
          if (duration <= Duration.zero ||
              _player.state.position < duration - tolerance) {
            _queueRecovery();
          } else if (_autoAdvance &&
              _foreground &&
              !_panelOpen &&
              _index + 1 < widget.detail.episodes.length) {
            _startAdvanceCountdown();
          } else {
            _playIntent = false;
            _interactions.cancel(GestureInterruptReason.playbackPaused);
            unawaited(_player.pause());
            unawaited(_saveProgress(flush: true));
            // 只有「最后一集真的播完」才给终点反馈；后台、开着面板、
            // 用户关掉连播等情形保持原来的静默收尾，不误弹卡片。
            if (_autoAdvance &&
                _foreground &&
                !_panelOpen &&
                _index + 1 >= widget.detail.episodes.length &&
                !_finishedAll) {
              setState(() => _finishedAll = true);
            }
          }
        }
      }),
    );
    _subscriptions.add(
      _player.stream.position.listen((position) {
        if (!_closed && _openedIndex == _index && position > Duration.zero) {
          _resumePosition = position.inMilliseconds / 1000;
        }
        // 位置事件可能高达 10+/s，重活按位置增量节流（约 150ms 一次）；
        // 位置回跳/大幅跳转立即执行，避免跳片与握手确认被吞。
        final ms = position.inMilliseconds;
        final delta = ms - _lastAppliedPositionMs;
        if (!_positionPrimed) {
          // 打开后的首个事件（resume 初始位置）只做基线：不自动跳片，
          // 弹幕/预加载/握手照常收敛。
          _positionPrimed = true;
          _lastAppliedPositionMs = ms;
          _syncDanmaku();
          _syncPreload();
          _acknowledgeHandoff();
          return;
        }
        if (_lastAppliedPositionMs >= 0 &&
            delta >= 0 &&
            delta < _positionApplyStepMs) {
          return;
        }
        _lastAppliedPositionMs = ms;
        _applySkipMarks(position);
        _syncDanmaku();
        _syncPreload();
        _acknowledgeHandoff();
      }),
    );
    for (final stream in [
      _player.stream.duration,
      _player.stream.buffer,
      _player.stream.playing,
      _player.stream.buffering,
      _player.stream.rate,
      _player.stream.completed,
    ]) {
      _subscriptions.add(
        stream.listen((_) {
          // 状态切换时补一次轻量同步：位置节流窗口内的弹幕/预加载/握手
          // 在下一次状态事件里立刻收敛。跳片只由位置流驱动——缓冲/暂停
          // 等状态事件不应把暂停在片头区间内的用户拽走。
          _syncDanmaku();
          _syncPreload();
          _acknowledgeHandoff();
        }),
      );
    }
    _subscriptions.add(
      _player.stream.videoParams.listen((parameters) {
        final size = videoDisplaySize(parameters);
        if (size == null || !mounted || _closed) return;
        var fallback = false;
        setState(() {
          _aspectRatio = size.width / size.height;
          // 短剧竖屏全屏里混入横屏视频：contain 会上下大黑边，**首集**自动
          // 退回常规形态（横屏设备仍可自动全屏）；用户手动旋转过则尊重。
          //
          // 只判首集一次：原先每集都判，手势切集遇到横屏素材集就把整个
          // 界面踢回半屏（形态突变）。切集后保持竖屏全屏，横屏素材 contain
          // 居中显示、上下黑边。
          if (!_portraitFallbackChecked) {
            _portraitFallbackChecked = true;
            if (_portraitFullscreenApplied &&
                _fullscreen &&
                !_forceLandscape &&
                _aspectRatio >= 1) {
              _fullscreen = false;
              fallback = true;
            }
          }
        });
        if (fallback) {
          unawaited(_syncPlaybackOrientation(fullscreen: false));
        }
        _scheduleSystemUi();
      }),
    );
    _saveTimer = Timer.periodic(
      const Duration(seconds: 5),
      (_) => _saveProgress(),
    );
    _healthTimer = Timer.periodic(const Duration(seconds: 1), (_) {
      if (!_closed &&
          _acceptErrors &&
          !_loading &&
          _error == null &&
          _health.stalled(
            position: _player.state.position,
            playing: _player.state.playing && _playIntent,
            foreground: _foreground,
            now: DateTime.now(),
          )) {
        unawaited(_recover());
      }
    });
    final handoff = widget.handoff;
    if (handoff != null) {
      handoff.consumed = true;
      handoff.stop = () async {
        if (_handoffOwned && !_closed) await _stopForLan();
      };
    }
    if (_profileEpoch != widget.store.profileEpoch ||
        handoff?.cancelled == true) {
      handoff?.fail('接收用户已变更，推送已取消');
      if (handoff != null)
        unawaited(widget.repository.release(handoff.plan.session));
      _loading = false;
      _swapping = false;
      _error = '播放接收已取消';
    } else {
      _play(
        _index,
        position: widget.initialPosition,
        handoffPlan: handoff?.plan,
      );
    }
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && !_closed) {
        widget.repository.catalogUpdates.publish(
          widget.repository.catalogUpdates.current(widget.detail.drama),
          retryCover: true,
        );
      }
    });
  }

  void _accessChanged() {
    if (!_closed &&
        (widget.store.profileEpoch != _profileEpoch || widget.store.locked)) {
      _preloader.clear();
      _enhancement.suspend();
      _handoffOwned = false;
      _playIntent = false;
      widget.handoff?.fail('接收端用户已变更');
      unawaited(_player.pause());
    }
    if (!_closed &&
        (widget.store.profileEpoch != _profileEpoch ||
            widget.store.locked ||
            !widget.store.allowsSource('hongguo'))) {
      _danmaku.setPlan(null);
    }
  }

  /// 画中画回调单点分发：MethodChannel 的 handler 全局唯一，栈内出现
  /// 第二个播放页（相关推荐接着开剧）会覆盖前一个的 handler，上层退出
  /// 置 null 后下层从此收不到画中画事件。改为静态注册表——每个播放页
  /// 注册自己，回调统一交给栈顶仍存活的实例。
  static final List<_PlayerScreenState> _pipInstances = [];

  void _configurePictureInPicture() {
    if (defaultTargetPlatform != TargetPlatform.android) return;
    _pictureInPictureHandlerInstalled = true;
    if (!_pipInstances.contains(this)) _pipInstances.add(this);
    if (_pipInstances.length == 1) {
      AppDevice.channel.setMethodCallHandler(_handlePictureInPictureCall);
    }
    unawaited(_refreshPictureInPictureStatus());
  }

  static Future<void> _handlePictureInPictureCall(MethodCall call) async {
    if (call.method != 'pictureInPictureChanged') return;
    final arguments = call.arguments;
    final active = arguments is Map && arguments['active'] == true;
    for (final instance in _pipInstances.reversed) {
      // 只派发给栈顶仍存活的播放页：上层已 closed 但尚未 dispose 时，
      // 沿注册表往下找，保证下层播放页的画中画状态不失联。
      if (!instance._closed && instance.mounted) {
        instance._setPictureInPictureStatus(
          active: active,
          delayHiddenPause: !active,
        );
        return;
      }
    }
  }

  Future<void> _refreshPictureInPictureStatus() async {
    if (defaultTargetPlatform != TargetPlatform.android) return;
    try {
      final status = await AppDevice.channel.invokeMapMethod<String, dynamic>(
        'pictureInPictureStatus',
      );
      if (!mounted || _closed) return;
      _setPictureInPictureStatus(
        supported: status?['supported'] == true,
        active: status?['active'] == true,
      );
    } on PlatformException {
      if (mounted && !_closed) {
        _setPictureInPictureStatus(supported: false, active: false);
      }
    } on MissingPluginException {
      if (mounted && !_closed) {
        _setPictureInPictureStatus(supported: false, active: false);
      }
    }
  }

  void _setPictureInPictureStatus({
    bool? supported,
    bool? active,
    bool? requested,
    bool delayHiddenPause = false,
  }) {
    final nextSupported = supported ?? _pictureInPictureSupported;
    final nextActive = active ?? _pictureInPictureActive;
    final nextRequested =
        requested ?? (nextActive ? false : _pictureInPictureRequested);
    void assign() {
      _pictureInPictureSupported = nextSupported;
      _pictureInPictureActive = nextActive;
      _pictureInPictureRequested = nextRequested;
    }

    if (mounted && !_closed) {
      setState(assign);
    } else {
      assign();
    }
    if (_pictureInPictureVisible ||
        _lifecycleState == AppLifecycleState.resumed) {
      _pictureInPictureExitTimer?.cancel();
      _applyLifecycleVisibility(pauseWhenHidden: false);
      return;
    }
    _pictureInPictureExitTimer?.cancel();
    _applyLifecycleVisibility(pauseWhenHidden: !delayHiddenPause);
    if (delayHiddenPause) {
      _pictureInPictureExitTimer = Timer(const Duration(milliseconds: 700), () {
        if (!_closed &&
            !_pictureInPictureVisible &&
            _lifecycleState != AppLifecycleState.resumed) {
          _applyLifecycleVisibility();
        }
      });
    }
  }

  void _applyLifecycleVisibility({bool pauseWhenHidden = true}) {
    final visible =
        _lifecycleState == AppLifecycleState.resumed ||
        _pictureInPictureVisible;
    _foreground = visible;
    _enhancement.setForeground(_foreground);
    _syncDanmaku();
    _syncPreload();
    _health.reset();
    if (!visible) _interactions.cancel(GestureInterruptReason.pipEntered);
    // 只有真正进后台才暂停：下拉通知栏、来电横幅只是 inactive（短暂），
    // 那会儿暂停会让用户看到"下拉一下视频就停了"而且收回来也不会续播。
    final backgrounded =
        _lifecycleState == AppLifecycleState.paused ||
        _lifecycleState == AppLifecycleState.hidden;
    if (pauseWhenHidden && !visible && _mobile && backgrounded) {
      if (_player.state.playing) {
        _resumeAfterBackground = true;
        _playIntent = false;
        unawaited(_player.pause());
        unawaited(_saveProgress(flush: true));
      }
    } else if (visible &&
        _resumeAfterBackground &&
        _error == null &&
        !_loading) {
      // 回到前台：把被后台打断的播放接着放回去
      _resumeAfterBackground = false;
      _playIntent = true;
      unawaited(_player.play());
    }
    if (visible && _pendingError) {
      _queueRecovery();
    }
  }

  Future<void> _enterPictureInPicture() async {
    if (!_canUsePictureInPicture ||
        _closed ||
        _loading ||
        _error != null ||
        _panelOpen) {
      return;
    }
    _interactions.cancel(GestureInterruptReason.dialogOpened);
    final rawRatio = _aspectRatio.isFinite && _aspectRatio > 0
        ? _aspectRatio
        : 16 / 9;
    final ratio = rawRatio.clamp(1 / 2.39, 2.39).toDouble();
    final width = ratio >= 1 ? (1000 * ratio).round() : 1000;
    final height = ratio >= 1 ? 1000 : (1000 / ratio).round();
    _setPictureInPictureStatus(requested: true);
    await WidgetsBinding.instance.endOfFrame;
    if (!mounted || _closed) return;
    final sourceRect = _pictureInPictureSourceRect();
    final arguments = <String, int>{'width': width, 'height': height};
    if (sourceRect != null) arguments.addAll(sourceRect);
    try {
      final status = await AppDevice.channel.invokeMapMethod<String, dynamic>(
        'enterPictureInPicture',
        arguments,
      );
      if (!mounted || _closed) return;
      final supported = status?['supported'] == true;
      final active = status?['active'] == true;
      final requested = status?['requested'] == true;
      _setPictureInPictureStatus(
        supported: supported,
        active: active,
        requested: requested && !active,
      );
      if (!supported || (!active && !requested)) {
        _notice('当前设备不支持画中画');
      } else if (requested && !active) {
        _pictureInPictureExitTimer?.cancel();
        _pictureInPictureExitTimer = Timer(const Duration(seconds: 2), () {
          if (!_closed &&
              _pictureInPictureRequested &&
              !_pictureInPictureActive) {
            _setPictureInPictureStatus(requested: false);
          }
        });
      }
    } on PlatformException {
      _setPictureInPictureStatus(requested: false);
      _notice('无法进入画中画，请检查系统权限');
    } on MissingPluginException {
      _setPictureInPictureStatus(supported: false, requested: false);
      _notice('当前平台不支持画中画');
    }
  }

  Map<String, int>? _pictureInPictureSourceRect() {
    final paneContext = _videoPaneKey.currentContext;
    final renderObject = paneContext?.findRenderObject();
    if (paneContext == null ||
        renderObject is! RenderBox ||
        !renderObject.hasSize) {
      return null;
    }
    final topLeft = renderObject.localToGlobal(Offset.zero);
    final size = renderObject.size;
    final ratio =
        MediaQuery.maybeOf(paneContext)?.devicePixelRatio ??
        View.of(paneContext).devicePixelRatio;
    final left = (topLeft.dx * ratio).round().clamp(0, 100000);
    final top = (topLeft.dy * ratio).round().clamp(0, 100000);
    final right = ((topLeft.dx + size.width) * ratio).round().clamp(0, 100000);
    final bottom = ((topLeft.dy + size.height) * ratio).round().clamp(
      0,
      100000,
    );
    if (right <= left || bottom <= top) return null;
    return {'left': left, 'top': top, 'right': right, 'bottom': bottom};
  }

  void _attachLanPlayback() {
    LanController.current?.attachPlayback(
      LanPlaybackHost(
        identity: _lanIdentity,
        title:
            widget.detail.drama.title +
            ' · 第 ' +
            widget.detail.episodes[_index].number.toString() +
            ' 集',
        stop: _stopForLan,
      ),
    );
  }

  void _acknowledgeHandoff() {
    final handoff = widget.handoff;
    if (!_handoffOwned ||
        handoff == null ||
        handoff.cancelled ||
        handoff.started.isCompleted ||
        _closed ||
        _loading ||
        _error != null ||
        _openedIndex != _index ||
        _index != widget.initialIndex ||
        widget.store.profileEpoch != _profileEpoch)
      return;
    final state = _player.state;
    final position = state.position.inMilliseconds / 1000;
    final duration = state.duration.inMilliseconds / 1000;
    if (duration > 0 && handoff.position > duration + 2) {
      handoff.fail('续播位置超过接收端分集时长');
      return;
    }
    if (!state.playing ||
        state.buffering ||
        (state.width ?? 0) <= 0 ||
        position < handoff.position - .5 ||
        position > handoff.position + 20)
      return;
    _lanFirstPosition ??= position;
    if (position >= _lanFirstPosition! + .15) handoff.acknowledge(position);
  }

  Future<void> _stopForLan() async {
    final generation = _generation;
    await _serialize(() async {
      if (_closed ||
          generation != _generation ||
          widget.store.profileEpoch != _profileEpoch)
        return;
      _playIntent = false;
      _interactions.cancel(GestureInterruptReason.playbackPaused);
      _enhancement.suspend();
      _health.reset();
      await _player.pause();
      await _saveProgress(flush: true);
    });
  }

  Future<void> _pushToDevice() async {
    final link = LanController.current;
    if (link == null ||
        _panelOpen ||
        _closed ||
        _loading ||
        _error != null ||
        widget.mediaId != null)
      return;
    final generation = _generation;
    final index = _index;
    bool current() =>
        mounted &&
        !_closed &&
        generation == _generation &&
        index == _index &&
        widget.store.profileEpoch == _profileEpoch;
    _interactions.cancel(GestureInterruptReason.playbackPaused);
    setState(() => _panelOpen = true);
    try {
      await showLanPush(
        context,
        link,
        snapshot: () => LanPlaybackIntent(
          drama: widget.detail.drama,
          episodeID: widget.detail.episodes[index].id,
          episode: widget.detail.episodes[index].number,
          position: _currentPosition,
        ),
        stillCurrent: current,
        onAccepted: () async {
          if (!current()) throw StateError('本机播放内容已变更');
          await _stopForLan();
          if (!current()) throw StateError('本机播放内容已变更');
        },
      );
    } catch (error) {
      if (mounted && !_closed) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text(friendlyError(error))));
      }
    } finally {
      if (mounted && !_closed) setState(() => _panelOpen = false);
    }
  }

  void _syncPreload() {
    if (_closed) return;
    if (!_preloadEnabled ||
        !_foreground ||
        widget.localOnly ||
        _plan?.local == true ||
        _loading ||
        _error != null ||
        _openedIndex != _index ||
        widget.store.profileEpoch != _profileEpoch ||
        widget.store.locked ||
        _index + 1 >= widget.detail.episodes.length) {
      _preloader.clear();
      return;
    }
    final state = _player.state;
    if (!state.playing || state.buffering || !_playIntent) {
      _preloader.pause();
      return;
    }
    final duration = state.duration.inMilliseconds;
    final position = state.position.inMilliseconds;
    // 开播 2 秒、缓冲领先 3 秒就预载下一集：预载只是解析地址+预取首段，
    // 不必等本集播过半。短剧一集一两分钟，等播过半常等于没预载。
    if (duration <= 0 ||
        position < 2000 ||
        state.buffer.inMilliseconds - position < 3000) {
      return;
    }
    // 片尾窗口门控（见 PlaybackPreloader.shouldPrepare）：首次准备照旧
    // 早触发；凭证过期后的重签只放行到片尾窗口，长视频不再整集反复
    // 解析+预取，片尾备好即切，手动切集秒开不受影响。
    if (!_preloader.shouldPrepare(
      durationMs: duration,
      positionMs: position,
    )) {
      return;
    }
    _preloader.prepare(
      widget.detail.drama,
      widget.detail.episodes[_index + 1],
      quality: _requestedQuality,
    );
  }

  /// 一集播完自动接下一集：等待秒数为 0 时立即连播（无提示 UI），
  /// 正数时倒计时等待，点提示或任何操作都能取消。
  void _startAdvanceCountdown() {
    _advanceTimer?.cancel();
    if (!mounted || _closed) return;
    if (advanceCountdownSeconds <= 0) {
      unawaited(_play(_index + 1, showControlsOnReady: false, haptic: false));
      return;
    }
    setState(() => _advanceSeconds = advanceCountdownSeconds);
    _advanceTimer = Timer.periodic(const Duration(seconds: 1), (timer) {
      if (_closed || !mounted) {
        timer.cancel();
        return;
      }
      if (_advanceSeconds <= 1) {
        timer.cancel();
        _advanceTimer = null;
        setState(() => _advanceSeconds = 0);
        unawaited(_play(_index + 1, showControlsOnReady: false, haptic: false));
      } else {
        setState(() => _advanceSeconds -= 1);
      }
    });
  }

  void _cancelAdvanceCountdown() {
    if (_advanceTimer == null && _advanceSeconds == 0) return;
    _advanceTimer?.cancel();
    _advanceTimer = null;
    if (mounted && !_closed) setState(() => _advanceSeconds = 0);
  }

  /// 手势变化：滑动调完亮度/音量后落盘记忆（遮罩亮度/HUD 的刷新由
  /// build 里的 ListenableBuilder 局部监听承担，不再整屏 setState——
  /// 手势拖动时这个回调每帧触发，整屏重建是播放页最大的卡顿源）
  void _onInteractionChanged() {
    final brightness = _interactions.brightness;
    final volume = _interactions.volume;
    if (_savedBrightness == brightness && _savedVolume == volume) return;
    _savedBrightness = brightness;
    _savedVolume = volume;
    _mediaMemoryTimer?.cancel();
    _mediaMemoryTimer = Timer(const Duration(milliseconds: 600), () {
      if (_closed) return;
      unawaited(_persistMediaMemory());
    });
  }

  /// 把亮度/音量写入播放偏好（照抄 _setPreferences 的用户切换校验）
  Future<void> _persistMediaMemory() async {
    if (_closed || widget.store.profileEpoch != _profileEpoch) return;
    try {
      await widget.store.setPlaybackPreferences(
        PlaybackPreferences(
          speed: _speed,
          quality: _requestedQuality,
          autoAdvance: _autoAdvance,
          danmaku: _danmakuEnabled,
          danmakuSpeed: _danmakuSpeed,
          preload: _preloadEnabled,
          // 亮度/音量落盘时整份偏好重建，漏掉 decode 会把用户选的
          // 硬解/软解悄悄改回 auto，这里一并带上当前实际取值。
          decode: _decodeMode,
          brightness: _savedBrightness,
          volume: _savedVolume,
          enhancement: _enhancement.preferences,
        ),
      );
    } catch (_) {
      // 记忆失败不影响播放，下一次手势变化会再试
    }
  }

  void _syncDanmaku({bool discontinuity = false}) {
    if (_closed) return;
    final state = _player.state;
    _danmaku.update(
      position: state.position,
      duration: state.duration,
      speed: state.rate,
      playing: state.playing && _playIntent && !state.completed,
      buffering: state.buffering,
      foreground: _foreground,
      available:
          !_loading &&
          _error == null &&
          _openedIndex == _index &&
          widget.store.profileEpoch == _profileEpoch &&
          !widget.store.locked &&
          widget.store.allowsSource('hongguo'),
      discontinuity: discontinuity,
    );
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final television = AppLayout.isTelevision(context);
    if (_television != television) {
      _fullscreen = false;
      _automaticFullscreenSuppressed = false;
      _interactions.cancel(GestureInterruptReason.focusLost);
    }
    _television = television;
    _orientationController = AppOrientationScope.maybeOf(context);
    // 短剧：进入即竖屏全屏直接播（手机端），锁竖屏。
    // 播放方式为「内嵌经典播放页」时跳过（全局默认或按分类覆盖均可锁死）。
    if (_portraitDrama &&
        !_portraitFullscreenApplied &&
        !_fullscreen &&
        _personalization.playModeFor(
              SourceSite.classKeyOfId(widget.detail.drama.source),
            ) !=
            playModeClassic) {
      _portraitFullscreenApplied = true;
      _fullscreen = true;
      unawaited(_syncPlaybackOrientation(fullscreen: true));
    }
    final orientation = MediaQuery.orientationOf(context);
    if (_lastOrientation != null && _lastOrientation != orientation) {
      _automaticFullscreenSuppressed = false;
      _interactions.cancel(GestureInterruptReason.focusLost);
    }
    _lastOrientation = orientation;
    _scheduleSystemUi();
  }

  void _scheduleSystemUi() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _closed || (!_mobile && !_television)) return;
      final fullscreen = _showFullscreen;
      if (_systemFullscreen == fullscreen) return;
      _systemFullscreen = fullscreen;
      unawaited(
        SystemChrome.setEnabledSystemUIMode(
          fullscreen ? SystemUiMode.immersiveSticky : SystemUiMode.edgeToEdge,
        ),
      );
    });
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    _lifecycleState = state;
    _applyLifecycleVisibility();
    // 系统会冻结后台定时器，回前台补读一次电量（否则状态区电量停在旧值）。
    if (state == AppLifecycleState.resumed) _battery.resumed();
  }

  void _queueRecovery() {
    if (_closed || !_acceptErrors || _error != null) {
      return;
    }
    _pendingError = true;
    if (!_foreground || (_errorTimer?.isActive ?? false)) {
      return;
    }
    final ticket = _generation;
    final position = _player.state.position;
    _errorTimer = Timer(const Duration(milliseconds: 900), () {
      if (_closed || ticket != _generation || !_foreground || !_acceptErrors) {
        return;
      }
      _pendingError = false;
      final state = _player.state;
      if (state.playing &&
          !state.buffering &&
          (state.width ?? 0) > 0 &&
          state.position > position + const Duration(milliseconds: 300)) {
        return;
      }
      unawaited(_recover());
    });
  }

  Future<void> _recover() async {
    final current = _plan;
    if (_closed ||
        !_acceptErrors ||
        !_foreground ||
        current == null ||
        _error != null) {
      return;
    }
    _acceptErrors = false;
    _danmaku.setPlan(null);
    _errorTimer?.cancel();
    _pendingError = false;
    final position = _currentPosition;
    final action = current.local
        ? PlaybackRecoveryAction.stop
        : _recovery.next(current);
    if (action == PlaybackRecoveryAction.reuse) {
      await _reusePlayback(position);
      return;
    }
    if (action == PlaybackRecoveryAction.stop) {
      _resumePosition = position;
      final ticket = _generation;
      try {
        await _serialize(() async {
          if (_closed || ticket != _generation) {
            return;
          }
          try {
            await _saveProgress();
            _openedIndex = -1;
            await _player.stop();
          } finally {
            // 会话已释放，_plan 必须同步清空：残留的引用会让重试/退出
            // 路径再次 release 同一会话，native 侧按引用计数就有风险。
            if (identical(_plan, current)) _plan = null;
            await widget.repository.release(current.session);
          }
        });
      } catch (_) {}
      if (mounted && !_closed && ticket == _generation) {
        setState(() {
          _loading = false;
          _swapping = false;
          _localFailure = current.local;
          _error = current.local
              ? widget.allowOnlineFallback
                    ? '本地视频读取失败，请重试或重新下载；也可以手动改为在线播放。'
                    : '本地成品读取失败，请重试或重新生成。'
              : '自动恢复未成功，请检查网络后重试，也可换一集或选择其他清晰度。';
        });
      }
      return;
    }
    await _play(_index, position: position, recoveryAction: action);
  }

  /// 原地重开：沿用同一播放地址与流会话，只把播放器重新打开。
  ///
  /// 源站首字节抖动（红果实测 0.3~16 秒）造成的卡顿，重开后多半自愈；
  /// 这一步零网络、零解析开销，比「换线路 / 重新解析」快一个数量级。
  /// 重开失败时回到常规恢复链继续兜底。
  Future<void> _reusePlayback(double position) async {
    final plan = _plan;
    if (_closed || plan == null || plan.url.isEmpty) {
      return;
    }
    final ticket = _generation;
    _acceptErrors = false;
    // 原地重开沿用同一地址与停留位置：首个位置事件只做节流基线，
    // 避免重开的初始位置被误当成播放推进、立刻触发片尾连跳。
    // 跳片额度保持原状（同一次播放每段只生效一次的语义不变）。
    _positionPrimed = false;
    _danmaku.setPlan(null);
    await _serialize(() async {
      if (_closed || ticket != _generation) {
        return;
      }
      try {
        await _player.stop();
        await _player.open(
          Media(
            plan.url,
            httpHeaders: plan.headers,
            start: position > 0
                ? Duration(milliseconds: (position * 1000).round())
                : null,
          ),
          play: _foreground && _playIntent,
        );
      } catch (_) {
        if (!_closed && mounted && ticket == _generation) {
          _acceptErrors = true;
          _queueRecovery();
        }
        return;
      }
      if (_closed || ticket != _generation) {
        return;
      }
      _health.reset();
      if (mounted && !_closed && ticket == _generation) {
        setState(() {
          _loading = false;
          _swapping = false;
        });
        _acceptErrors = true;
        _danmaku.setPlan(plan);
        _syncDanmaku();
      }
    });
  }

  void _togglePlayback() {
    if (_closed || _loading || _error != null) return;
    _handoffOwned = false;
    widget.handoff?.fail('接收端已操作播放');
    _interactions.cancel(GestureInterruptReason.playbackPaused);
    _playIntent = !_player.state.playing;
    if (_playIntent) _enhancement.mediaReady();
    _health.reset();
    if (_playIntent && _player.state.completed) {
      unawaited(_play(_index));
      return;
    }
    unawaited(_player.playOrPause());
    if (!_playIntent) unawaited(_saveProgress(flush: true));
    _syncDanmaku();
  }

  Future<void> _saveProgress({bool flush = false}) async {
    if (_openedIndex < 0 || widget.store.profileEpoch != _profileEpoch) {
      return;
    }
    final position = _player.state.position.inMilliseconds / 1000;
    final duration = _player.state.duration.inMilliseconds / 1000;
    if (position < .1) {
      return;
    }
    // seek 后 1s 内不写周期进度：HLS 去广告改写/片长漂移期间的位置
    // 会被误判成 finished，下次进入直接从头播。切集/退出的 flush
    // 不受限，保证进度不丢。
    if (!flush &&
        _lastSeekAt != null &&
        DateTime.now().difference(_lastSeekAt!) < const Duration(seconds: 1)) {
      return;
    }
    // 片长已上报但位置明显越界（中间态），同样不落盘。
    if (duration > 0 && position > duration + 1) {
      return;
    }
    final store = widget.store;
    final progressKey =
        '${widget.mediaId ?? widget.detail.drama.id}:$_openedIndex:$position:$duration';
    // flush 时必须至少通知一次（周期保存是静默的），哪怕进度键没变。
    final needsNotify = flush && !_watchNotified && widget.mediaId == null;
    if (_savedProgressKey == progressKey &&
        _saveWarning == null &&
        !needsNotify) {
      if (flush && widget.mediaId == null) LanController.current?.flush();
      return;
    }
    final entry = WatchEntry(
      drama: widget.repository.catalogUpdates.current(widget.detail.drama),
      episode: widget.detail.episodes[_openedIndex].number,
      position: position,
      duration: duration,
      updatedAt: DateTime.now(),
    );
    try {
      await Future<void>.value();
      if (store.profileEpoch != _profileEpoch) return;
      if (widget.mediaId == null) {
        await store.saveWatch(entry, notify: needsNotify);
        if (needsNotify) _watchNotified = true;
        if (flush) LanController.current?.flush();
      } else {
        await store.saveMediaWatch(widget.mediaId!, entry);
      }
      _savedProgressKey = progressKey;
      if (mounted && !_closed && _saveWarning != null) {
        setState(() => _saveWarning = null);
      }
    } catch (_) {
      if (mounted && !_closed && _saveWarning == null) {
        setState(() => _saveWarning = '观看进度尚未保存，请检查存储空间后重试。');
      }
    }
  }

  Future<void> _serialize(Future<void> Function() operation) {
    final next = _operations.catchError((Object _) {}).then((_) => operation());
    _operations = next;
    return next;
  }

  /// 接手启动薄壳的并行解析：结果已就绪直接用（零额外等待），失败或
  /// 空结果退回完整解析，正确性与旧路径一致。等待期间退出时释放会话。
  Future<PlaybackPlan?> _useWarmup(Future<PlaybackPlan?> future) async {
    try {
      final plan = await future;
      if (_closed) {
        if (plan != null) await widget.repository.release(plan.session);
        return null;
      }
      if (plan == null || plan.url.isEmpty) return null;
      return await _loader.use(plan);
    } catch (_) {
      if (_closed) return null;
      return _loader.load(
        widget.detail.drama,
        widget.detail.episodes[_index],
        quality: _requestedQuality,
        localOnly: widget.localOnly,
        online: _forceOnline,
      );
    }
  }

  Future<void> _play(
    int index, {
    double position = 0,
    PlaybackRecoveryAction? recoveryAction,
    bool playWhenReady = true,
    PlaybackPlan? handoffPlan,
    bool showControlsOnReady = true,
    int? route,
    bool haptic = true,
  }) async {
    if (_closed ||
        widget.store.profileEpoch != _profileEpoch ||
        index < 0 ||
        index >= widget.detail.episodes.length) {
      return;
    }
    // 只有真正换集才震：初始装载、恢复、换清晰度/线路同样走 _play 但
    // index 不变。竖滑、选集面板、上下集按钮与键盘媒体键走这里统一反馈，
    // 边界提示另在 onEpisode 给轻震；自动连播、自动跳片尾传 haptic:false。
    if (haptic && index != _index) {
      AppHaptics.medium();
    }
    _interactions.cancel(GestureInterruptReason.episodeSwitch);
    if (widget.handoff != null &&
        handoffPlan == null &&
        recoveryAction == null) {
      _handoffOwned = false;
      widget.handoff?.fail('接收端已更换播放内容');
    }
    if (index != _index) _forceOnline = false;
    final warmed =
        handoffPlan ??
        (recoveryAction == null && _preloadEnabled && !widget.localOnly
            ? _preloader.take(
                widget.detail.drama,
                widget.detail.episodes[index],
                quality: _requestedQuality,
                online: _forceOnline,
              )
            : null);
    // 启动薄壳的并行解析只消费一次：无论本次 _play 走到哪条分支，
    // 后续调用都不能再拿到它（没用上由 dispose 兜底释放会话）。
    final warmupFuture = _warmupFuture;
    _warmupFuture = null;
    _preloader.clear();
    final ticket = ++_generation;
    _seekSequence++;
    _danmaku.setPlan(null);
    _acceptErrors = false;
    _pendingError = false;
    _errorTimer?.cancel();
    _health.reset();
    if (recoveryAction == null) {
      _recovery.reset();
      _playIntent = playWhenReady;
    }
    _resumePosition = position;
    // 换一集重来：片头/片尾各允许生效一次。续播（带非零起点进来的，
    // 包括进度恢复与换清晰度/线路的途中恢复）不自动跳片头——用户上次
    // 看到哪就从哪看，起播即拽会让人莫名其妙；换集从 0 起播才跳。
    _cancelSkipCountdown(consume: false);
    _introSkipped = position > 0;
    _outroSkipped = false;
    // 重开后首个位置事件（open 的 resume 初始位置）只做节流基线：
    // 上次停留处落在片头/片尾区间内不应被自动拽走，跳片只对后续
    // 播放推进生效。重置必须发生在 open 之前——media.start 事件在
    // open 内同步入队，早于 open 返回后的任何代码。
    _positionPrimed = false;
    // 竖屏沉浸靠上下滑切集：切完一集再把控制栏点亮 2.5s，会让用户
    // 每切一集都重新等一轮。手动换集不再复活 HUD，单击仍可随时唤出。
    final switching = index != _index;
    _showControlsOnPlaybackReady =
        showControlsOnReady &&
        !(switching && _viewMode == PlaybackViewMode.portraitFullscreen);
    setState(() {
      _index = index;
      _finishedAll = false;
      _loading = true;
      _swapping = false;
      _error = null;
      _localFailure = false;
      _loadingMessage = switch (recoveryAction) {
        PlaybackRecoveryAction.reuse => '正在重新连接播放',
        PlaybackRecoveryAction.alternative => '正在切换备用线路',
        PlaybackRecoveryAction.refresh => '正在重新获取播放地址',
        PlaybackRecoveryAction.route => '正在切换播放线路',
        _ => '正在准备第 ${widget.detail.episodes[index].number} 集',
      };
    });
    LanController.current?.detachPlayback(_lanIdentity);
    _lanIdentity = Object();
    _attachLanPlayback();
    PlaybackPlan? prepared;
    PlaybackPlan? retained;
    bool installed = false;
    try {
      // 阶段一：只定格不停播。暂停让旧集画面停在最后一帧，
      // 趁画面还在时先存进度，然后才去解析新集地址——
      // 解析（网络）期间屏幕有内容，不再整段黑屏干等。
      await _serialize(() async {
        if (_closed || ticket != _generation) {
          return;
        }
        await _saveProgress(flush: true);
        if (_closed || ticket != _generation) return;
        try {
          await _player.pause();
        } catch (_) {}
      });
      if (_closed || ticket != _generation) {
        return;
      }
      // 选线：保留当前播放会话，按索引切到指定线路（真果·鉴多线路表）。
      final active = _plan;
      if (route != null && active != null) {
        prepared = await _loader.selectRoute(active, route);
      } else if (recoveryAction == PlaybackRecoveryAction.alternative &&
          active != null) {
        // 换备用线路走会话内切换（Go nativeNextPlayback）：零网络、零解析，
        // 还能保住原线路表与已选画质档。会话已失效（如长时间挂后台被回收）
        // 才退回完整重解析，等价旧行为。
        try {
          prepared = await _loader.fallback(active);
        } catch (_) {
          prepared = null;
        }
        if (prepared == null && !_closed && ticket == _generation) {
          prepared = await _loader.load(
            widget.detail.drama,
            widget.detail.episodes[index],
            quality: _requestedQuality,
            localOnly: widget.localOnly,
            online: _forceOnline,
          );
        }
      } else if (warmed != null) {
        prepared = await _loader.use(warmed);
      } else if (warmupFuture != null &&
          recoveryAction == null &&
          route == null &&
          !widget.localOnly) {
        prepared = await _useWarmup(warmupFuture);
      } else {
        prepared = await _loader.load(
          widget.detail.drama,
          widget.detail.episodes[index],
          quality: _requestedQuality,
          localOnly: widget.localOnly,
          online: _forceOnline,
        );
      }
      if (prepared == null) {
        return;
      }
      // 记忆线命中时替换为切换后的计划；var 承接会话内切换结果。
      var plan = prepared;
      // 线路记忆：非手动切线/失败恢复的普通换集，按剧记住的线路名对齐
      // 会话内线路表（零网络、会话已建立），只 open 一次不闪二次缓冲。
      // 手动选线（route != null）与恢复路径尊重调用方语义，不在此改写。
      if (route == null &&
          recoveryAction == null &&
          !plan.local &&
          plan.routeIndex == 0 &&
          plan.routeCount > 1) {
        final remembered = widget.store.routeMemoryLabel(routeMemoryKey);
        if (remembered.isNotEmpty) {
          final rememberedIndex = plan.routeLabels.indexOf(remembered);
          if (rememberedIndex > 0) {
            try {
              // 会话内切换（零网络）失败则退回默认线起播，不让记忆阻塞换集。
              final switched = await _loader.selectRoute(plan, rememberedIndex);
              if (switched != null) plan = switched;
            } catch (_) {}
          }
        }
      }
      await _serialize(() async {
        if (_closed || ticket != _generation) {
          await widget.repository.release(plan.session);
          return;
        }
        if (plan.url.isEmpty) {
          throw AppFailure('站源未返回播放地址，请重试');
        }
        // 阶段二：新地址已到手才真正动播放器。挂起画质增强要先于
        // stop——此刻画面即将被替换，不再需要维持旧帧的滤镜。
        _enhancement.suspend();
        await _enhancement.beforeMedia();
        if (mounted && !_closed && ticket == _generation) {
          setState(() => _swapping = true);
        }
        _openedIndex = -1;
        await _player.stop();
        final previous = _plan;
        _plan = null;
        if (recoveryAction == PlaybackRecoveryAction.alternative &&
            route == null) {
          retained = previous;
        } else if (previous != null) {
          // 选线/普通重解析：新会话已接管，旧会话立即释放，避免 8 槽泄漏。
          await widget.repository.release(previous.session);
        }
        final platform = _player.platform;
        if (platform is NativePlayer) {
          await platform.setProperty(
            'demuxer-lavf-o',
            [
              // 分片失败多给两次重试：红果网页直链会随机 404/502，
              // 少一次重试就可能把一次抖动放大成一次播放失败。
              'seg_max_retry=5',
              'strict=experimental',
              'allowed_extensions=ALL',
              plan.local
                  ? 'protocol_whitelist=[file,crypto,data]'
                  : 'protocol_whitelist=[http,https,tcp,tls,crypto,data,file]',
              if (plan.decryptionKey.isNotEmpty)
                'decryption_key=${plan.decryptionKey}',
            ].join(','),
          );
          // 网络超时放宽到 30 秒：源站首字节实测可等 16 秒，
          // 20 秒会在正常慢响应上被误判为失败。
          await platform.setProperty('network-timeout', '30');
        }
        _plan = plan;
        _skipIntroSeconds = plan.skipIntroSeconds > 0
            ? plan.skipIntroSeconds
            : 0;
        _skipOutroFromEnd = plan.skipOutroFromEndSeconds > 0
            ? plan.skipOutroFromEndSeconds
            : 0;
        installed = true;
        _acceptErrors = true;
        await _player.open(
          Media(
            plan.url,
            httpHeaders: plan.headers,
            start: position > 0
                ? Duration(milliseconds: (position * 1000).round())
                : null,
          ),
          play: _foreground && _playIntent,
        );
        if (_closed || ticket != _generation) {
          return;
        }
        _openedIndex = index;
        _watchNotified = false;
        _lastAppliedPositionMs = -1;
        _enhancement.mediaReady();
        _attachLanPlayback();
        _health.reset();
        await _interactions.applySpeed();
        // 换源后播放器音量会回到默认值，按记忆恢复用户手感
        unawaited(_player.setVolume(_interactions.volume));
        if (mounted && !_closed && ticket == _generation) {
          setState(() {
            _loading = false;
            _swapping = false;
          });
          _danmaku.setPlan(plan);
          _syncDanmaku();
          _acknowledgeHandoff();
          _menuRevision.value++;
          // 起播完成即后台补兑官方线：三方线已先开播，兑上后热切换，
          // 用户无感。手动选线过的剧不触发（记忆接管）。
          if (plan != null) unawaited(_autoOfficialRoute(plan));
        }
      });
    } catch (error) {
      if (!_closed && mounted && ticket == _generation) {
        if (prepared != null && identical(_plan, prepared)) {
          _acceptErrors = true;
          _queueRecovery();
        } else {
          if (prepared != null) {
            await widget.repository.release(prepared.session);
          }
          if (mounted && !_closed && ticket == _generation) {
            setState(() {
              _loading = false;
              _swapping = false;
              _localFailure =
                  (error is AppFailure && error.code == 'local_media') ||
                  (widget.localOnly && !_forceOnline);
              _error = error is AppFailure ? error.message : '无法播放这一集，请重试或换一集。';
              widget.handoff?.fail(_error!);
            });
          }
        }
      } else if (prepared != null && !installed) {
        await widget.repository.release(prepared.session);
      }
    } finally {
      if (warmed != null && !installed) {
        await widget.repository.release(warmed.session);
      }
      if (retained != null) {
        await widget.repository.release(retained!.session);
      }
    }
  }

  Future<void> _switchOnline() async {
    _forceOnline = true;
    await _retry();
  }

  Future<void> _retry({int? quality}) async {
    final position = _currentPosition;
    if (quality != null) {
      _requestedQuality = quality;
    }
    await _play(
      _index,
      position: position,
      playWhenReady: quality == null || _error != null || _player.state.playing,
    );
  }

  /// 起播零等待后首帧可能只有 1 条线路；打开/切换线路时按需向核心拉
  /// 全表（官方线补兑也在这里发生）。
  /// force=true（线路面板打开）：跳过「线路≥2 且已有官方线」的早退，
  /// 每次打开面板都向模块要一次全表——官方票据有时效，过期后要靠这一
  /// 下换新；模块内部 20 分钟缓存兜住频率，缓存命中时零网络。
  Future<PlaybackPlan> _refreshRoutes(
    PlaybackPlan plan, {
    bool force = false,
  }) async {
    if (widget.detail.drama.source != 'dongpiandi') {
      return plan;
    }
    if (!force &&
        plan.routeCount >= 2 &&
        plan.routeOfficial.any((flag) => flag)) {
      return plan;
    }
    try {
      final refreshed = await widget.repository.playbackRoutes(
        plan,
        force: force,
      );
      // 等待期间用户可能已选线/换集，_plan 已指向别的会话；迟到的补兑
      // 结果只属于旧会话，回写会把界面与后续切线操作拽回已释放的会话。
      if (mounted && identical(_plan, plan)) setState(() => _plan = refreshed);
      return refreshed;
    } catch (_) {
      return plan;
    }
  }

  /// 真果·鉴即使首帧只有 1 条线路也要给入口，否则用户永远打不开
  /// 面板去触发按需补线（官方源入口会整个消失）。
  bool get _routesAvailable =>
      (_plan?.routeCount ?? 0) >= 2 ||
      (widget.detail.drama.source == 'dongpiandi' &&
          (_plan?.session.isNotEmpty ?? false));

  Future<void> _switchRoute() async {
    final current = _plan;
    if (current == null) return;
    final plan = await _refreshRoutes(current);
    if (!mounted || plan.routeCount < 2) return;
    // 循环切到下一条：原先用 hasAlternative 早退（它的语义是「当前不是最后
    // 一条」），切到最后一条后电视端就再也换不了线；且传的是
    // alternative（失败恢复语义）而非用户主动切线，改走 _selectRoute 的
    // route 语义（按索引切，两阶段定格不断画面）。
    final next = (plan.routeIndex + 1) % plan.routeCount;
    await _selectRoute(next);
  }

  /// 按索引切换到指定线路（保留当前会话与进度，两阶段定格不断画面）。
  /// [remember]：是否写入线路记忆。手动选线（面板点选、循环切线）为 true；
  /// 程序自动切换（官方热切换、记忆线对齐）必须传 false——自动切换不代表
  /// 用户偏好，写进去会把「用户没选过的线」固化成记忆，反而劫持后续换集。
  Future<void> _selectRoute(int index, {bool remember = true}) async {
    final plan = _plan;
    if (plan == null || index < 0 || index >= plan.routeCount) return;
    if (index == plan.routeIndex) return;
    // 手动选线即接管：按剧记住所选线路名，后续切集沿用该选择。
    if (remember && index < plan.routeLabels.length) {
      unawaited(
        widget.store.setRouteMemoryLabel(
          routeMemoryKey,
          plan.routeLabels[index],
        ),
      );
    }
    final position = _currentPosition;
    await _play(
      _index,
      position: position,
      recoveryAction: PlaybackRecoveryAction.route,
      playWhenReady: true,
      route: index,
    );
  }

  /// 线路记忆键：源 + 剧 id。同一部剧跨集共用一份线路选择。
  String get routeMemoryKey =>
      '${widget.detail.drama.source}|${widget.detail.drama.id}';

  /// 起播后台补兑官方线并热切换：只对用户没手动选过线的剧生效。
  /// 起播先用三方线秒开，官方票在后台兑（模块 1 分钟节流缓存兜底，
  /// 命中零网络）；兑上后按索引两阶段切过去，进度不丢、画面不断。
  /// 用户中途手动选线（写入线路记忆）或已换集时安静退出。
  ///
  /// 有线路记忆的剧走另一条路：换集对齐只在记忆线就在起播表里时生效
  /// （见 _play），记忆线缺席（官方票刚过期、起播表只剩三方线）时对齐
  /// 落空，而旧逻辑见记忆非空直接 return——剧从此卡在三方线上，官方线
  /// 再也不回来（用户反馈「前面几集官方、后面一直三方」）。这里补一次
  /// 全表兑票后对齐回记忆线；对齐与热切换都不写记忆（remember: false），
  /// 记忆里只留用户亲手选过的线。
  Future<void> _autoOfficialRoute(PlaybackPlan plan) async {
    if (widget.detail.drama.source != 'dongpiandi') return;
    if (_panelOpen || _closed) return;
    final remembered = widget.store.routeMemoryLabel(routeMemoryKey);
    if (remembered.isNotEmpty) {
      // 记忆线就在当前表里：换集对齐已处理（或当前就在该线上），无需补兑。
      // 已在官方线上也早退：面板打开时本就会强制补兑，不必每集都打一次。
      if (plan.routeLabels.contains(remembered) ||
          (plan.routeIndex < plan.routeOfficial.length &&
              plan.routeOfficial[plan.routeIndex])) {
        return;
      }
      final refreshed = await _refreshRoutes(plan, force: true);
      if (!mounted || _closed || _panelOpen) return;
      if (!identical(_plan, refreshed)) return; // 等待期间已换集/换线。
      final idx = refreshed.routeLabels.indexOf(remembered);
      if (idx >= 0 && idx != refreshed.routeIndex) {
        await _selectRoute(idx, remember: false);
      }
      return;
    }
    if (plan.routeIndex < plan.routeOfficial.length &&
        plan.routeOfficial[plan.routeIndex]) {
      return; // 已在官方线（详情首集默认落官方线），无需补兑。
    }
    final refreshed = await _refreshRoutes(plan, force: true);
    if (!mounted || _closed || _panelOpen) return;
    if (!identical(_plan, refreshed)) return; // 等待期间已换集/换线。
    final official = refreshed.routeOfficial.indexOf(true);
    if (official < 0 || official == refreshed.routeIndex) return;
    await _selectRoute(official, remember: false);
  }

  /// 线路面板：官方源平铺 + 第三方源折叠成一条入口，点选即切。
  /// 真果·鉴一集常带 20~30 条三方线，全平铺会把 1~5 条官方线淹没在长列表里。
  Future<void> _showRouteMenu() async {
    // 拉全表可能走网络（缓存未命中时一次往返）：先占住面板位再刷新，
    // 否则刷新期间的连点会排队多个 showGeneralDialog，收口后一层面板
    // 叠一层面板地弹出来（用户反馈「点线路有延迟，然后出来一堆页面」）。
    if (_panelOpen || _closed) return;
    final current = _plan;
    if (current == null || !mounted) return;
    _cancelAdvanceCountdown();
    _interactions.cancel(GestureInterruptReason.dialogOpened);
    setState(() => _panelOpen = true);
    try {
      await _showRouteMenuInner(current);
    } finally {
      if (mounted && !_closed) {
        setState(() => _panelOpen = false);
        _playerFocus.requestFocus();
      }
    }
  }

  Future<void> _showRouteMenuInner(PlaybackPlan current) async {
    // 面板先弹（用当前已有线路），强制补兑官方线放后台跑：票据过期时
    // 模块要走一次网络往返，等它完成才弹面板就是「点线路等半天」。
    // 补兑完成后面板内列表原地刷新；20 分钟限频由模块内部缓存兜住，
    // 缓存命中时零网络。补兑落地时列表跟着重建，用户点选的序号与
    // 当前 _plan 一致；补兑前点选的窗口极短，序号偏移可忽略。
    final routes = ValueNotifier<PlaybackPlan>(current);
    // 面板提前关闭时通知器随即销毁，但补兑的回调还挂着——迟到的结果
    // 再赋值就是 use after dispose。置位标志让回调安静退出。
    var routesClosed = false;
    unawaited(
      _refreshRoutes(current, force: true).then((refreshed) {
        if (mounted && !routesClosed) routes.value = refreshed;
      }),
    );
    final picked = await showPlayerSidePanel<int>(
      context: context,
      title: '播放源',
      builder: (panelContext) => ValueListenableBuilder<PlaybackPlan>(
        valueListenable: routes,
        builder: (panelContext, plan, _) {
          final labels = plan.routeLabels;
          String labelOf(int index) {
            final label = (index >= 0 && index < labels.length)
                ? labels[index].trim()
                : '';
            return label.isNotEmpty ? label : '线路 ${index + 1}';
          }

          return SideRouteList(
            labels: [
              for (var index = 0; index < plan.routeCount; index++)
                labelOf(index),
            ],
            current: plan.routeIndex,
            official: plan.officialRoutes,
            thirdParty: plan.thirdPartyRoutes,
            onSelected: (index) => Navigator.pop(panelContext, index),
          );
        },
      ),
    );
    routesClosed = true;
    routes.dispose();
    if (picked == null || !mounted) return;
    // 关面板动画约 180ms：等它收干净再切线，否则面板还压在新一帧上。
    await Future<void>.delayed(const Duration(milliseconds: 200));
    if (!mounted) return;
    await _selectRoute(picked);
  }

  String? get _routeLabel {
    final plan = _plan;
    if (plan == null) return null;
    if (plan.routeCount < 2) {
      return widget.detail.drama.source == 'dongpiandi' ? '线路' : null;
    }
    final index = plan.routeIndex;
    final label = (index >= 0 && index < plan.routeLabels.length)
        ? plan.routeLabels[index].trim()
        : '';
    // 有真名显示真名（如「无水印资源」），否则回退计数。
    return label.isNotEmpty ? label : '线路 ${index + 1}/${plan.routeCount}';
  }

  /// 全屏/旋转能力：电视端、手机（全部站源）与桌面端都支持；
  /// 手机旋转自动全屏、桌面端走 windowManager.setFullScreen。
  bool get _fullscreenSupported => _television || _mobile || Platform.isWindows;

  bool get _showFullscreen =>
      _fullscreenSupported &&
      (_television ||
          _fullscreen ||
          (_mobile &&
              !_automaticFullscreenSuppressed &&
              _aspectRatio >= 1 &&
              MediaQuery.orientationOf(context) == Orientation.landscape));

  /// 当前视图状态：全屏时再按实际朝向分竖屏/横屏两种版式。
  PlaybackViewMode get _viewMode {
    if (!_showFullscreen) return PlaybackViewMode.inline;
    final landscape =
        _forceLandscape ||
        (!_forcePortrait &&
            MediaQuery.orientationOf(context) == Orientation.landscape);
    return landscape
        ? PlaybackViewMode.landscapeFullscreen
        : PlaybackViewMode.portraitFullscreen;
  }

  bool get _landscapeChrome =>
      _viewMode == PlaybackViewMode.landscapeFullscreen;

  /// 按当前全屏态与旋转态同步锁向（Windows 全屏窗口 / 手机锁竖横屏）。
  /// Windows 分支排除 _mobile：测试宿主可能 override android，
  /// 此时走 SystemChrome 路径而不是 windowManager 插件。
  Future<void> _syncPlaybackOrientation({required bool fullscreen}) async {
    if (Platform.isWindows && !_mobile) {
      await windowManager.setFullScreen(fullscreen);
    } else if (_mobile) {
      await (_orientationController?.setPlayback(
            this,
            fullscreen: fullscreen,
            aspectRatio: _aspectRatio,
            forceLandscape: _forceLandscape,
            forcePortrait: _forcePortrait,
          ) ??
          SystemChrome.setPreferredOrientations(
            AppOrientationController.orientations(
              television: _television,
              fullscreen: fullscreen,
              aspectRatio: _aspectRatio,
              forceLandscape: _forceLandscape,
              forcePortrait: _forcePortrait,
            ),
          ));
    }
  }

  /// 统一切换视图状态：竖屏全屏 / 横屏全屏 / 退回内嵌。
  /// 失败时整体回滚，避免「方向没切过去但 UI 已经当全屏了」。
  Future<void> _setViewMode(PlaybackViewMode mode) async {
    if (_rotating || !_fullscreenSupported) return;
    if (mode == _viewMode) return;
    _interactions.cancel(GestureInterruptReason.focusLost);
    _rotating = true;
    final prevFullscreen = _fullscreen;
    final prevLandscape = _forceLandscape;
    final prevPortrait = _forcePortrait;
    final prevSuppressed = _automaticFullscreenSuppressed;
    final fullscreen = mode != PlaybackViewMode.inline;
    setState(() {
      _fullscreen = fullscreen;
      _forceLandscape = mode == PlaybackViewMode.landscapeFullscreen;
      _forcePortrait = mode == PlaybackViewMode.portraitFullscreen;
      _automaticFullscreenSuppressed = !fullscreen;
      // 换形态时收起底部选集面板（面板属于竖屏沉浸态）。
      _episodeSheetOpen = false;
    });
    try {
      await _syncPlaybackOrientation(fullscreen: fullscreen);
    } catch (_) {
      if (mounted && !_closed) {
        setState(() {
          _fullscreen = prevFullscreen;
          _forceLandscape = prevLandscape;
          _forcePortrait = prevPortrait;
          _automaticFullscreenSuppressed = prevSuppressed;
        });
        _notice('无法切换全屏，请重试');
      }
    } finally {
      _rotating = false;
      if (mounted && !_closed) _scheduleSystemUi();
    }
  }

  /// 竖屏全屏时选集是否走「底部滑入、推挤视频」：手机竖屏沉浸态才用；
  /// 横屏宽度够，继续用右侧浮层覆盖。
  bool get _episodeSheetEligible =>
      _mobile &&
      !_television &&
      _viewMode == PlaybackViewMode.portraitFullscreen;

  void _openEpisodeSheet() {
    if (_episodeSheetOpen) return;
    setState(() => _episodeSheetOpen = true);
  }

  void _closeEpisodeSheet() {
    if (!_episodeSheetOpen) return;
    setState(() => _episodeSheetOpen = false);
  }

  /// 竖屏全屏的选集：底部滑入并把视频顶成顶部小窗（红果同款），
  /// 不是浮层盖在画面上；收起后视频复原铺满。
  Widget _portraitEpisodePushLayout(BuildContext context) {
    return _PortraitEpisodePushLayout(
      open: _episodeSheetOpen,
      video: _videoPane(context, hideControls: _episodeSheetOpen),
      panel: _episodeSheetPanel(context),
    );
  }

  /// 选集面板内容：标题栏（可收起）+ 选集格子。
  Widget _episodeSheetPanel(BuildContext context) {
    // 选集卡片严格跟随当前 App 主题（旧实现强制 AppTheme.light 白卡，
    // 深色主题下割裂；且格子文字曾因此变白底白字看不清）。集数文字已在
    // RemoteEpisodeButton 里显式取 onSurface/onPrimaryContainer，任意主题可读。
    final theme = Theme.of(context);
    final onSurface = theme.colorScheme.onSurface;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: theme.colorScheme.surface,
        borderRadius: const BorderRadius.vertical(top: Radius.circular(16)),
        boxShadow: [
          BoxShadow(
            color: theme.shadowColor.withValues(alpha: .28),
            blurRadius: 18,
            offset: const Offset(0, -4),
          ),
        ],
      ),
      child: SafeArea(
        top: false,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 12, 8, 4),
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      '选集',
                      style: TextStyle(
                        fontSize: 15,
                        fontWeight: FontWeight.w600,
                        color: onSurface,
                      ),
                    ),
                  ),
                  IconButton(
                    key: const ValueKey('player-episode-sheet-close'),
                    tooltip: '收起选集',
                    onPressed: _closeEpisodeSheet,
                    icon: AppIcon(AppIcons.expandLess, color: onSurface),
                  ),
                ],
              ),
            ),
            Expanded(
              child: PlayerEpisodeGrid(
                episodes: widget.detail.episodes,
                currentIndex: _index,
                keyPrefix: 'sheet-episode',
                dense: true,
                // 标题交给上面的标题栏，避免面板里出现两个「选集」。
                title: '',
                onSelected: (index) {
                  _closeEpisodeSheet();
                  if (index != _index) unawaited(_play(index));
                },
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// 横屏锁屏：锁定期间把屏幕朝向钉在当前方向，旋转设备画面不再跟随；
  /// 解锁时恢复跟随。锁钮本身在 PlayerControls 内部，点它时回调这里。
  Future<void> _setScreenLocked(bool locked) async {
    if (_screenLocked == locked) return;
    _screenLocked = locked;
    final controller = _orientationController;
    if (controller == null) return;
    if (!locked) {
      await controller.lockOrientations(null);
      return;
    }
    await controller.lockOrientations(_lockedOrientationsForNow());
  }

  /// 锁屏期间允许的方向：只锁「轴」——横屏锁横、竖屏锁竖。
  /// 不区分左右翻面（翻面无妨），但横↔竖的轴向切换会被拦住，
  /// 这才是锁屏要拦的误转。
  List<DeviceOrientation> _lockedOrientationsForNow() {
    final landscape =
        MediaQuery.orientationOf(context) == Orientation.landscape;
    return landscape
        ? const [
            DeviceOrientation.landscapeLeft,
            DeviceOrientation.landscapeRight,
          ]
        : const [DeviceOrientation.portraitUp, DeviceOrientation.portraitDown];
  }

  Future<void> _rotate() async {
    if (_rotating || !_fullscreenSupported) {
      return;
    }
    final fullscreen = !_showFullscreen;
    final previous = _fullscreen;
    final previousSuppressed = _automaticFullscreenSuppressed;
    _interactions.cancel(GestureInterruptReason.focusLost);
    _rotating = true;
    setState(() {
      _fullscreen = fullscreen;
      _automaticFullscreenSuppressed = !fullscreen;
    });
    try {
      await _syncPlaybackOrientation(fullscreen: fullscreen);
    } catch (_) {
      if (mounted && !_closed) {
        setState(() {
          _fullscreen = previous;
          _automaticFullscreenSuppressed = previousSuppressed;
        });
        _notice('无法切换全屏，请重试');
      }
    } finally {
      _rotating = false;
      if (mounted && !_closed) _scheduleSystemUi();
    }
  }

  void _notice(String message) {
    if (!mounted || _closed) return;
    ScaffoldMessenger.of(
      context,
    ).showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _setPreferences(PlaybackPreferences preferences) async {
    if (_closed || widget.store.profileEpoch != _profileEpoch) {
      throw StateError('当前用户已变更');
    }
    _interactions.cancel(GestureInterruptReason.manualSpeedChange);
    // 原样透传：以前这里强写 autoAdvance/preload = true，用户在设置里关掉
    // 连播/预载后，改任何一项播放设置都会被无声改回开启。
    final nextPreferences = preferences;
    await widget.store.setPlaybackPreferences(nextPreferences);
    if (!mounted || _closed || widget.store.profileEpoch != _profileEpoch)
      return;
    // 省流/分类覆盖后的实际请求档位：用户在面板选的仍是全局偏好，
    // 下发前统一过一遍 effectiveQuality（高于 720p 压到 720p）。
    final effectiveQuality = _personalization.effectiveQuality(
      SourceSite.classKeyOfId(widget.detail.drama.source),
      nextPreferences.quality,
    );
    final qualityChanged = effectiveQuality != _requestedQuality;
    final decodeChanged = nextPreferences.decode != _decodeMode;
    _enhancement.setPreferences(nextPreferences.enhancement);
    setState(() {
      _speed = nextPreferences.speed;
      _requestedQuality = effectiveQuality;
      _autoAdvance = nextPreferences.autoAdvance;
      _danmakuEnabled = nextPreferences.danmaku;
      _danmakuSpeed = nextPreferences.danmakuSpeed;
      _preloadEnabled = nextPreferences.preload;
      _decodeMode = nextPreferences.decode;
    });
    _danmaku.setEnabled(_danmakuEnabled);
    _syncDanmaku();
    if (qualityChanged) _preloader.clear();
    _syncPreload();
    if (decodeChanged) unawaited(_applyDecodeMode());
    _menuRevision.value++;
    await _interactions.applySpeed();
    if (qualityChanged && _plan?.local != true) {
      await _retry(quality: effectiveQuality);
    }
  }

  /// 播放中切换解码方式：改 mpv `hwdec`，mpv 会即时重建视频解码器。
  /// `auto` 恢复为控制器创建时的平台默认（Android=auto-safe / iOS=no / 桌面=auto）。
  /// 直通档的 vo（mediacodec_embed）只在控制器创建时生效，播放中切过去
  /// 只换解码器，零拷贝直出要重进播放页才完整生效。
  Future<void> _applyDecodeMode() async {
    try {
      final native = _player.platform;
      if (native is! NativePlayer || _closed) return;
      final hwdec = playbackDecodeHwdec(_decodeMode) ?? _platformDefaultHwdec();
      await native.setProperty('hwdec', hwdec);
    } catch (_) {
      // 下发失败不打断播放；下次换集/重启会按偏好重新生效。
    }
  }

  String _platformDefaultHwdec() {
    if (Platform.isAndroid) return 'auto-safe';
    if (Platform.isIOS) return 'no';
    return 'auto';
  }

  /// 视频输出诊断：实际解码方式 / 视频输出 / 像素格式（播放日记增强）。
  Future<String> _videoDiagnostics() async {
    try {
      final native = _player.platform;
      if (native is! NativePlayer || _closed) return '当前播放引擎不支持诊断';
      final mpv = VideoEnhancementMpv(native);
      await mpv.initialize();
      String read(String property) {
        try {
          return mpv.read(property)?.toString() ?? '';
        } catch (_) {
          return '';
        }
      }

      String part(String label, String value) =>
          '$label：${value.isEmpty ? '未知' : value}';
      return [
        part('实际解码', read('hwdec-current')),
        part('视频输出', read('current-vo')),
        part('像素格式', read('video-params/pixelformat')),
      ].join('\n');
    } catch (_) {
      return '读取诊断失败';
    }
  }

  Future<void> _toggleFavorite() async {
    try {
      await widget.store.toggleFavorite(widget.detail.drama);
      if (mounted && !_closed) setState(() {});
    } catch (_) {
      _notice('追剧记录未能保存，请检查存储空间后重试');
    }
  }

  Future<void> _toggleDanmaku() async {
    if (widget.detail.drama.source != 'hongguo') return;
    final next = !_danmakuEnabled;
    try {
      await _setPreferences(_preferences.copyWith(danmaku: next));
      if (!mounted || _closed) return;
      // 开了却拿不到弹幕身份时立刻说清楚，别让用户对着空画面等
      // （本地播放现在也挂会话，未缓存且模块无标识时同样报不支持）。
      if (next && !_danmaku.supported) {
        _notice('本集暂不支持弹幕');
      }
    } catch (_) {
      _notice('弹幕偏好未能保存，请重试');
    }
  }

  Future<void> _retryDanmakuFromControls() async {
    try {
      _danmaku.retry();
      _menuRevision.value++;
    } catch (_) {
      _notice('弹幕重试失败，请稍后再试');
    }
  }

  Future<void> _submitDownloadSelection(DownloadSelection selection) async {
    if (!widget.repository.supportsDownloads ||
        !widget.store.canDownload ||
        widget.store.profileEpoch != _profileEpoch ||
        widget.mediaId != null) {
      return;
    }
    final added = await widget.repository.enqueueDownloads(
      widget.detail,
      selection.episodes,
      quality: selection.quality,
    );
    if (!mounted || _closed) return;
    if (added > 0) DownloadSummary.instance.poke();
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(added == 0 ? '所选集数已在下载列表中' : '已加入 $added 集，已有任务自动跳过'),
        action: SnackBarAction(
          label: '查看',
          onPressed: () {
            Navigator.of(context).push(
              MaterialPageRoute<void>(
                builder: (_) => DownloadsScreen(
                  repository: widget.repository,
                  store: widget.store,
                ),
              ),
            );
          },
        ),
      ),
    );
  }

  Future<void> _openPanel(PlayerMenuSection section) async {
    if (_panelOpen || _closed) return;
    // 竖屏全屏的选集不走右侧浮层：改成底部滑入、把视频顶成顶部小窗
    // （红果同款），不再盖住画面。
    if (section == PlayerMenuSection.episodes && _episodeSheetEligible) {
      _openEpisodeSheet();
      return;
    }
    _cancelAdvanceCountdown();
    _interactions.cancel(GestureInterruptReason.dialogOpened);
    setState(() => _panelOpen = true);
    try {
      // 选集/倍速/清晰度走右侧滑出面板（清晰度面板内一并收增强画质设置）；
      // 电视端所有面板仍走原来的居中弹窗（遥控焦点导航在该版式上可靠）。
      final sidePanel =
          !_television &&
          (section == PlayerMenuSection.episodes ||
              section == PlayerMenuSection.speed ||
              section == PlayerMenuSection.quality);
      if (sidePanel) {
        await _openSidePanel(section);
      } else {
        await _openWidePanel(section);
      }
    } finally {
      if (mounted && !_closed) {
        setState(() => _panelOpen = false);
        _playerFocus.requestFocus();
      }
    }
  }

  /// 手机/桌面：二级功能一律从右侧滑出，不再开居中玻璃弹窗。
  Future<void> _openSidePanel(PlayerMenuSection section) async {
    switch (section) {
      case PlayerMenuSection.episodes:
        final picked = await showPlayerSidePanel<int>(
          context: context,
          title: '选集 · 共 ${widget.detail.episodes.length} 集',
          builder: (panelContext) => PlayerEpisodeGrid(
            episodes: widget.detail.episodes,
            currentIndex: _index,
            keyPrefix: 'menu-episode',
            // 面板只有 320dp 宽，标准 3 列格子又宽又高；这里换小格子密度档。
            dense: true,
            onSelected: (index) => Navigator.pop(panelContext, index),
          ),
        );
        if (picked != null && mounted && !_closed && picked != _index) {
          await _play(picked);
        }
      case PlayerMenuSection.speed:
        final picked = await showPlayerSidePanel<double>(
          context: context,
          title: '播放倍速',
          builder: (panelContext) => SideChoiceGrid(
            keyPrefix: 'side-speed',
            selected: _speed,
            choices: [
              for (final speed in playbackSpeeds)
                SideChoice(speed, '${speed}x'),
            ],
            onSelect: (choice) =>
                Navigator.pop(panelContext, choice.key as double),
          ),
        );
        if (picked != null && mounted && !_closed && picked != _speed) {
          await _setPreferences(_preferences.copyWith(speed: picked));
        }
      case PlayerMenuSection.quality:
        final qualities = (_plan?.qualities ?? const <int>[])
            .where((quality) => quality > 0)
            .toList();
        if (qualities.isEmpty) {
          _notice('本集没有可切换的画质');
          return;
        }
        final picked = await showPlayerSidePanel<int>(
          context: context,
          title: '清晰度',
          builder: (panelContext) {
            // _enhancementForUi 是 getter，无法在 spread 内被提升为非空类型，
            // 先存成局部变量再判空。
            final enhancementUi = _enhancementForUi;
            return ListView(
              padding: EdgeInsets.zero,
              children: [
                SideChoiceList(
                  keyPrefix: 'side-quality',
                  selected: _requestedQuality > 0
                      ? _requestedQuality
                      : _plan?.quality,
                  choices: [
                    for (final quality in qualities)
                      SideChoice(quality, '${quality}P'),
                  ],
                  onSelect: (choice) =>
                      Navigator.pop(panelContext, choice.key as int),
                  shrinkWrap: true,
                  physics: const NeverScrollableScrollPhysics(),
                ),
                // 增强画质设置原来只在手机端「清晰度」玻璃弹窗里露面，改侧栏后
                // 必须一并收进来，否则手机端会失去增强设置入口（TV 端仍走玻璃弹窗）。
                if (enhancementUi != null) ...[
                  // 侧面板底色跟随主题，分隔线不能写死白色系（浅色主题隐形）。
                  Divider(
                    height: 1,
                    color: Theme.of(panelContext).colorScheme.outlineVariant,
                  ),
                  VideoEnhancementSettings(
                    controller: enhancementUi,
                    onChanged: (enhancement) => _setPreferences(
                      _preferences.copyWith(enhancement: enhancement),
                    ),
                    onCompare: () => unawaited(_enhancement.toggleCompare()),
                  ),
                ],
              ],
            );
          },
        );
        if (picked != null &&
            mounted &&
            !_closed &&
            picked != _requestedQuality) {
          await _setPreferences(_preferences.copyWith(quality: picked));
        }
      case PlayerMenuSection.settings:
        // 播放设置面板只在电视端出现（遥控器需要一屏全览），手机端设置项
        // 分别在倍速/清晰度面板里。
        break;
    }
  }

  /// 电视端与宽屏兜底：保留原来的居中弹窗（遥控焦点导航在这个版式上可靠）。
  Future<void> _openWidePanel(PlayerMenuSection section) async {
    // 菜单严格跟随当前 App 主题：旧实现在全屏时强制 AppTheme.dark，
    // 浅色主题下弹出深色菜单（或反之），出现未套主题的割裂组件。
    final menuTheme = Theme.of(context);
    final index = await showDialog<int>(
      context: context,
      builder: (menuContext) => AnimatedBuilder(
        animation: Listenable.merge([
          _menuRevision,
          widget.store,
          _danmaku,
          _preloader,
        ]),
        builder: (_, _) => Theme(
          data: menuTheme,
          child: PlayerMenu(
            section: section,
            episodes: widget.detail.episodes,
            currentIndex: _index,
            preferences: _preferences,
            qualities: _plan?.qualities ?? [],
            actualQuality: _plan?.quality ?? 0,
            local: _plan?.local == true,
            favorite: widget.store.isFavorite(widget.detail.drama.id),
            mobile: _mobile,
            onEpisode: (index) => Navigator.pop(menuContext, index),
            onPreferences: _setPreferences,
            showDanmaku: _plan?.danmakuId.isNotEmpty == true,
            danmakuStatus: _danmaku.status,
            onRetryDanmaku: _danmaku.canRetry ? _danmaku.retry : null,
            preloadStatus: _preloader.status,
            enhancement: _enhancementForUi,
            onCompareEnhancement: () {
              unawaited(_enhancement.toggleCompare());
              Navigator.pop(menuContext);
            },
            videoDiagnostics: _videoDiagnostics,
            onFavorite: () => widget.store.toggleFavorite(widget.detail.drama),
          ),
        ),
      ),
    );
    if (mounted && !_closed && index != null && index != _index) {
      await _play(index);
    }
  }

  /// 生效的跳过标记：手动标定优先，缺的段用站源社区预设补上。预设的
  /// 片尾是「距结尾 N 秒」，要拿到片长才换算得成绝对位置；片长未知
  /// 时该段保持 0（[resolveSkipAction] 会当作未设置）。
  EpisodeSkipMarks _effectiveSkipMarks(double duration) {
    if (_skipIntroSeconds <= 0 && _skipOutroFromEnd <= 0) return _skipMarks;
    // 预设片尾按 duration-N 换算，钳制规则见 effectiveSkipMarks：
    // 短片长/片长漂移时整段作废，避免开播即被判成片尾连环切集。
    return effectiveSkipMarks(
      manual: _skipMarks,
      introPreset: _skipIntroSeconds.toDouble(),
      outroFromEnd: _skipOutroFromEnd.toDouble(),
      duration: duration,
    );
  }

  /// 播到片头/片尾标记点时准备自动跳过（判定规则在 [resolveSkipAction]）。
  ///
  /// 加载中、出错、面板打开、后台与画中画都不打扰，免得和用户的操作打架；
  /// 每段一次播放只生效一次，用户拖回片头/片尾重看不会被拽走。
  /// 命中后不立即跳：先起 3 秒可取消倒计时（[_startSkipCountdown]），
  /// 走完才真正执行——用户来得及反悔，也来得及点一下立即跳。
  void _applySkipMarks(Duration position) {
    if (_closed ||
        _loading ||
        _error != null ||
        _panelOpen ||
        _pictureInPictureVisible ||
        !_foreground) {
      return;
    }
    // 「自动跳片头片尾」关掉时只保留手动标定？不——开关管的是整个
    // 自动跳过（含站源预设），关掉后用户仍可手动点「跳过片头」按钮。
    if (!_personalization.autoSkip) return;
    final marks = _effectiveSkipMarks(
      _player.state.duration.inMilliseconds / 1000,
    );
    if (marks.isEmpty) return;
    final action = resolveSkipAction(
      position: position.inMilliseconds / 1000,
      duration: _player.state.duration.inMilliseconds / 1000,
      marks: marks,
      introApplied: _introSkipped,
      outroApplied: _outroSkipped,
      hasNextEpisode: _index + 1 < widget.detail.episodes.length,
    );
    switch (action) {
      case SkipMarkAction.none:
        return;
      case SkipMarkAction.skipIntro:
      case SkipMarkAction.skipOutro:
        // 同一段倒计时已在进行中：不重复起表（位置事件约 150ms 一次，
        // 倒计时期间会反复命中同一动作）。
        if (_skipCountdown.value?.$1 == action) return;
        _startSkipCountdown(action);
    }
  }

  /// 起跳过倒计时：3 秒窗口，100ms 一 tick，走完自动执行。
  void _startSkipCountdown(SkipMarkAction action) {
    _skipCountdownTimer?.cancel();
    _skipCountdown.value = (action, kSkipCountdownSeconds);
    _skipCountdownTimer = Timer.periodic(
      const Duration(milliseconds: 100),
      (_) => _tickSkipCountdown(),
    );
  }

  /// 倒计时走一拍：归零就执行（执行前重查守卫与判定，用户可能已拖走）。
  void _tickSkipCountdown() {
    if (_closed) return;
    final current = _skipCountdown.value;
    if (current == null) return;
    final (action, remaining) = current;
    final next = remaining - 0.1;
    if (next > 0) {
      _skipCountdown.value = (action, next);
      return;
    }
    _cancelSkipCountdown(consume: false);
    _executeSkipMark(action);
  }

  /// 收倒计时：[consume] 为真时把该段标记为「已生效」——取消和执行都算
  /// 消费，本集内不再自动触发（每播放会话只跳一次）。
  void _cancelSkipCountdown({required bool consume}) {
    _skipCountdownTimer?.cancel();
    _skipCountdownTimer = null;
    final action = _skipCountdown.value?.$1;
    _skipCountdown.value = null;
    if (consume) {
      if (action == SkipMarkAction.skipIntro) _introSkipped = true;
      if (action == SkipMarkAction.skipOutro) _outroSkipped = true;
    }
  }

  /// 真正执行跳过（倒计时走完或用户点胶囊立即跳）。
  ///
  /// 执行前重查一遍守卫与判定：加载中/面板/后台不跳也不消费（恢复后
  /// 下一个位置事件会重新起表）；用户已拖出区间时静默放弃。
  void _executeSkipMark(SkipMarkAction action) {
    if (_closed ||
        _loading ||
        _error != null ||
        _panelOpen ||
        _pictureInPictureVisible ||
        !_foreground) {
      return;
    }
    if (!_personalization.autoSkip) return;
    final durationSeconds = _player.state.duration.inMilliseconds / 1000;
    final marks = _effectiveSkipMarks(durationSeconds);
    final stillWanted = resolveSkipAction(
      position: _player.state.position.inMilliseconds / 1000,
      duration: durationSeconds,
      marks: marks,
      introApplied: _introSkipped,
      outroApplied: _outroSkipped,
      hasNextEpisode: _index + 1 < widget.detail.episodes.length,
    );
    if (stillWanted != action) return;
    switch (action) {
      case SkipMarkAction.none:
        return;
      case SkipMarkAction.skipIntro:
        _introSkipped = true;
        _interactions.hint('已跳过片头');
        // seek 失败要复位标记，否则本集永远停在片头且不再重试。
        unawaited(
          _applyIntroSeek(
            Duration(milliseconds: (marks.introEnd * 1000).round()),
          ),
        );
      case SkipMarkAction.skipOutro:
        _outroSkipped = true;
        _cancelAdvanceCountdown();
        _interactions.hint('已跳过片尾');
        unawaited(_saveProgress(flush: true));
        unawaited(_play(_index + 1, showControlsOnReady: false, haptic: false));
    }
  }

  /// 跳片头：seek 没落地就把「已跳过」标记还回去，让下一个位置事件重试。
  /// open 刚完成、duration 未知或缓冲不足时 seek 会抛错，旧实现先置标记
  /// 再 fire-and-forget，失败后本集再也不跳片头。
  Future<void> _applyIntroSeek(Duration target) async {
    final succeeded = await _seekTo(target);
    if (!succeeded && !_closed) _introSkipped = false;
  }

  /// 返回 seek 是否真正落地（供跳片头决定是否回滚标记）。
  DateTime? _lastSeekFailureNoticeAt;

  Future<bool> _seekTo(Duration target) async {
    if (_closed || _loading || _error != null) return false;
    _handoffOwned = false;
    widget.handoff?.fail('接收端已调整播放位置');
    final ticket = ++_seekSequence;
    _lastSeekAt = DateTime.now();
    final generation = _generation;
    _danmaku.beginSeek();
    _enhancement.ignorePerformance();
    var succeeded = false;
    try {
      await _player.seek(target);
      succeeded = true;
    } catch (_) {
      // 跳片头失败会由位置事件驱动重试（约 150ms 一次），提示不限频会
      // 排队刷屏；2 秒内只提示一次，手动 seek 的连续失败同样受益。
      final now = DateTime.now();
      if (_lastSeekFailureNoticeAt == null ||
          now.difference(_lastSeekFailureNoticeAt!) >=
              const Duration(seconds: 2)) {
        _lastSeekFailureNoticeAt = now;
        _notice('跳转失败，请重试');
      }
    } finally {
      if (!_closed && ticket == _seekSequence && generation == _generation) {
        _danmaku.endSeek(succeeded ? target : _player.state.position);
      }
    }
    return succeeded;
  }

  void _seek(int seconds) {
    final desired = _player.state.position + Duration(seconds: seconds);
    final maxDuration = _player.state.duration;
    final target = desired < Duration.zero
        ? Duration.zero
        : maxDuration > Duration.zero && desired > maxDuration
        ? maxDuration
        : desired;
    unawaited(_seekTo(target));
  }

  Future<void> _televisionEpisodes(BuildContext context) async {
    if (_panelOpen || _closed) return;
    setState(() => _panelOpen = true);
    int? index;
    try {
      index = await showDialog<int>(
        context: context,
        builder: (_) => Theme(
          data: televisionTheme(AppTheme.dark),
          child: TelevisionEpisodeDialog(
            episodes: widget.detail.episodes,
            currentIndex: _index,
          ),
        ),
      );
    } finally {
      if (mounted && !_closed) setState(() => _panelOpen = false);
    }
    if (index != null && mounted && !_closed && index != _index) {
      await _play(index);
    }
  }

  Future<void> _televisionSettings(BuildContext context) async {
    if (_panelOpen || _closed) return;
    setState(() => _panelOpen = true);
    TelevisionPlaybackSetting? selection;
    try {
      selection = await showDialog<TelevisionPlaybackSetting>(
        context: context,
        builder: (menuContext) => AnimatedBuilder(
          animation: Listenable.merge([_danmaku, _preloader]),
          builder: (_, _) => Theme(
            data: televisionTheme(AppTheme.dark),
            child: TelevisionSettingsDialog(
              speed: _speed,
              quality: _requestedQuality,
              actualQuality: _plan?.quality ?? 0,
              qualities: _plan?.qualities ?? [],
              favorite: widget.store.isFavorite(widget.detail.drama.id),
              onFavorite: _toggleFavorite,
              autoAdvance: _autoAdvance,
              danmaku: _danmakuEnabled,
              showDanmaku: _plan?.danmakuId.isNotEmpty == true,
              danmakuStatus: _danmaku.status,
              onRetryDanmaku: _danmaku.canRetry ? _danmaku.retry : null,
              preload: _preloadEnabled,
              preloadStatus: _preloader.status,
              enhancement: _enhancementForUi,
              onCompareEnhancement: () {
                unawaited(_enhancement.toggleCompare());
                Navigator.pop(menuContext);
              },
            ),
          ),
        ),
      );
    } finally {
      if (mounted && !_closed) setState(() => _panelOpen = false);
    }
    if (selection == null || !mounted || _closed) return;
    try {
      await _setPreferences(
        _preferences.copyWith(
          speed: selection.speed,
          quality: selection.quality,
          autoAdvance: _preferences.autoAdvance,
          danmaku: selection.danmaku,
          preload: _preferences.preload,
          enhancement: selection.enhancement,
        ),
      );
    } catch (_) {
      _notice('播放偏好未能保存，请重试');
    }
  }

  /// 返回语义统一（用户定调）：左上返回键永远「返回上一页」，
  /// 退出全屏由独立键负责，系统返回手势则先退回内嵌形态。
  /// 个性化「直接回首页」：内嵌形态下不再回详情页，一步退到根路由；
  /// 全屏/选集面板仍先收起（与系统返回同一套先收起逻辑）。
  void _back() {
    _cancelAdvanceCountdown();
    if (_personalization.backBehavior == backBehaviorExit &&
        !_television &&
        _viewMode == PlaybackViewMode.inline &&
        !_episodeSheetOpen) {
      Navigator.of(context).popUntil((route) => route.isFirst);
      return;
    }
    Navigator.of(context).maybePop();
  }

  @override
  void dispose() {
    // 防抖窗内退页：补落一笔亮度/音量（_persistMediaMemory 会看 _closed，
    // 必须赶在置位前同步发起，否则最后一次手势调整会丢）
    if (_mediaMemoryTimer?.isActive ?? false) {
      _mediaMemoryTimer?.cancel();
      unawaited(_persistMediaMemory());
    }
    _closed = true;
    final enhancementClosed = _enhancement.close();
    LanController.current?.detachPlayback(_lanIdentity);
    widget.handoff?.fail('接收端已退出播放');
    widget.store.removeListener(_accessChanged);
    _danmaku.dispose();
    _preloader.dispose();
    _generation++;
    WidgetsBinding.instance.removeObserver(this);
    _saveTimer?.cancel();
    _mediaMemoryTimer?.cancel();
    _advanceTimer?.cancel();
    _skipCountdownTimer?.cancel();
    _skipCountdown.dispose();
    // 亮度改的是窗口真实亮度，离开播放器要还给系统
    unawaited(_interactions.releaseBrightness());
    _healthTimer?.cancel();
    _errorTimer?.cancel();
    _pictureInPictureExitTimer?.cancel();
    _gestureHintTimer?.cancel();
    if (_pictureInPictureHandlerInstalled) {
      _pipInstances.remove(this);
      // 还有别的播放页在栈里时不能清 handler：清了下层就收不到画中画事件。
      if (_pipInstances.isEmpty) {
        AppDevice.channel.setMethodCallHandler(null);
      }
    }
    _battery.dispose();
    _interactions.dispose();
    _playerFocus.dispose();
    _menuRevision.dispose();
    unawaited(_saveProgress(flush: true));
    for (final subscription in _subscriptions) {
      subscription.cancel();
    }
    unawaited(widget.repository.release(_session));
    // 启动薄壳的并行解析若还没被 _play 消费，落地后释放会话，避免槽位泄漏。
    _warmupFuture?.catchError((Object _) {}).then((plan) {
      if (plan != null) {
        unawaited(
          widget.repository.release(plan.session).catchError((Object _) {}),
        );
      }
    });
    unawaited(_loader.close().catchError((Object _) {}));
    unawaited(
      _operations.catchError((Object _) {}).then((_) async {
        await _interactions.pendingRates.catchError((Object _) {});
        await enhancementClosed.catchError((Object _) {});
        await _player.dispose();
      }),
    );
    if (Platform.isWindows && !_mobile) {
      unawaited(windowManager.setFullScreen(false));
    } else if (_mobile || _television && Platform.isAndroid) {
      unawaited(
        (_orientationController?.releasePlayback(this) ??
                SystemChrome.setPreferredOrientations(
                  AppOrientationController.orientations(
                    television: _television,
                  ),
                ))
            .catchError((Object _) {}),
      );
      // 退出后按设备方向恢复：横屏回沉浸首页（衔接 home_screen 的沉浸
      // 同步），竖屏恢复常规 edgeToEdge。
      unawaited(
        SystemChrome.setEnabledSystemUIMode(
          _exitImmersive
              ? SystemUiMode.immersiveSticky
              : SystemUiMode.edgeToEdge,
        ),
      );
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final inherited = Theme.of(context);
    final theme = _television ? televisionTheme(inherited) : inherited;
    return Theme(
      data: theme,
      child: Builder(
        builder: (context) {
          // 缓存退出时是否手机横屏（dispose 无 context，恢复模式按此判定）。
          _exitImmersive = AppLayout.landscapePhone(context);
          final fullscreen = _showFullscreen;
          final overlayBrightness = fullscreen
              ? Brightness.dark
              : Theme.of(context).brightness;
          return AnnotatedRegion<SystemUiOverlayStyle>(
            value: AppTheme.systemBars(overlayBrightness),
            child: _buildPlayer(context),
          );
        },
      ),
    );
  }

  /// 电视播放页标题行右侧的「网速 + 时间」（移植自上游 64688c8）。
  /// 手机端不显示：窄屏标题行放不下，且手机本身有系统状态栏。
  Widget? _statusExtra(BuildContext context) {
    if (!AppLayout.isTelevision(context)) return null;
    final speed = widget.store.showNetworkSpeed;
    final clock = widget.store.showClock;
    if (!speed && !clock) return null;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (speed)
          NetworkSpeedText(
            key: const ValueKey('player-network-speed'),
            read: widget.repository.streamSpeed,
            style: _statusStyle,
          ),
        if (speed && clock) const SizedBox(width: 10),
        if (clock)
          ClockText(key: const ValueKey('player-clock'), style: _statusStyle),
        const SizedBox(width: 6),
      ],
    );
  }

  static const _statusStyle = TextStyle(
    color: Colors.white,
    fontSize: 13,
    fontWeight: FontWeight.w600,
    fontFeatures: [FontFeature.tabularFigures()],
    shadows: [Shadow(blurRadius: 4, color: Colors.black87)],
  );

  Widget _buildPlayer(BuildContext context) {
    final title = widget.detail.drama.title;
    final fullscreen = _showFullscreen;
    final pictureInPicture = _pictureInPictureVisible;
    return PopScope(
      // 系统返回不再被改写成「旋转」：全屏时先退回内嵌，内嵌时才真的退出页面。
      // 选集面板不能进 canPop：那会让返回键直接把整个播放页 pop 掉，
      // 下面「先收起面板」的分支永远走不到。
      canPop: _television || _viewMode == PlaybackViewMode.inline,
      onPopInvokedWithResult: (didPop, result) {
        if (didPop || _television) return;
        // 选集面板开着时先收起它，再谈退出全屏。
        if (_episodeSheetOpen) {
          _closeEpisodeSheet();
          return;
        }
        unawaited(_setViewMode(PlaybackViewMode.inline));
      },
      child: CallbackShortcuts(
        bindings: {
          // 只接管 Esc：返回键走系统 popRoute，否则两条通道各弹一层。
          const SingleActivator(LogicalKeyboardKey.escape): _back,
        },
        child: Focus(
          focusNode: _playerFocus,
          onKeyEvent: (_, event) {
            if (_television ||
                _panelOpen ||
                !_playerFocus.hasPrimaryFocus ||
                !(ModalRoute.of(context)?.isCurrent ?? true)) {
              return KeyEventResult.ignored;
            }
            return _interactions.key(event);
          },
          autofocus: !_television,
          canRequestFocus: !_television,
          skipTraversal: _television,
          child: Scaffold(
            // 视频页底色统一深色：旧实现在全屏黑/非全屏主题色之间硬切，
            // 视频 surface 未覆盖的间隙会透出浅色主题底（0xFFFAF8F6），
            // 表现为「先黑后白」闪烁。画面区域本就是影院黑，UI 控件另走主题。
            backgroundColor: Colors.black,
            appBar: pictureInPicture || fullscreen || _mobile
                ? null
                : AppBar(
                    title: Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                    actions: [
                      IconButton(
                        tooltip: '旋转与全屏',
                        onPressed: _rotate,
                        icon: AppIcon(AppIcons.screenRotate),
                      ),
                    ],
                  ),
            body: pictureInPicture
                ? _videoPane(context)
                : SafeArea(
                    // 只有「手机 + 非全屏 + 竖屏」才需要给系统栏让位：
                    // 全屏走 immersiveSticky（系统栏已隐藏），横屏则要求画面
                    // 铺到屏幕边缘——两种情况再留状态栏高度都会让画面整体
                    // 下移、上下不对称，看起来像没居中。
                    top:
                        !_television &&
                        !fullscreen &&
                        _mobile &&
                        MediaQuery.orientationOf(context) ==
                            Orientation.portrait,
                    bottom: !fullscreen,
                    // 手机横屏时挖孔会转到左侧（本机 1200×2608 竖屏、横屏后
                    // 左边缘 144px 是 displayCutout），SafeArea 默认会为它让位，
                    // 画面就被整体推右、左右黑边不对称。画面要铺满整屏，
                    // 让位交给控制栏自己（PlayerControls._sideChromeInset）。
                    left: !_mobile,
                    right: !_mobile,
                    child: LayoutBuilder(
                      builder: (context, constraints) {
                        // 宽屏判定含高度门槛（同 detail_screen/home_screen）：
                        // 手机横屏逻辑高度 <600，仍走手机播放布局。
                        final desktop =
                            constraints.maxWidth >= 840 &&
                            constraints.maxHeight >= 600;
                        if (fullscreen) {
                          // 竖屏全屏的选集走「底部滑入、推挤视频」布局，
                          // 其余形态维持普通铺满（横屏选集仍用右侧浮层）。
                          if (_episodeSheetEligible) {
                            return _portraitEpisodePushLayout(context);
                          }
                          return _videoPane(context);
                        }
                        if (desktop ||
                            constraints.maxWidth >
                                constraints.maxHeight * 1.3) {
                          return Row(
                            children: [
                              Expanded(
                                child: Column(
                                  children: [
                                    Expanded(child: _videoPane(context)),
                                  ],
                                ),
                              ),
                              SizedBox(
                                width: desktop ? 312 : 210,
                                child: _episodePanel(),
                              ),
                            ],
                          );
                        }
                        if (_mobile) {
                          final height = (constraints.maxWidth / _aspectRatio)
                              .clamp(0.0, constraints.maxHeight * .72);
                          return Column(
                            children: [
                              SizedBox(
                                height: height,
                                width: double.infinity,
                                child: _videoPane(context),
                              ),
                              Expanded(child: _mobilePlaybackPanel()),
                            ],
                          );
                        }
                        final height = (constraints.maxWidth / _aspectRatio)
                            .clamp(0.0, constraints.maxHeight * .64);
                        return Column(
                          children: [
                            SizedBox(
                              height: height,
                              width: double.infinity,
                              child: _videoPane(context),
                            ),
                            Expanded(child: _episodePanel()),
                          ],
                        );
                      },
                    ),
                  ),
          ),
        ),
      ),
    );
  }

  /// 竖屏全屏竖滑切集时，在画面滑走露出的区域预览目标集；
  /// 到头了直接说明边界，避免「黑一片还以为能切」。
  Widget _episodeDragPreview(double drag) {
    if (drag.abs() < 4) return const SizedBox.shrink();
    final forward = drag > 0;
    final next = _index + (forward ? 1 : -1);
    final episodes = widget.detail.episodes;
    final atEdge = next < 0 || next >= episodes.length;
    String label;
    if (atEdge) {
      label = forward ? '已经是最后一集' : '已经是第一集';
    } else {
      final ep = episodes[next];
      final extra = ep.remoteLabel;
      label =
          '${forward ? '下一集' : '上一集'} · 第 ${ep.number} 集'
          '${extra == null || extra.isEmpty ? '' : ' · $extra'}';
    }
    return IgnorePointer(
      child: Align(
        alignment: Alignment(0, forward ? 0.86 : -0.86),
        child: Container(
          key: const ValueKey('player-episode-drag-preview'),
          margin: const EdgeInsets.symmetric(horizontal: 24),
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
          decoration: BoxDecoration(
            color: Colors.black.withValues(alpha: .72),
            borderRadius: BorderRadius.circular(18),
          ),
          child: Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: Colors.white,
              fontSize: 13.5,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }

  /// 全剧播完的终点卡：给明确的收尾与出口，不再只是停在那里。
  Widget _buildFinishedAllCard() {
    final total = widget.detail.episodes.length;
    return Positioned.fill(
      child: Container(
        key: const ValueKey('player-finished-all'),
        color: Colors.black.withValues(alpha: .62),
        alignment: Alignment.center,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 32),
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: const Color(0xE6242424),
              borderRadius: BorderRadius.circular(20),
              border: Border.all(color: Colors.white.withValues(alpha: .14)),
            ),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(24, 22, 24, 16),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const Text(
                    '全剧已看完',
                    style: TextStyle(
                      color: Colors.white,
                      fontSize: 18,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(height: 8),
                  Text(
                    '共 $total 集 · 已播到最后一集',
                    style: TextStyle(
                      color: Colors.white.withValues(alpha: .72),
                      fontSize: 13,
                    ),
                  ),
                  const SizedBox(height: 18),
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      FilledButton(
                        key: const ValueKey('player-finished-replay'),
                        onPressed: () => unawaited(_play(0)),
                        child: const Text('重播'),
                      ),
                      const SizedBox(width: 12),
                      OutlinedButton(
                        key: const ValueKey('player-finished-back'),
                        onPressed: _back,
                        child: const Text('返回'),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// 画面层：按当前比例档位决定 fit。带 aspect 的档位（16:9 / 4:3 / 9:16）
  /// 把画面裁进固定形状的框里，用来消黑边或统一画面形状。
  Widget _videoLayer() {
    final mode = _fitMode;
    Widget surface(BoxFit fit) => Video(
      controller: _video!,
      fit: fit,
      controls: (_) => const SizedBox.shrink(),
    );
    final aspect = mode.aspect;
    if (aspect == null) return surface(mode.fit);
    return Center(
      child: AspectRatio(
        aspectRatio: aspect,
        child: ClipRect(child: surface(mode.fit)),
      ),
    );
  }

  /// 画面与片头尾：画面比例、音轨、片头/片尾标定合成一块右侧面板，
  /// 入口收在上行（用户定调：比例要和跳过片头在一起，别再各占一颗按钮）。
  Future<void> _showDisplayOptions() async {
    if (_panelOpen || _closed) return;
    _cancelAdvanceCountdown();
    _interactions.cancel(GestureInterruptReason.dialogOpened);
    setState(() => _panelOpen = true);
    try {
      await showPlayerSidePanel<void>(
        context: context,
        title: '画面与片头尾',
        builder: (_) => _displayOptionsPanel(),
      );
    } finally {
      if (mounted && !_closed) {
        setState(() => _panelOpen = false);
        _playerFocus.requestFocus();
      }
    }
  }

  Widget _displayOptionsPanel() {
    return StatefulBuilder(
      builder: (context, setPanel) {
        final tracks = _player.state.tracks.audio;
        final current = _player.state.track.audio;
        return ListView(
          padding: const EdgeInsets.fromLTRB(18, 14, 18, 24),
          children: [
            _panelLabel('画面比例'),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (final mode in _PlayerFitMode.values)
                  _panelChip(
                    key: ValueKey('display-fit-${mode.name}'),
                    label: mode.label,
                    selected: mode == _fitMode,
                    onTap: () {
                      setState(() => _fitMode = mode);
                      setPanel(() {});
                    },
                  ),
              ],
            ),
            if (tracks.length > 1) ...[
              const SizedBox(height: 20),
              _panelLabel('音轨'),
              for (var index = 0; index < tracks.length; index++)
                _panelRow(
                  key: ValueKey('display-audio-$index'),
                  label: _audioTrackLabel(tracks[index], index),
                  selected: tracks[index].id == current.id,
                  onTap: () async {
                    try {
                      await _player.setAudioTrack(tracks[index]);
                    } catch (_) {
                      _notice('切换音轨失败，请重试');
                    }
                    if (mounted && !_closed) setPanel(() {});
                  },
                ),
            ],
            const SizedBox(height: 18),
            // 面板底色跟随主题 surface（浅色主题为白），分隔线不能写死白色系，
            // 否则浅色主题下白线贴白底等于隐形。outlineVariant 两端都可见。
            Divider(
              color: Theme.of(context).colorScheme.outlineVariant,
              height: 1,
            ),
            const SizedBox(height: 14),
            _panelLabel('片头尾'),
            SkipMarksPanel(
              player: _player,
              marks: _skipMarks,
              scrollable: false,
              padding: const EdgeInsets.fromLTRB(0, 8, 0, 0),
              onSaved: (next) async {
                _skipMarks = next;
                if (mounted && !_closed) setState(() {});
                await widget.store.setSkipMarks(_skipMarksId, next);
              },
            ),
          ],
        );
      },
    );
  }

  Widget _panelLabel(String text) => Padding(
    padding: const EdgeInsets.only(bottom: 10),
    child: Text(
      text,
      style: TextStyle(
        fontSize: 12,
        fontWeight: FontWeight.w600,
        letterSpacing: .3,
        // 分组标题跟随主题：浅色主题白面板上写死白色 .55 会白底白字隐形。
        color: Theme.of(context).colorScheme.onSurfaceVariant,
      ),
    ),
  );

  Widget _panelChip({
    required Key key,
    required String label,
    required bool selected,
    required VoidCallback onTap,
  }) {
    // 选中态用主题主色（浅色主题下不再是白底黑字，深色主题观感不变）；
    // 未选中态底色/文字都走 onSurface 系，浅色主题白面板上才可见。
    final colors = Theme.of(context).colorScheme;
    return GestureDetector(
      key: key,
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: Container(
        height: 40,
        constraints: const BoxConstraints(minWidth: 64),
        padding: const EdgeInsets.symmetric(horizontal: 12),
        decoration: BoxDecoration(
          color: selected
              ? colors.primary
              : colors.onSurface.withValues(alpha: .08),
          borderRadius: BorderRadius.circular(8),
        ),
        alignment: Alignment.center,
        child: Text(
          label,
          maxLines: 1,
          style: TextStyle(
            fontSize: 13,
            fontWeight: FontWeight.w600,
            color: selected ? colors.onPrimary : colors.onSurface,
          ),
        ),
      ),
    );
  }

  Widget _panelRow({
    required Key key,
    required String label,
    required bool selected,
    required VoidCallback onTap,
  }) {
    final colors = Theme.of(context).colorScheme;
    final primary = colors.primary;
    return InkWell(
      key: key,
      onTap: onTap,
      child: SizedBox(
        height: 46,
        child: Row(
          children: [
            Expanded(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: 14,
                  fontWeight: selected ? FontWeight.w600 : null,
                  // 未选中行写死白色 .8 在浅色主题白面板上隐形，改 onSurface。
                  color: selected ? primary : colors.onSurface,
                ),
              ),
            ),
            if (selected) AppIcon(AppIcons.check, size: 18, color: primary),
          ],
        ),
      ),
    );
  }

  String _audioTrackLabel(AudioTrack track, int index) {
    final title = track.title?.trim() ?? '';
    if (title.isNotEmpty) return title;
    final language = track.language?.trim() ?? '';
    if (language.isNotEmpty) return language;
    return '音轨 ${index + 1}';
  }

  /// 控制层（顶栏 + 进度行 + 按钮行）。
  ///
  /// 单独抽出来是为了让「竖屏全屏选集推挤」布局复用同一套控制栏：推挤时
  /// 把它淡出即可，不必把几十个参数再抄一份、也免得两处接线走偏。
  Widget _controlsOverlay({required bool hideOverlay}) {
    if (hideOverlay) return const SizedBox.shrink();
    final title =
        '${widget.detail.drama.title} · 第 ${widget.detail.episodes[_index].number} 集${_plan?.local == true ? ' · 本地' : ''}${widget.detail.episodes[_index].vip ? ' · VIP 试看' : ''}${(_plan?.routeIndex ?? 0) > 0 ? ' · 线路 ${_plan!.routeIndex + 1}' : ''}';
    return _television
        ? TelevisionControls(
            player: _player,
            title: title,
            enabled: !_loading && _error == null,
            showOnPlaybackReady: _showControlsOnPlaybackReady,
            enhancement: _enhancementForUi,
            onTogglePlayback: _togglePlayback,
            onSeek: _seek,
            onPrevious: _index > 0 ? () => _play(_index - 1) : null,
            onNext: _index + 1 < widget.detail.episodes.length
                ? () => _play(_index + 1)
                : null,
            onEpisodes: () => _televisionEpisodes(context),
            onSettings: () => _televisionSettings(context),
            onBack: _back,
          )
        : AnimatedBuilder(
            // 电量 10 秒变一次：只重建控制层，不拖着整个播放页重建。
            animation: _battery,
            builder: (context, _) => PlayerControls(
              player: _player,
              interactions: _interactions,
              enabled: !_loading && _error == null,
              enhancement: _enhancementForUi,
              panelOpen: _panelOpen,
              fullscreen: _showFullscreen,
              showOnPlaybackReady: _showControlsOnPlaybackReady,
              title: title,
              onTogglePlayback: _togglePlayback,
              swipeEnabled: _mobile,
              landscapeChrome: _landscapeChrome,
              episodeSwipePriority:
                  _viewMode == PlaybackViewMode.portraitFullscreen,
              compact: !_showFullscreen,
              batteryLevel: _battery.reading?.level,
              statusExtra: _statusExtra(context),
              onFullscreen: _fullscreenSupported ? _rotate : null,
              forceLandscape: _landscapeChrome,
              onLockChanged: _setScreenLocked,
              onPortraitFullscreen: _mobile
                  ? () => _setViewMode(PlaybackViewMode.portraitFullscreen)
                  : null,
              onLandscapeFullscreen: _mobile
                  ? () => _setViewMode(PlaybackViewMode.landscapeFullscreen)
                  : null,
              onExitFullscreen: () => _setViewMode(PlaybackViewMode.inline),
              onBack: _back,
              onFocusSurface: _playerFocus.requestFocus,
              onSeek: _seekTo,
              onNext: _index + 1 < widget.detail.episodes.length
                  ? () => _play(_index + 1)
                  : null,
              hasNext: _index + 1 < widget.detail.episodes.length,
              onPrevious: _index > 0 ? () => _play(_index - 1) : null,
              hasPrevious: _index > 0,
              speed: _speed,
              qualityLabel: _qualityLabel,
              showQuality: true,
              showDanmaku: _plan?.danmakuId.isNotEmpty == true,
              danmakuEnabled: _danmakuEnabled,
              danmaku: _danmaku,
              onEpisodes: () => _openPanel(PlayerMenuSection.episodes),
              onSpeed: () => _openPanel(PlayerMenuSection.speed),
              onQuality: () => _openPanel(PlayerMenuSection.quality),
              routeLabel: _routeLabel,
              // 入口可用性按「线路数 ≥2」判定，而非 hasAlternative（后者语义是
              // 「当前不是最后一条」，处在最后一条时为 false → 线路按钮整个
              // 消失，用户再也切不回来；真果·鉴一集常带 20~30 条线，必现）。
              onRoute: _routesAvailable
                  ? (_television ? _switchRoute : _showRouteMenu)
                  : null,
              onDisplayOptions: _showDisplayOptions,
              skipMarksSet: !_skipMarks.isEmpty,
              skipMarks: _skipMarks,
              onDanmaku: _plan?.danmakuId.isNotEmpty == true
                  ? _toggleDanmaku
                  : null,
              onRetryDanmaku: _retryDanmakuFromControls,
              onPush: widget.mediaId == null ? _pushToDevice : null,
              onPictureInPicture: _canUsePictureInPicture
                  ? _enterPictureInPicture
                  : null,
            ),
          );
  }

  Widget _videoPane(BuildContext context, {bool hideControls = false}) {
    final videoTheme = _television
        ? televisionTheme(AppTheme.dark)
        : AppTheme.dark;
    final hideOverlayForPictureInPicture = _pictureInPictureVisible;
    final Widget controls = _controlsOverlay(
      hideOverlay: hideOverlayForPictureInPicture || hideControls,
    );
    final layeredControls = Stack(
      fit: StackFit.expand,
      children: [
        if (!hideOverlayForPictureInPicture)
          DanmakuOverlay(
            controller: _danmaku,
            aspectRatio: _aspectRatio,
            speed: _danmakuSpeed,
            // 竖屏沉浸时弹幕挪到画面上下两端，不压住中间正片。
            portrait: _viewMode == PlaybackViewMode.portraitFullscreen,
          ),
        controls,
        // 跳过倒计时胶囊：控制栏收起时也要看得见、点得着——
        // 它就是自动跳过前的反悔窗口，跟着控制栏消失就没意义了。
        if (!hideOverlayForPictureInPicture)
          ValueListenableBuilder<(SkipMarkAction, double)?>(
            valueListenable: _skipCountdown,
            builder: (context, countdown, _) {
              if (countdown == null) return const SizedBox.shrink();
              final (action, remaining) = countdown;
              return SkipCountdownChip(
                action: action,
                remaining: remaining,
                onSkip: () {
                  _cancelSkipCountdown(consume: false);
                  _executeSkipMark(action);
                },
                onCancel: () => _cancelSkipCountdown(consume: true),
              );
            },
          ),
      ],
    );
    return Theme(
      data: videoTheme,
      child: LayoutBuilder(
        builder: (context, constraints) {
          final ratio = MediaQuery.devicePixelRatioOf(context);
          final pixels = Size(
            constraints.maxWidth * ratio,
            constraints.maxHeight * ratio,
          );
          WidgetsBinding.instance.addPostFrameCallback((_) {
            if (mounted && !_closed) {
              _enhancement.setViewport(pixels, television: _television);
            }
          });
          return Stack(
            key: _videoPaneKey,
            fit: StackFit.expand,
            children: [
              // 竖屏全屏跟手切集时画面滑走，露出的区域保持纯黑，
              // 不把页面主题色或上一帧残影透出来。
              if (_viewMode == PlaybackViewMode.portraitFullscreen)
                const ColoredBox(color: Colors.black),
              // 跟手预览：滑向哪边就在露出区显示目标集（或「已经是最后一集」）。
              if (_viewMode == PlaybackViewMode.portraitFullscreen)
                ValueListenableBuilder<double>(
                  valueListenable: _interactions.episodeDrag,
                  builder: (context, drag, _) => _episodeDragPreview(drag),
                ),
              if (widget.videoBuilder != null)
                widget.videoBuilder!(layeredControls)
              else ...[
                // 画面与控件分成两层：比例档会把画面裁进固定形状的框，
                // 控件层跟着被裁就会只剩一小块可点区域。
                // 竖屏全屏竖滑切集：画面跟随手指上下位移，控件/HUD 留在原位；
                // ValueListenableBuilder 只重建 Transform，画面 widget 作为 child 复用。
                if (_viewMode == PlaybackViewMode.portraitFullscreen)
                  ValueListenableBuilder<double>(
                    valueListenable: _interactions.episodeDrag,
                    builder: (context, drag, child) => Transform.translate(
                      offset: Offset(0, -drag),
                      child: child,
                    ),
                    child: _videoLayer(),
                  )
                else
                  _videoLayer(),
                layeredControls,
              ],
              // 亮度遮罩模拟：手势亮度只调这层透明度，不修改系统亮度。
              // 手势期间逐帧变化，局部监听只重建这一层遮罩。
              if (!hideOverlayForPictureInPicture)
                ListenableBuilder(
                  listenable: _interactions,
                  builder: (context, _) {
                    if (_interactions.brightness >= 1 ||
                        _interactions.brightnessViaSystem) {
                      return const SizedBox.shrink();
                    }
                    return IgnorePointer(
                      child: ColoredBox(
                        color: Colors.black.withValues(
                          alpha: (1 - _interactions.brightness) * .72,
                        ),
                      ),
                    );
                  },
                ),
              // 切集加载遮罩：AnimatedSwitcher 淡入淡出，避免条件插入时
              // 瞬间出现/消失的硬切；遮罩深度用 AnimatedContainer 从浅
              // (.32，旧集定格可见) 平滑压到深 (.78，换源首帧前)，消除
              // 「先浅黑再全黑」的生硬停顿。
              if (!hideOverlayForPictureInPicture)
                AnimatedSwitcher(
                  duration: MotionDurations.base,
                  switchInCurve: MotionCurves.standard,
                  switchOutCurve: MotionCurves.standard,
                  transitionBuilder: (child, animation) =>
                      FadeTransition(opacity: animation, child: child),
                  child: _loading
                      ? IgnorePointer(
                          key: const ValueKey('player-loading-overlay'),
                          // 遮罩压在控制层之上：不忽略指针会吃掉整屏命中，
                          // 切集解析期间连返回/选集/再滑一次都点不到。
                          child: AnimatedContainer(
                            duration: MotionDurations.base,
                            curve: MotionCurves.standard,
                            // 解析新地址阶段（_swapping=false）画面还停在旧集
                            // 最后一帧，只垫浅遮罩；真正换源出首帧前才压黑。
                            color: Colors.black.withValues(
                              alpha: _swapping ? .78 : .32,
                            ),
                            child: Align(
                              // 进度反馈放画面中下部小胶囊：正中央留给旧集
                              // 定格画面，别让转圈+文案压住内容。
                              alignment: const Alignment(0, 0.72),
                              child: Container(
                                margin: const EdgeInsets.all(16),
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 14,
                                  vertical: 8,
                                ),
                                decoration: BoxDecoration(
                                  color: Colors.black.withValues(alpha: .55),
                                  borderRadius: BorderRadius.circular(20),
                                ),
                                child: Row(
                                  mainAxisSize: MainAxisSize.min,
                                  children: [
                                    const SizedBox(
                                      width: 14,
                                      height: 14,
                                      child: CircularProgressIndicator(
                                        strokeWidth: 2,
                                      ),
                                    ),
                                    const SizedBox(width: 10),
                                    Text(
                                      _loadingMessage,
                                      style: const TextStyle(
                                        color: Colors.white,
                                        fontSize: 13,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                            ),
                          ),
                        )
                      : const SizedBox.shrink(
                          key: ValueKey('player-loading-none'),
                        ),
                ),
              if (_error != null && !hideOverlayForPictureInPicture)
                ColoredBox(
                  color: Colors.black.withValues(alpha: .9),
                  child: StatusPanel(
                    title: '暂时无法播放',
                    message: _error!,
                    onRetry: () => _retry(),
                    action: _localFailure ? '重试本地播放' : '重试播放',
                    secondaryAction: _localFailure && widget.allowOnlineFallback
                        ? TextButton.icon(
                            onPressed: _switchOnline,
                            icon: AppIcon(AppIcons.cloud),
                            label: const Text('改为在线播放'),
                          )
                        : !_localFailure &&
                              !widget.localOnly &&
                              widget.repository.supportsSourceManagement
                        ? SourceDiagnosticsButton(
                            repository: widget.repository,
                            store: widget.store,
                            drama: widget.detail.drama,
                          )
                        : null,
                    // 这一集在当前源放不出来（死链/下架）时，按剧名在本
                    // 分组内换源找——同类其它源往往有同名片且可播。
                    extraActions: GroupSearchButton(
                      title: widget.detail.drama.title,
                      enabled: widget.store.sources.length > 1,
                    ),
                    icon: AppIcon(AppIcons.playDisabled),
                  ),
                ),
              // 移动端竖屏加载/出错时 PlayerControls 顶栏（_feedTopBar）因
              // enabled=false 不渲染，遮罩又盖住整个视频面，没有这个按钮
              // 就只能依赖系统返回手势。
              if (!_showFullscreen &&
                  _mobile &&
                  !hideOverlayForPictureInPicture &&
                  (_loading || _error != null))
                _overlayBackButton(),
              if ((_loading || _error != null) &&
                  !hideOverlayForPictureInPicture &&
                  _showFullscreen &&
                  !_television)
                SafeArea(
                  child: Align(
                    alignment: Alignment.topCenter,
                    child: Row(
                      children: [
                        IconButton(
                          tooltip: '退出全屏',
                          onPressed: _rotate,
                          icon: AppIcon(AppIcons.arrowBack),
                        ),
                        const Spacer(),
                        TextButton(
                          onPressed: () =>
                              _openPanel(PlayerMenuSection.episodes),
                          child: const Text('选集'),
                        ),
                      ],
                    ),
                  ),
                ),
              if (_saveWarning != null && !hideOverlayForPictureInPicture)
                Positioned(
                  top: 52,
                  left: 12,
                  right: 12,
                  child: SafeArea(
                    bottom: false,
                    child: Material(
                      color: const Color(0xE6322424),
                      borderRadius: BorderRadius.circular(8),
                      child: Padding(
                        padding: const EdgeInsets.all(8),
                        child: Wrap(
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            Text(
                              _saveWarning!,
                              style: const TextStyle(fontSize: 12),
                            ),
                            TextButton(
                              onPressed: _saveProgress,
                              child: const Text('重试保存'),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              if (!hideOverlayForPictureInPicture)
                ListenableBuilder(
                  listenable: _interactions,
                  builder: (context, _) {
                    if (_advanceSeconds <= 0 &&
                        _interactions.hudState.type == SwipeAction.none) {
                      return const SizedBox.shrink();
                    }
                    return _buildGestureHud();
                  },
                ),
              // 首次播放手势引导：盖在手势 HUD 之上，画中画时隐藏。
              if (_gestureHintVisible && !hideOverlayForPictureInPicture)
                _buildGestureHint(),
              // 全剧播完的终点卡盖在最上层，给重播/返回两个明确出口。
              if (_finishedAll && !hideOverlayForPictureInPicture)
                _buildFinishedAllCard(),
            ],
          );
        },
      ),
    );
  }

  /// 连播倒计时提示：显示下一集标题与剩余秒数，点击可取消
  Widget _buildAdvanceCountdown() {
    final episodes = widget.detail.episodes;
    final next = _index + 1;
    final title = next < episodes.length
        ? '即将播放第 ${episodes[next].number} 集'
        : '即将播放下一集';
    return Center(
      child: GestureDetector(
        key: const ValueKey('player-advance-countdown'),
        onTap: _cancelAdvanceCountdown,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 14),
          decoration: BoxDecoration(
            color: Colors.black.withValues(alpha: .62),
            borderRadius: BorderRadius.circular(18),
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                title,
                style: const TextStyle(color: Colors.white, fontSize: 15),
              ),
              const SizedBox(height: 6),
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    '$_advanceSeconds',
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 26,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                  const SizedBox(width: 6),
                  const Text(
                    '秒后自动播放 · 点此取消',
                    style: TextStyle(color: Colors.white70, fontSize: 12),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// 点按关闭手势引导：取消 5 秒兜底计时器并立即隐藏。
  void _dismissGestureHint() {
    _gestureHintTimer?.cancel();
    if (mounted && _gestureHintVisible) {
      setState(() => _gestureHintVisible = false);
    }
  }

  /// 首次播放手势引导卡：底部居中小胶囊，点按关闭。
  /// 常驻浮层不参与动画，避免测试环境 pumpAndSettle 收敛问题。
  Widget _buildGestureHint() {
    return Align(
      alignment: Alignment.bottomCenter,
      child: SafeArea(
        minimum: const EdgeInsets.only(bottom: 64),
        child: GestureDetector(
          key: const ValueKey('player-gesture-hint'),
          onTap: _dismissGestureHint,
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 9),
            decoration: BoxDecoration(
              color: Colors.black.withValues(alpha: .62),
              borderRadius: BorderRadius.circular(18),
            ),
            child: const Text(
              '双击画面快进/后退 · 长按倍速 · 上滑锁定',
              style: TextStyle(color: Colors.white, fontSize: 12),
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildGestureHud() {
    final hud = _interactions.hudState;
    if (_advanceSeconds > 0) return _buildAdvanceCountdown();
    switch (hud.type) {
      case SwipeAction.brightness:
      case SwipeAction.volume:
        final valuePct = (hud.value * 100).round().clamp(0, 100);
        final icon = hud.type == SwipeAction.brightness
            ? AppIcons.lightMode
            : valuePct == 0
            ? AppIcons.volumeOff
            : AppIcons.volumeUp;
        return _topGestureHud(
          leading: icon,
          text: '$valuePct%',
          ratio: valuePct / 100,
        );
      case SwipeAction.seek:
        final pos = hud.position ?? Duration.zero;
        final total = _player.state.duration;
        final forward = pos >= _player.state.position;
        final icon = forward ? AppIcons.fastForward : AppIcons.fastRewind;
        return _topGestureHud(
          leading: icon,
          text: total > Duration.zero
              ? '${formatPosition(pos.inMilliseconds / 1000)} / '
                    '${formatPosition(total.inMilliseconds / 1000)}'
              : formatPosition(pos.inMilliseconds / 1000),
          ratio: hud.value.clamp(0.0, 1.0),
        );
      case SwipeAction.episode:
        final forward = hud.value > 0;
        final icon = forward ? AppIcons.skipNext : AppIcons.skipPrevious;
        return _topGestureHud(
          leading: icon,
          text: hud.label ?? (forward ? '下一集' : '上一集'),
          ratio: 1,
          showBar: false,
        );
      case SwipeAction.none:
        return const SizedBox.shrink();
    }
  }

  /// 手势提示：只有顶部那一条「图标 + 细填充条 + 数字」。
  /// 旧版左中还杵着一颗主色大圆图标，用户明确不要（挡画面又抢注意力）。
  Widget _topGestureHud({
    required String leading,
    required String text,
    required double ratio,
    bool showBar = true,
  }) {
    final primary = Theme.of(context).colorScheme.primary;
    return IgnorePointer(
      child: Stack(
        children: [
          SafeArea(
            bottom: false,
            child: Padding(
              padding: const EdgeInsets.only(top: 18),
              child: Align(
                alignment: Alignment.topCenter,
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 12,
                    vertical: 8,
                  ),
                  decoration: BoxDecoration(
                    color: Colors.black.withValues(alpha: .42),
                    borderRadius: BorderRadius.circular(10),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      AppIcon(leading, size: 18, color: Colors.white),
                      if (showBar) ...[
                        const SizedBox(width: 10),
                        // 条宽 200 是理想值，窄屏让位给文字（否则整行溢出）。
                        Flexible(
                          child: ConstrainedBox(
                            constraints: const BoxConstraints(maxWidth: 200),
                            child: SizedBox(
                              height: 4,
                              child: ClipRRect(
                                borderRadius: BorderRadius.circular(2),
                                child: Stack(
                                  fit: StackFit.expand,
                                  children: [
                                    ColoredBox(
                                      color: Colors.white.withValues(alpha: .3),
                                    ),
                                    Align(
                                      alignment: Alignment.centerLeft,
                                      child: FractionallySizedBox(
                                        widthFactor: ratio.clamp(0.0, 1.0),
                                        child: ColoredBox(color: primary),
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                            ),
                          ),
                        ),
                      ],
                      const SizedBox(width: 10),
                      Flexible(
                        child: Text(
                          text,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: Colors.white,
                            fontSize: 12.5,
                            fontFeatures: [FontFeature.tabularFigures()],
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _overlayBackButton() {
    return Align(
      alignment: Alignment.topLeft,
      child: Padding(
        padding: const EdgeInsets.only(left: 4, top: 8),
        child: IconButton(
          tooltip: '返回',
          onPressed: _back,
          icon: AppIcon(AppIcons.arrowBack),
        ),
      ),
    );
  }

  Widget _mobilePlaybackPanel() {
    final colors = Theme.of(context).colorScheme;
    return ColoredBox(
      color: Theme.of(context).scaffoldBackgroundColor,
      child: SafeArea(
        top: false,
        child: Column(
          children: [
            _mobileTabs(colors),
            Expanded(
              child: Padding(
                padding: const EdgeInsets.fromLTRB(8, 6, 8, 8),
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(8),
                  child: _mobileTab == 0
                      ? _mobileCombined()
                      : _mobileDownload(),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _mobileTabs(ColorScheme colors) => Padding(
    padding: const EdgeInsets.fromLTRB(8, 2, 8, 0),
    child: SizedBox(
      height: 42,
      child: Row(
        children: [_mobileTabButton(0, '简介'), _mobileTabButton(1, '下载')],
      ),
    ),
  );

  Widget _mobileTabButton(int value, String label) {
    final selected = _mobileTab == value;
    final colors = Theme.of(context).colorScheme;
    return Expanded(
      child: InkWell(
        onTap: () => setState(() => _mobileTab = value),
        child: AnimatedContainer(
          duration: MotionDurations.micro,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            border: Border(
              bottom: BorderSide(
                color: selected ? colors.primary : Colors.transparent,
                width: 2,
              ),
            ),
          ),
          child: Text(
            label,
            style: TextStyle(
              color: selected ? colors.onSurface : colors.onSurfaceVariant,
              fontSize: 13,
              fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
            ),
          ),
        ),
      ),
    );
  }

  void _openRelated(String label) => openRelatedCatalog(
    context,
    repository: widget.repository,
    store: widget.store,
    drama: widget.detail.drama,
    label: label,
  );

  /// 简介页「更新至 N 集」直达选集弹窗：半屏合并页底部嵌的是 240 高小窗，
  /// 这里另开底部弹窗给完整网格，点选即切集。
  Future<void> _showEpisodePickerDialog() async {
    if (_closed) return;
    if (widget.detail.episodes.isEmpty) {
      _notice('暂无可选集数');
      return;
    }
    _cancelAdvanceCountdown();
    final picked = await showGeneralDialog<int>(
      context: context,
      barrierDismissible: true,
      barrierLabel: '选集',
      barrierColor: Colors.black.withValues(alpha: 0.45),
      // HUD 弹层弹簧（ζ=0.86 / response 0.28s）：时长给足一个自然周期。
      transitionDuration: MotionDurations.panel,
      transitionBuilder: (dialogContext, animation, _, child) {
        // HUD 弹层弹簧 + 中断续传：选集中途关闭时携带当前速度折返。
        return SpringTransition(
          animation: animation,
          duration: MotionDurations.panel,
          builder: (context, progress) => SlideTransition(
            position: Tween<Offset>(
              begin: const Offset(0, 0.25),
              end: Offset.zero,
            ).animate(progress),
            child: FadeTransition(opacity: progress, child: child),
          ),
        );
      },
      pageBuilder: (dialogContext, animation, secondaryAnimation) {
        final colors = Theme.of(dialogContext).colorScheme;
        final size = MediaQuery.sizeOf(dialogContext);
        final width = (size.width - 24).clamp(280.0, 560.0);
        final height = (size.height * 0.55).clamp(220.0, 340.0);
        return Align(
          alignment: Alignment.bottomCenter,
          child: Padding(
            padding: const EdgeInsets.only(bottom: 16),
            child: Material(
              color: colors.surface,
              borderRadius: BorderRadius.circular(12),
              clipBehavior: Clip.antiAlias,
              elevation: 8,
              child: Container(
                width: width,
                height: height,
                padding: const EdgeInsets.fromLTRB(12, 10, 12, 12),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        Expanded(
                          child: Text(
                            '选集 · 共 ${widget.detail.episodes.length} 集',
                            style: TextStyle(
                              color: colors.onSurface,
                              fontSize: 15,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ),
                        IconButton(
                          tooltip: '关闭',
                          visualDensity: VisualDensity.compact,
                          onPressed: () => Navigator.pop(dialogContext),
                          icon: Icon(
                            Icons.close,
                            size: 20,
                            color: colors.onSurfaceVariant,
                          ),
                        ),
                      ],
                    ),
                    Expanded(
                      child: PlayerEpisodeGrid(
                        episodes: widget.detail.episodes,
                        currentIndex: _index,
                        keyPrefix: 'synopsis-episode',
                        onSelected: (index) =>
                            Navigator.pop(dialogContext, index),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
    if (picked != null && mounted && !_closed && picked != _index) {
      await _play(picked);
    }
  }

  /// 合并 Tab「简介」：上部简介信息流，底部嵌入选集连续网格，一页直出。
  Widget _mobileCombined() {
    final colors = Theme.of(context).colorScheme;
    return ColoredBox(
      color: colors.surface,
      child: ListView(
        // 供回归测试把合并页滚到选集区（dragUntilVisible 的滚动宿主）。
        key: const ValueKey('mobile-combined-list'),
        padding: const EdgeInsets.all(12),
        children: [
          ..._mobileSynopsisChildren(),
          const SizedBox(height: 12),
          // 选集连续网格内部自滚动（compact 模式），固定高度容器不影响
          // 当前集定位；嵌套滚动内层优先吃手势，符合分区块预期。
          SizedBox(
            height: 240,
            child: ClipRRect(
              borderRadius: BorderRadius.circular(8),
              child: _episodePanel(compact: true),
            ),
          ),
        ],
      ),
    );
  }

  List<Widget> _mobileSynopsisChildren() {
    final drama = widget.detail.drama;
    final colors = Theme.of(context).colorScheme;
    final sourceName = SourceSite.byId(drama.source)?.name ?? '未知源';
    final metaStyle = TextStyle(color: colors.onSurfaceVariant);
    final body = drama.description.trim().isEmpty ? '暂无简介' : drama.description;
    return [
      Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 82,
            height: 123,
            child: DramaCover(drama: drama, repository: widget.repository),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  drama.title,
                  style: Theme.of(context).textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 6),
                // 站源名与分类可点：跳该站源相关结果页（同详情页简介区）。
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    MetaLink(
                      label: sourceName,
                      tooltip: '查看$sourceName的全部作品',
                      onTap: () => openSourceCatalog(
                        context,
                        repository: widget.repository,
                        store: widget.store,
                        drama: drama,
                        sourceName: sourceName,
                      ),
                    ),
                    if (drama.episodes > 0) ...[
                      Text(' · ', style: metaStyle),
                      MetaLink(
                        label: drama.episodeLabel,
                        tooltip: '打开选集',
                        onTap: _showEpisodePickerDialog,
                      ),
                    ],
                    if (drama.releaseStatus.isNotEmpty &&
                        drama.releaseStatus != 'unknown') ...[
                      Text(' · ', style: metaStyle),
                      Text(drama.releaseLabel, style: metaStyle),
                    ],
                    if (drama.category.isNotEmpty) ...[
                      Text(' · ', style: metaStyle),
                      MetaLink(
                        label: drama.category,
                        tooltip: '查看同类${drama.category}',
                        onTap: () => _openRelated(drama.category),
                      ),
                    ],
                  ],
                ),
                if (drama.onlineDate.isNotEmpty ||
                    drama.heat.isNotEmpty ||
                    drama.views.isNotEmpty) ...[
                  const SizedBox(height: 8),
                  Text(
                    [
                      if (drama.onlineDate.isNotEmpty) '${drama.onlineDate} 上线',
                      if (drama.heat.isNotEmpty) '热度 ${drama.heat}',
                      if (drama.views.isNotEmpty) '播放 ${drama.views}',
                    ].join(' · '),
                    style: TextStyle(color: colors.onSurfaceVariant),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
      const SizedBox(height: 10),
      _mobileFollowControl(drama),
      if (drama.tags.isNotEmpty) ...[
        const SizedBox(height: 10),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            // Chip 本体不可点（构造没有 onPressed），可点的这一档用
            // ActionChip：同样是紧凑胶囊，自带 Material 水波纹与 tooltip。
            for (final tag in drama.tags.take(12))
              ActionChip(
                label: Text(tag),
                visualDensity: VisualDensity.compact,
                tooltip: '查看「$tag」相关内容',
                onPressed: () => _openRelated(tag),
              ),
          ],
        ),
      ],
      const SizedBox(height: 12),
      Text(body, style: const TextStyle(height: 1.55)),
      if (widget.detail.warning.isNotEmpty) ...[
        const SizedBox(height: 12),
        Text(widget.detail.warning, style: TextStyle(color: colors.error)),
      ],
      RelatedDramaRail(
        repository: widget.repository,
        store: widget.store,
        drama: drama,
        onOpen: _openRelatedDrama,
      ),
    ];
  }

  /// 点推荐卡：推那部剧自己的简介页。
  Future<void> _openRelatedDrama(Drama next) async {
    await Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => DetailScreen(
          drama: next,
          repository: widget.repository,
          store: widget.store,
        ),
      ),
    );
  }

  Widget _mobileFollowControl(Drama drama) {
    final state = widget.store.following(drama.id);
    return PopupMenuButton<String>(
      key: const ValueKey('player-follow-status'),
      tooltip: '追剧与观看状态',
      onSelected: (value) async {
        if (_profileEpoch != widget.store.profileEpoch) return;
        if (value == 'remove') {
          await saveUserChange(
            context,
            () => widget.store.toggleFavorite(drama),
          );
        } else {
          final status = FollowStatus.values.firstWhere(
            (status) => status.name == value,
          );
          await saveUserChange(
            context,
            () => widget.store.setFollowStatus(drama, status),
          );
        }
        if (mounted && !_closed) setState(() {});
      },
      itemBuilder: (_) => [
        for (final status in FollowStatus.values)
          CheckedPopupMenuItem(
            value: status.name,
            checked: state?.status == status,
            child: Text(status.label),
          ),
        if (state != null)
          const PopupMenuItem(value: 'remove', child: Text('取消追剧')),
      ],
      child: Container(
        constraints: const BoxConstraints(minHeight: 36),
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
        decoration: BoxDecoration(
          color: state == null
              ? Theme.of(context).colorScheme.surfaceContainerHighest
              : Theme.of(context).colorScheme.secondaryContainer,
          borderRadius: BorderRadius.circular(10),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            state == null
                ? AppIcon(AppIcons.bookmarkAdd, size: 18)
                : AppIcon(AppIcons.bookmark, filled: true, size: 18),
            const SizedBox(width: 6),
            Text(state?.label ?? '加入追剧'),
            const SizedBox(width: 2),
            AppIcon(AppIcons.expandMore, size: 16),
          ],
        ),
      ),
    );
  }

  Widget _mobileDownload() {
    final colors = Theme.of(context).colorScheme;
    if (!widget.repository.supportsDownloads || !widget.store.canDownload) {
      return ColoredBox(
        color: colors.surface,
        child: const StatusPanel(
          title: '下载不可用',
          message: '当前用户或当前环境未开放本地下载。',
          icon: AppIcon(AppIcons.download),
        ),
      );
    }
    return DownloadPicker(
      detail: widget.detail,
      preferences: widget.store.downloadPreferences,
      embedded: true,
      onSubmit: _submitDownloadSelection,
    );
  }

  Widget _episodePanel({bool compact = false}) => ColoredBox(
    color: Theme.of(context).colorScheme.surface,
    child: PlayerEpisodeGrid(
      episodes: widget.detail.episodes,
      currentIndex: _index,
      compact: compact,
      title: compact ? '剧集' : '选集',
      // 剧集完结状态：releaseStatus 已知时标题带「已完结 / 连载中」。
      note:
          widget.detail.drama.releaseStatus.isNotEmpty &&
              widget.detail.drama.releaseStatus != 'unknown'
          ? widget.detail.drama.releaseLabel
          : '',
      onSelected: (index) => _play(index),
    ),
  );
}

/// 竖屏全屏的「底部推挤选集」布局：视频收缩到顶部小窗，选集从底部滑入。
///
/// 收起时先播完滑出动画再把面板从树上摘掉：这样退出过程不突兀，
/// 面板也不会在收起后继续占着命中测试。
class _PortraitEpisodePushLayout extends StatefulWidget {
  const _PortraitEpisodePushLayout({
    required this.open,
    required this.video,
    required this.panel,
  });

  /// 面板是否展开。
  final bool open;

  /// 视频层（全屏铺满 → 顶部小窗）。
  final Widget video;

  /// 选集面板内容。
  final Widget panel;

  @override
  State<_PortraitEpisodePushLayout> createState() =>
      _PortraitEpisodePushLayoutState();
}

class _PortraitEpisodePushLayoutState extends State<_PortraitEpisodePushLayout>
    with SingleTickerProviderStateMixin {
  /// 推入/收起走播放器转场弹簧（ζ=0.92，对齐 Marco
  /// springPlayerTransition）：无界控制器 + SpringSimulation，中断续跳
  /// 携带当前速度；过冲让视频小窗和面板「到位还弹一下」。
  late final AnimationController _controller = AnimationController.unbounded(
    vsync: this,
  );

  /// 面板是否还挂在树上：收起动画播完才摘掉。
  bool _panelMounted = false;

  /// 弹簧过渡到目标进度；测试环境直跳（返回 null，无完成信号）。
  TickerFuture? _animateTo(double target) {
    _controller.stop();
    if (Motion.inTest) {
      _controller.value = target;
      return null;
    }
    return _controller.animateWith(
      SpringSimulation(
        kPlayerTransitionSpring,
        _controller.value,
        target,
        _controller.velocity,
      ),
    );
  }

  @override
  void initState() {
    super.initState();
    _panelMounted = widget.open;
    _controller.value = widget.open ? 1 : 0;
  }

  @override
  void didUpdateWidget(covariant _PortraitEpisodePushLayout oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.open == oldWidget.open) return;
    if (widget.open) {
      setState(() => _panelMounted = true);
      _animateTo(1);
    } else {
      final done = _animateTo(0);
      if (done != null) {
        done.whenComplete(() {
          if (mounted) setState(() => _panelMounted = false);
        });
      } else {
        // 测试环境直跳：没有动画尾巴，直接摘面板。
        setState(() => _panelMounted = false);
      }
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final size = MediaQuery.sizeOf(context);
    final sheetHeight = size.height * .66;
    return Stack(
      fit: StackFit.expand,
      children: [
        // 视频：全屏 ↔ 顶部小窗，与面板同步推挤。
        AnimatedBuilder(
          animation: _controller,
          builder: (context, child) {
            final t = _controller.value;
            return Positioned(
              top: 0,
              left: 0,
              right: 0,
              height: size.height - sheetHeight * t,
              child: KeyedSubtree(
                key: const ValueKey('player-push-video'),
                child: widget.video,
              ),
            );
          },
        ),
        if (_panelMounted)
          Positioned(
            left: 0,
            right: 0,
            bottom: 0,
            height: sheetHeight,
            child: SlideTransition(
              position: Tween<Offset>(
                begin: const Offset(0, 1),
                end: Offset.zero,
              ).animate(_controller),
              child: widget.panel,
            ),
          ),
      ],
    );
  }
}
