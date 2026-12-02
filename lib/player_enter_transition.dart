import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';

import 'motion_tokens.dart';

/// 详情→播放器「影院门户」转场。
///
/// 设计借鉴 Marco Movie `PlayerEnterTransition`（GPL-3.0，仅参考数值与视觉
/// 设计，实现为自有代码）：
/// - 完整档：GLSL 着色器门户（进 420ms / 出 300ms），海报从原位飞向 16:9
///   门户矩形，背景页透视后缩 + 暗角渐黑，进度 0.68→1.0 溶解露出播放画面；
/// - 三档自动降级：系统减动效 → 150ms 线性交叉淡化（scale 恒 1.0）；
///   着色器加载失败 / 截图缺失 / 截图超预算 → 220ms 缩放淡化（0.96→1.0，
///   进减速出加速）；Windows 快速档 185ms（桌面窗口切换本就轻量）。
/// - 性能护栏：详情页截图预算 16ms（[MotionTokens.hudTransitionCaptureBudgetMs]），
///   超预算本会话永久降级快速档；截图最长边 ≤1280px；海报解码 ≤720px / 50ms
///   超时；GPU 纹理所有权归快照对象，幂等 [PlayerEnterSnapshot.dispose]。
///
/// 测试约定：`Motion.inTest` 时不加载着色器、不截图，直接按减动效档跳转，
/// 保证 pumpAndSettle 收敛（与全项目惯例同源）。
enum PlayerEnterMode {
  /// 完整档：Cinema Portal GLSL 着色器转场（进 420ms / 出 300ms）。
  shaderPortal,

  /// 降级一：系统减动效。跳过截图与着色器，150ms 线性交叉淡化（scale 恒 1）。
  reducedCrossFade,

  /// 降级二/三：着色器加载失败、截图超预算、缺截图或 Windows 快速档。
  /// 220ms（Windows 快速档 185ms）0.96→1.0 缩放 + 减速淡化。
  scaleFadeFallback,
}

/// 播放器路由：转场动画由 [PlayerEnterTransition] 接管。
///
/// 绕过主题级页面转场（FadeScalePageTransitionsBuilder），避免门户完整档下
/// 页面本体再叠一层淡化；降级档的淡化/缩放由 [PlayerEnterTransition] 内部
/// 动画承担，观感与主题档一致。
class PlayerEnterRoute<T> extends MaterialPageRoute<T> {
  PlayerEnterRoute({required super.builder, super.settings});

  @override
  Widget buildTransitions(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) => child;
}

/// 转场前捕获的快照包：详情页背景截图 + 海报纹理 + 海报源矩形。
///
/// 拥有的 [ui.Image] GPU 纹理由本对象负责释放，[dispose] 幂等可重复调用。
class PlayerEnterSnapshot {
  ui.Image? _backdropImage;
  ui.Image? _posterImage;
  final bool ownsBackdrop;
  final bool ownsPoster;
  final Rect posterOriginLogical;
  final double posterRadiusLogical;
  final double posterAspect;
  final Duration captureDuration;
  final bool exceededBudget;
  bool _disposed = false;

  PlayerEnterSnapshot({
    ui.Image? backdropImage,
    ui.Image? posterImage,
    this.ownsBackdrop = true,
    this.ownsPoster = false,
    this.posterOriginLogical = Rect.zero,
    this.posterRadiusLogical = 12.0,
    double? posterAspect,
    this.captureDuration = Duration.zero,
    this.exceededBudget = false,
  }) : // 私有字段无法用命名初始化形参（Dart 不允许私有命名参数），此处显式赋值。
       // ignore: prefer_initializing_formals
       _backdropImage = backdropImage,
       _posterImage = posterImage,
       posterAspect = _resolvePosterAspect(posterImage, posterAspect);

  static double _resolvePosterAspect(ui.Image? poster, double? explicit) {
    if (explicit != null && explicit.isFinite && explicit > 0.01) {
      return explicit;
    }
    if (poster != null && poster.height > 0) {
      return poster.width / math.max(poster.height, 1);
    }
    // 缺省按 2:3 海报比例兜底。
    return 2.0 / 3.0;
  }

  ui.Image? get backdropImage => _disposed ? null : _backdropImage;
  ui.Image? get posterImage => _disposed ? null : _posterImage;
  bool get hasBackdrop => !_disposed && _backdropImage != null;
  bool get hasPoster => !_disposed && _posterImage != null;
  bool get isDisposed => _disposed;

  /// 释放拥有的 GPU 纹理。可安全重复调用。
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    final backdrop = _backdropImage;
    final poster = _posterImage;
    _backdropImage = null;
    _posterImage = null;
    try {
      if (ownsBackdrop && backdrop != null) {
        backdrop.dispose();
      }
    } finally {
      if (ownsPoster && poster != null) {
        poster.dispose();
      }
    }
  }
}

/// 与 `shaders/player_enter.frag` 严格对应的 15 浮点 uniform 载荷。
///
/// 所有坐标一律为 CustomPainter 逻辑像素（lp），绝不预乘 devicePixelRatio。
@immutable
class PlayerEnterShaderUniforms {
  final List<double> floats;

  const PlayerEnterShaderUniforms._(this.floats);

  factory PlayerEnterShaderUniforms.fromLayout({
    required Size viewportLogical,
    required double progress,
    required Rect posterOriginLogical,
    required EdgeInsets safePaddingLogical,
    required double posterRadiusLogical,
    required bool posterAvailable,
    required double posterAspect,
  }) {
    final p = progress.clamp(0.0, 1.0);
    // 透视倾斜量随进度呈半正弦起伏：中段最大、首尾归零。
    final recedeTilt = 0.10 * math.sin(math.pi * p);
    final safeAspect = (posterAspect.isFinite && posterAspect > 0.0001)
        ? posterAspect
        : (2.0 / 3.0);
    final bool hasValidPortal =
        posterAvailable &&
        posterOriginLogical.width >= 1.0 &&
        posterOriginLogical.height >= 1.0;
    final Rect effectiveOrigin = hasValidPortal
        ? posterOriginLogical
        : Rect.zero;
    final double effectiveRadius = hasValidPortal ? posterRadiusLogical : 0.0;
    return PlayerEnterShaderUniforms._(<double>[
      math.max(viewportLogical.width, 1.0), // 0: uViewport.x (lp)
      math.max(viewportLogical.height, 1.0), // 1: uViewport.y (lp)
      p, // 2: uProgress
      recedeTilt, // 3: uRecedeTilt
      effectiveOrigin.left, // 4: uPosterOrigin.x (lp)
      effectiveOrigin.top, // 5: uPosterOrigin.y (lp)
      math.max(effectiveOrigin.width, 0.0), // 6: uPosterOrigin.z (lp)
      math.max(effectiveOrigin.height, 0.0), // 7: uPosterOrigin.w (lp)
      math.max(safePaddingLogical.left, 0.0), // 8: uSafePadding.x (lp)
      math.max(safePaddingLogical.top, 0.0), // 9: uSafePadding.y (lp)
      math.max(safePaddingLogical.right, 0.0), // 10: uSafePadding.z (lp)
      math.max(safePaddingLogical.bottom, 0.0), // 11: uSafePadding.w (lp)
      math.max(effectiveRadius, 0.0), // 12: uPosterRadius (lp)
      hasValidPortal ? 1.0 : 0.0, // 13: uPosterAvailable
      safeAspect, // 14: uPosterAspect
    ]);
  }

  void applyTo(ui.FragmentShader shader) {
    for (int i = 0; i < floats.length; i++) {
      shader.setFloat(i, floats[i]);
    }
  }
}

/// 着色器加载器类型（可注入替身做单测）。
typedef FragmentProgramLoader =
    Future<ui.FragmentProgram?> Function(String assetKey);

/// 「影院门户」转场协调器：着色器缓存、截图预算闸门与三档自动降级引擎。
class PlayerEnterTransition extends StatefulWidget {
  static const String shaderAssetPath = 'shaders/player_enter.frag';
  static const int defaultMaxCaptureEdgePx = 1280;

  static ui.FragmentProgram? _cachedProgram;
  static Future<ui.FragmentProgram?>? _loadingProgram;
  static bool _shaderLoadFailed = false;
  static bool _preferFastTransition = false;
  static ui.Image? _transparentPlaceholder;

  /// 仅供测试注入着色器加载器。
  static FragmentProgramLoader? debugProgramLoaderOverride;

  /// 截图超 16ms 预算后置位的会话闩锁：本会话后续转场一律走快速档。
  static bool get preferFastTransition => _preferFastTransition;

  static bool get shaderLoadFailed => _shaderLoadFailed;

  static ui.FragmentProgram? get cachedProgram => _cachedProgram;

  /// 预热 `shaders/player_enter.frag`。加载失败时置位 [_shaderLoadFailed]，
  /// 后续转场自动走缩放淡化档，不再重试。
  static Future<ui.FragmentProgram?> prewarmShader() {
    if (Motion.inTest) {
      return Future<ui.FragmentProgram?>.value(null);
    }
    if (_cachedProgram != null) {
      return Future<ui.FragmentProgram?>.value(_cachedProgram);
    }
    if (_shaderLoadFailed) {
      return Future<ui.FragmentProgram?>.value(null);
    }
    final existing = _loadingProgram;
    if (existing != null) return existing;

    final loader = debugProgramLoaderOverride ?? _defaultLoader;
    final future = () async {
      try {
        final program = await loader(shaderAssetPath);
        _cachedProgram = program;
        _shaderLoadFailed = program == null;
        return program;
      } catch (_) {
        _cachedProgram = null;
        _shaderLoadFailed = true;
        return null;
      } finally {
        _loadingProgram = null;
      }
    }();
    _loadingProgram = future;
    return future;
  }

  static Future<ui.FragmentProgram?> _defaultLoader(String assetKey) {
    return ui.FragmentProgram.fromAsset(assetKey);
  }

  /// 计算有界 pixelRatio：截图最长边不超过 [maxEdgePx]。
  static double computeCapturePixelRatio({
    required Size logicalSize,
    required double devicePixelRatio,
    int maxEdgePx = defaultMaxCaptureEdgePx,
  }) {
    final safeDpr = devicePixelRatio.isFinite && devicePixelRatio > 0.0
        ? devicePixelRatio
        : 1.0;
    final longestLogical = math.max(logicalSize.width, logicalSize.height);
    if (!longestLogical.isFinite || longestLogical <= 0) {
      return math.min(safeDpr, 1.0);
    }
    final maxAllowedRatio = maxEdgePx / longestLogical;
    return math.min(safeDpr, maxAllowedRatio).clamp(0.25, safeDpr);
  }

  /// 同步克隆 [key] 子树内正在绘制的 [RenderImage] 已解码图像
  /// （零解码延迟、零网络）。调用方拥有返回句柄，每条退出路径必须 dispose。
  static ui.Image? cloneRenderedImage(GlobalKey? key) {
    if (Motion.inTest || key == null) return null;
    final root = key.currentContext?.findRenderObject();
    if (root == null) return null;
    ui.Image? cloned;
    void visit(RenderObject node) {
      if (cloned != null) return;
      if (node is RenderImage) {
        final img = node.image;
        if (img != null && img.width > 0 && img.height > 0) {
          try {
            cloned = img.clone();
            return;
          } catch (_) {
            // 绘制中的图像恰好被释放：继续遍历兜底。
          }
        }
      }
      node.visitChildren(visit);
    }

    visit(root);
    return cloned;
  }

  /// 按预算限时捕获详情页背景截图（[Stopwatch] 计时）。
  ///
  /// - 减动效 / 测试环境 / 已降级快速档时立即跳过；
  /// - 超过 [budgetMs] 预算：置位会话快速档闩锁，并在 finally 中释放本次
  ///   截图与海报纹理（不留给转场使用）；
  /// - [routeGateWrapper] 允许外层包一层转场闸门（如占位符切换）。
  static Future<PlayerEnterSnapshot> captureBackdrop({
    RenderRepaintBoundary? boundary,
    Future<ui.Image?> Function(double pixelRatio)? customCapturer,
    Size? logicalSize,
    double devicePixelRatio = 1.0,
    Rect posterOriginLogical = Rect.zero,
    double posterRadiusLogical = 12.0,
    ui.Image? posterImage,
    bool ownsPoster = false,
    double? posterAspect,
    bool reduceMotion = false,
    bool useFastWindowsMode = false,
    int maxEdgePx = defaultMaxCaptureEdgePx,
    int budgetMs = MotionDurations.hudTransitionCaptureBudgetMs,
  }) async {
    ui.Image? captured;
    bool backdropOwnershipTransferred = false;
    bool posterOwnershipTransferred = false;
    Duration measuredCapture = Duration.zero;
    try {
      if (reduceMotion ||
          Motion.inTest ||
          _preferFastTransition ||
          useFastWindowsMode ||
          _shaderLoadFailed) {
        return PlayerEnterSnapshot(
          posterOriginLogical: posterOriginLogical,
          posterRadiusLogical: posterRadiusLogical,
          posterAspect: posterAspect,
          exceededBudget: _preferFastTransition,
        );
      }

      final targetSize =
          logicalSize ??
          (boundary != null && boundary.hasSize ? boundary.size : Size.zero);
      final pixelRatio = computeCapturePixelRatio(
        logicalSize: targetSize,
        devicePixelRatio: devicePixelRatio,
        maxEdgePx: maxEdgePx,
      );

      final capturer =
          customCapturer ??
          (boundary != null
              ? (double ratio) => boundary.toImage(pixelRatio: ratio)
              : null);
      if (capturer == null) {
        return PlayerEnterSnapshot(
          posterOriginLogical: posterOriginLogical,
          posterRadiusLogical: posterRadiusLogical,
          posterAspect: posterAspect,
        );
      }

      final sw = Stopwatch()..start();
      captured = await capturer(pixelRatio);
      sw.stop();
      measuredCapture = sw.elapsed;

      final exceeded = measuredCapture.inMicroseconds > budgetMs * 1000;
      if (exceeded) {
        _preferFastTransition = true;
        return PlayerEnterSnapshot(
          posterOriginLogical: posterOriginLogical,
          posterRadiusLogical: posterRadiusLogical,
          posterAspect: posterAspect,
          captureDuration: measuredCapture,
          exceededBudget: true,
        );
      }
      if (captured == null) {
        return PlayerEnterSnapshot(
          posterOriginLogical: posterOriginLogical,
          posterRadiusLogical: posterRadiusLogical,
          posterAspect: posterAspect,
          captureDuration: measuredCapture,
        );
      }
      final snapshot = PlayerEnterSnapshot(
        backdropImage: captured,
        posterImage: posterImage,
        ownsBackdrop: true,
        ownsPoster: ownsPoster,
        posterOriginLogical: posterOriginLogical,
        posterRadiusLogical: posterRadiusLogical,
        posterAspect: posterAspect,
        captureDuration: measuredCapture,
        exceededBudget: false,
      );
      backdropOwnershipTransferred = true;
      posterOwnershipTransferred = true;
      return snapshot;
    } catch (_) {
      return PlayerEnterSnapshot(
        posterOriginLogical: posterOriginLogical,
        posterRadiusLogical: posterRadiusLogical,
        posterAspect: posterAspect,
        captureDuration: measuredCapture,
      );
    } finally {
      try {
        if (!backdropOwnershipTransferred && captured != null) {
          captured.dispose();
        }
      } finally {
        if (!posterOwnershipTransferred && ownsPoster && posterImage != null) {
          posterImage.dispose();
        }
      }
    }
  }

  /// 按三档自动降级规则干净地解析转场档位。
  static PlayerEnterMode resolveMode({
    required bool reduceMotion,
    required bool hasShaderProgram,
    required bool hasBackdropImage,
    bool preferFast = false,
    bool useFastWindowsMode = false,
  }) {
    // 降级一：减动效永远优先 → 150ms 线性交叉淡化。
    if (reduceMotion) {
      return PlayerEnterMode.reducedCrossFade;
    }
    // 降级二/三：着色器不可用/加载失败、截图超预算、缺截图或快速档。
    if (useFastWindowsMode ||
        preferFast ||
        _preferFastTransition ||
        _shaderLoadFailed ||
        !hasShaderProgram ||
        !hasBackdropImage) {
      return PlayerEnterMode.scaleFadeFallback;
    }
    return PlayerEnterMode.shaderPortal;
  }

  /// 各档位进入时长。
  static Duration enterDurationFor(
    PlayerEnterMode mode, {
    bool useFastWindowsMode = false,
  }) {
    switch (mode) {
      case PlayerEnterMode.reducedCrossFade:
        return MotionDurations.reducedMotion;
      case PlayerEnterMode.scaleFadeFallback:
        return useFastWindowsMode
            ? MotionDurations.portalFallbackFast
            : MotionDurations.portalFallback;
      case PlayerEnterMode.shaderPortal:
        return MotionDurations.playerEnter;
    }
  }

  /// 各档位退出时长。
  static Duration exitDurationFor(
    PlayerEnterMode mode, {
    bool useFastWindowsMode = false,
  }) {
    switch (mode) {
      case PlayerEnterMode.reducedCrossFade:
        return MotionDurations.reducedMotion;
      case PlayerEnterMode.scaleFadeFallback:
        return useFastWindowsMode
            ? MotionDurations.portalFallbackExitFast
            : MotionDurations.portalFallback;
      case PlayerEnterMode.shaderPortal:
        return MotionDurations.playerExit;
    }
  }

  static ui.Image _ensurePlaceholderPosterImage() {
    final existing = _transparentPlaceholder;
    if (existing != null) return existing;
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder);
    canvas.drawRect(
      const Rect.fromLTWH(0, 0, 1, 1),
      Paint()..color = const Color(0x00000000),
    );
    final picture = recorder.endRecording();
    try {
      final image = picture.toImageSync(1, 1);
      _transparentPlaceholder = image;
      return image;
    } finally {
      picture.dispose();
    }
  }

  final Animation<double> animation;
  final Widget child;
  final PlayerEnterSnapshot? snapshot;
  final ui.FragmentProgram? shaderProgram;
  final bool? reduceMotionOverride;
  final bool useFastWindowsMode;
  final bool disposeSnapshotOnComplete;

  const PlayerEnterTransition({
    super.key,
    required this.animation,
    required this.child,
    this.snapshot,
    this.shaderProgram,
    this.reduceMotionOverride,
    this.useFastWindowsMode = false,
    this.disposeSnapshotOnComplete = true,
  });

  @override
  State<PlayerEnterTransition> createState() => _PlayerEnterTransitionState();
}

class _PlayerEnterTransitionState extends State<PlayerEnterTransition> {
  ui.FragmentShader? _shader;
  ui.FragmentProgram? _boundProgram;
  bool _snapshotReleased = false;
  bool _enterCompleted = false;
  ModalRoute<dynamic>? _route;
  late CurvedAnimation _linearAnimation;
  late CurvedAnimation _scaleFadeAnimation;
  late Animation<double> _scaleTweenAnimation;

  bool get _isRouteOffstage => _route?.offstage ?? false;

  @override
  void initState() {
    super.initState();
    _enterCompleted = widget.animation.status == AnimationStatus.completed;
    _initAnimations();
    widget.animation.addStatusListener(_handleAnimationStatus);
    if (!_enterCompleted) {
      _syncShader();
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _route = ModalRoute.of(context);
    // Navigator.push 的首帧会以 offstage 完成一次 Hero 布局，随后才把
    // ProxyAnimation 换成真正的转场控制器；此时补挂着色器保证门户生效。
    if (!_isRouteOffstage &&
        _enterCompleted &&
        !_snapshotReleased &&
        (widget.animation.status == AnimationStatus.forward ||
            widget.animation.status == AnimationStatus.dismissed)) {
      _enterCompleted = false;
      _syncShader();
    }
  }

  void _initAnimations() {
    _linearAnimation = CurvedAnimation(
      parent: widget.animation,
      curve: Curves.linear,
    );
    _scaleFadeAnimation = CurvedAnimation(
      parent: widget.animation,
      curve: Curves.decelerate,
      reverseCurve: Curves.easeIn,
    );
    _scaleTweenAnimation = Tween<double>(
      begin: 0.96,
      end: 1.0,
    ).animate(_scaleFadeAnimation);
  }

  void _disposeAnimations() {
    _linearAnimation.dispose();
    _scaleFadeAnimation.dispose();
  }

  @override
  void didUpdateWidget(covariant PlayerEnterTransition oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.animation != widget.animation) {
      oldWidget.animation.removeStatusListener(_handleAnimationStatus);
      _disposeAnimations();
      _initAnimations();
      widget.animation.addStatusListener(_handleAnimationStatus);
    }
    if (oldWidget.snapshot != widget.snapshot) {
      _snapshotReleased = false;
      _enterCompleted = widget.animation.status == AnimationStatus.completed;
    }
    if (oldWidget.shaderProgram != widget.shaderProgram && !_enterCompleted) {
      _syncShader();
    }
  }

  void _syncShader() {
    final program = widget.shaderProgram ?? PlayerEnterTransition.cachedProgram;
    if (identical(program, _boundProgram)) return;
    _disposeShader();
    _boundProgram = program;
    if (program != null && !Motion.inTest) {
      try {
        _shader = program.fragmentShader();
      } catch (_) {
        _shader = null;
      }
    }
  }

  void _disposeShader() {
    _shader?.dispose();
    _shader = null;
    _boundProgram = null;
  }

  void _releaseOwnedResources() {
    _disposeShader();
    if (widget.disposeSnapshotOnComplete && !_snapshotReleased) {
      _snapshotReleased = true;
      widget.snapshot?.dispose();
    }
  }

  void _handleAnimationStatus(AnimationStatus status) {
    // offstage 首帧（Hero 布局）完成后重新武装着色器，让 Navigator.push
    // 的真实转场帧走门户着色器。
    if ((status == AnimationStatus.forward ||
            status == AnimationStatus.dismissed) &&
        _enterCompleted &&
        !_snapshotReleased) {
      _enterCompleted = false;
      _syncShader();
      if (mounted) {
        setState(() {});
      }
      return;
    }
    if (status == AnimationStatus.completed) {
      if (_isRouteOffstage) return;
      _enterCompleted = true;
      _releaseOwnedResources();
      if (mounted) {
        setState(() {});
      }
    }
  }

  @override
  void dispose() {
    widget.animation.removeStatusListener(_handleAnimationStatus);
    _disposeAnimations();
    try {
      _disposeShader();
    } finally {
      if (widget.disposeSnapshotOnComplete && !_snapshotReleased) {
        _snapshotReleased = true;
        widget.snapshot?.dispose();
      }
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final reduceMotion =
        widget.reduceMotionOverride ?? MediaQuery.disableAnimationsOf(context);
    final snapshot = widget.snapshot;
    final mode = PlayerEnterTransition.resolveMode(
      reduceMotion: reduceMotion,
      hasShaderProgram: !_enterCompleted && _shader != null,
      hasBackdropImage:
          !_enterCompleted && snapshot != null && snapshot.hasBackdrop,
      preferFast: snapshot?.exceededBudget ?? false,
      useFastWindowsMode: widget.useFastWindowsMode,
    );

    final bool showPortalOverlay =
        mode == PlayerEnterMode.shaderPortal &&
        !_enterCompleted &&
        _shader != null &&
        snapshot != null &&
        snapshot.hasBackdrop;

    final Animation<double> effectiveOpacity;
    final Animation<double> effectiveScale;
    if (showPortalOverlay) {
      // 完整档：底下播放画面全程满透明度满缩放，门户着色器在上层溶解。
      effectiveOpacity = kAlwaysCompleteAnimation;
      effectiveScale = kAlwaysCompleteAnimation;
    } else if (mode == PlayerEnterMode.reducedCrossFade) {
      // 降级一：150ms 线性交叉淡化，scale 恒 1.0。
      effectiveOpacity = _linearAnimation;
      effectiveScale = kAlwaysCompleteAnimation;
    } else {
      // 降级二/三与完成后的反向退出：缩放 + 淡化。
      effectiveOpacity = _scaleFadeAnimation;
      effectiveScale = _scaleTweenAnimation;
    }

    final EdgeInsets safePadding = showPortalOverlay
        ? MediaQuery.paddingOf(context)
        : EdgeInsets.zero;

    // 不变式：FadeTransition → ScaleTransition → Stack（child 恒为第 0 槽），
    // 保证着色器完成、MediaQuery 变化或路由 pop 时播放器子树不重建不丢状态。
    return FadeTransition(
      opacity: effectiveOpacity,
      child: ScaleTransition(
        scale: effectiveScale,
        child: Stack(
          fit: StackFit.passthrough,
          children: <Widget>[
            widget.child,
            if (showPortalOverlay)
              Positioned.fill(
                child: IgnorePointer(
                  child: AnimatedBuilder(
                    animation: widget.animation,
                    builder: (context, _) {
                      final t = widget.animation.value.clamp(0.0, 1.0);
                      final activeShader = _shader;
                      final activeSnapshot = widget.snapshot;
                      if (t >= 0.999 ||
                          activeShader == null ||
                          activeSnapshot == null ||
                          !activeSnapshot.hasBackdrop) {
                        return const SizedBox.shrink();
                      }
                      return RepaintBoundary(
                        child: CustomPaint(
                          painter: PlayerEnterShaderPainter(
                            shader: activeShader,
                            progress: t,
                            snapshot: activeSnapshot,
                            safePaddingLogical: safePadding,
                          ),
                        ),
                      );
                    },
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// 直接经 `Canvas.drawRect` 渲染门户着色器的 CustomPainter
/// （不走 BackdropFilter / ImageFilter.shader，避免额外离屏层）。
class PlayerEnterShaderPainter extends CustomPainter {
  final ui.FragmentShader shader;
  final double progress;
  final PlayerEnterSnapshot snapshot;
  final EdgeInsets safePaddingLogical;

  const PlayerEnterShaderPainter({
    required this.shader,
    required this.progress,
    required this.snapshot,
    required this.safePaddingLogical,
  });

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || !snapshot.hasBackdrop) return;
    final backdrop = snapshot.backdropImage;
    if (backdrop == null) return;
    try {
      final uniforms = PlayerEnterShaderUniforms.fromLayout(
        viewportLogical: size,
        progress: progress,
        posterOriginLogical: snapshot.posterOriginLogical,
        safePaddingLogical: safePaddingLogical,
        posterRadiusLogical: snapshot.posterRadiusLogical,
        posterAvailable: snapshot.hasPoster,
        posterAspect: snapshot.posterAspect,
      );
      uniforms.applyTo(shader);
      shader.setImageSampler(0, backdrop);
      shader.setImageSampler(
        1,
        snapshot.posterImage ??
            PlayerEnterTransition._ensurePlaceholderPosterImage(),
      );
      canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
    } catch (_) {
      // 着色器绘制异常兜底：按交接曲线画纯黑遮罩，保证转场仍能完成。
      final handoffAlpha = (1.0 - ((progress - 0.68) / 0.32).clamp(0.0, 1.0));
      canvas.drawRect(
        Offset.zero & size,
        Paint()..color = Color.fromRGBO(0, 0, 0, handoffAlpha),
      );
    }
  }

  @override
  bool shouldRepaint(covariant PlayerEnterShaderPainter old) =>
      old.progress != progress ||
      old.snapshot != snapshot ||
      old.safePaddingLogical != safePaddingLogical;
}
