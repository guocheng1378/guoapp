import 'package:flutter/material.dart';

import 'motion_tokens.dart';

/// 海报→详情共享元素转场。
///
/// 借鉴 Marco Movie `MobilePosterTransition` 的数值与交互设计（GPL 项目，仅
/// 参考数值与思路，实现为自有代码）：
/// - 进入 400ms（ω=8.4）/ 退出 360ms（ω=9.0）临界阻尼弹簧，零过冲准时落定；
/// - 源卡在进度 >3.5% 后隐藏本体防重影，全程只看得见一张海报；
/// - 底部导航 Dock 与详情选集板双形变（Dock 出飞行副本，原条让位）；
/// - 返回从当前进度反演，首页零重载、滚动位置天然保留（详情压在首页上）；
/// - 兜底：源/目标不可得、嵌套超深、减动效 → 退回普通淡入淡出。
///
/// 性能约定：飞行层整体包 [RepaintBoundary]，只动矩阵与圆角（不动整页透明
/// 度），玻璃面不进离屏渲染；详情内容淡入由路由自身动画承担，与首页玻璃
/// 面的回退降级信号（RouteTransitionSignal）互不干扰。
class PosterTransitionSignal {
  PosterTransitionSignal._();

  static final List<GlobalKey> _sourceStack = [];
  static double _progress = 0;
  static final Set<VoidCallback> _listeners = {};

  /// 当前飞行中的源卡（栈顶）。无飞行时为 null。
  static GlobalKey? get activeSource =>
      _sourceStack.isEmpty ? null : _sourceStack.last;

  /// 飞行进度 0~1（进入与退出共用同一条轴：退出时从 1 回落到 0）。
  static double get progress => _progress;

  /// Dock 是否应让位给飞行副本（底部导航监听本值决定隐藏本体）。
  static final ValueNotifier<bool> dockHidden = ValueNotifier(false);

  /// 跟手返回时的拖拽偏移（逻辑像素）：飞行层矩形整体平移跟随手指。
  /// 无手势时恒为 [Offset.zero]。
  static Offset _dragOffset = Offset.zero;
  static Offset get dragOffset => _dragOffset;

  /// 设置拖拽偏移；传 null 复位为零。由 DetailPopGesture 在拖拽中调用。
  static void setDragOffset(Offset? offset) {
    final v = offset ?? Offset.zero;
    if (_dragOffset == v) return;
    _dragOffset = v;
    _notify();
  }

  /// 供 [PosterFlightHider] 等监听进度变化。
  static void addListener(VoidCallback listener) => _listeners.add(listener);
  static void removeListener(VoidCallback listener) =>
      _listeners.remove(listener);

  static void _notify() {
    for (final listener in List.of(_listeners)) {
      listener();
    }
  }

  static void _begin(GlobalKey source) {
    // 嵌套深度上限：超过后退回普通淡入，避免叠加过多飞行层。
    if (_sourceStack.length >= 3) return;
    _sourceStack.add(source);
    dockHidden.value = true;
    _notify();
  }

  static void _update(double p) {
    if (_progress == p) return;
    _progress = p;
    _notify();
  }

  static void _end(GlobalKey source) {
    _sourceStack.remove(source);
    _dragOffset = Offset.zero;
    if (_sourceStack.isEmpty) {
      dockHidden.value = false;
      _progress = 0;
    }
    _notify();
  }
}

/// 源卡海报的隐藏包装：飞行中且自己是当前源时，进度过阈值即隐藏本体，
/// 由飞行层独占展示（防重影）。阈值与 Marco Movie 一致取 3.5%。
class PosterFlightHider extends StatefulWidget {
  const PosterFlightHider({
    super.key,
    required this.posterKey,
    required this.child,
  });

  final GlobalKey posterKey;
  final Widget child;

  @override
  State<PosterFlightHider> createState() => _PosterFlightHiderState();
}

class _PosterFlightHiderState extends State<PosterFlightHider> {
  static const _hideThreshold = 0.035;

  @override
  void initState() {
    super.initState();
    PosterTransitionSignal.addListener(_onChange);
  }

  @override
  void dispose() {
    PosterTransitionSignal.removeListener(_onChange);
    super.dispose();
  }

  void _onChange() {
    if (mounted) setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    final hidden =
        PosterTransitionSignal.activeSource == widget.posterKey &&
        PosterTransitionSignal.progress > _hideThreshold;
    // Visibility 维持子树尺寸与动画，避免隐藏瞬间滚动位置跳动/重建
    // （maintainSize 必须搭配 maintainAnimation+maintainState，否则断言崩溃）。
    return Visibility(
      visible: !hidden,
      maintainState: true,
      maintainAnimation: true,
      maintainSize: true,
      child: widget.child,
    );
  }
}

/// 转场目标位置：详情页头图封面与选集板（Dock 形变落点）。
/// key 由调用方创建，分别挂到 [DetailScreen] 内部对应节点上。
class PosterTransitionTargets {
  const PosterTransitionTargets({required this.heroKey, this.sheetKey});

  /// 详情页头图封面（海报飞行的落点）。
  final GlobalKey heroKey;

  /// 详情页选集板（Dock 形变落点；为空时 Dock 副本原地淡出）。
  final GlobalKey? sheetKey;
}

/// 推详情页并播放共享元素转场。
///
/// [sourceKey] 挂在首页剧卡海报上；[targets] 传给 DetailScreen 挂头图与
/// 选集板；[posterBuilder] 用与源卡相同的封面组件构建飞行件（命中图片
/// 缓存，不额外解码）；[dockKey] 挂在底部导航玻璃条上。
Future<T?> pushPosterTransition<T extends Object?>({
  required BuildContext context,
  required GlobalKey sourceKey,
  required PosterTransitionTargets targets,
  required WidgetBuilder builder,
  required WidgetBuilder posterBuilder,
  GlobalKey? dockKey,
  WidgetBuilder? dockCopyBuilder,
}) {
  final navigator = Navigator.of(context);
  final route = PosterTransitionRoute<T>(
    sourceKey: sourceKey,
    targets: targets,
    posterBuilder: posterBuilder,
    dockKey: dockKey,
    dockCopyBuilder: dockCopyBuilder,
    builder: builder,
  );
  return navigator.push<T>(route);
}

Rect? _rectOf(GlobalKey key) {
  final ctx = key.currentContext;
  if (ctx == null) return null;
  final box = ctx.findRenderObject();
  // hasSize 防护：详情首帧目标节点可能已挂载但尚未布局，
  // 此时 localToGlobal 会断言崩溃，按「目标不可得」走淡出兜底。
  if (box is! RenderBox || !box.attached || !box.hasSize) return null;
  return box.localToGlobal(Offset.zero) & box.size;
}

/// 透明底详情路由：进场时海报与 Dock 副本从源位置飞向详情，内容在后半程
/// 淡入；退场反向收拢。飞行层挂在 Navigator Overlay 最上层。
class PosterTransitionRoute<T> extends PageRoute<T> {
  PosterTransitionRoute({
    required this.sourceKey,
    required this.targets,
    required this.posterBuilder,
    required this.builder,
    this.dockKey,
    this.dockCopyBuilder,
    super.settings,
  });

  final GlobalKey sourceKey;
  final PosterTransitionTargets targets;
  final WidgetBuilder posterBuilder;
  final WidgetBuilder builder;
  final GlobalKey? dockKey;
  final WidgetBuilder? dockCopyBuilder;

  OverlayEntry? _flight;
  Rect? _sourceRect;
  Rect? _dockRect;

  /// 系统「移除动画」开启时为 true：不挂飞行层，退回 150ms 纯淡入淡出。
  bool _reduced = false;

  @override
  Color get barrierColor => Colors.transparent;

  @override
  String? get barrierLabel => null;

  @override
  bool get maintainState => true;

  @override
  bool get opaque => false;

  @override
  Duration get transitionDuration =>
      _reduced ? MotionDurations.reducedMotion : MotionDurations.posterFlightIn;

  @override
  Duration get reverseTransitionDuration => MotionDurations.posterFlightOut;

  @override
  Curve get barrierCurve => Curves.linear;

  @override
  Widget buildPage(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
  ) {
    // 详情内容在后半程淡入（前半程由飞行件主导，避免整页透明度重绘）。
    final curved = CurvedAnimation(
      parent: animation,
      curve: const Interval(0.45, 1, curve: Curves.easeOut),
    );
    return FadeTransition(opacity: curved, child: builder(context));
  }

  @override
  Widget buildTransitions(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    // 飞行进度由 install 里的动画监听驱动（动画 tick 期回调，不在构建期
    // markNeedsBuild），这里只透传内容。
    return child;
  }

  void _updateFlight(double p) {
    PosterTransitionSignal._update(p);
    _flight?.markNeedsBuild();
  }

  @override
  void install() {
    // 减动效检测必须在 super.install() 之前：TransitionRoute.install 用
    // transitionDuration 创建动画控制器，晚了就切不到 150ms 档。
    _reduced = MediaQuery.disableAnimationsOf(navigator!.context);
    super.install();
    if (_reduced) return;
    // 路由动画（进入 0→1、退出 1→0）就是飞行进度的唯一驱动源。
    // TransitionRoute.install 已创建控制器，此处 animation 必非空。
    animation!.addListener(_onAnimationTick);
    // 飞行层生命周期：进入动画落定即撤下（头图本体接管），返回动画开始时
    // 再挂回。否则飞行层会在详情页存活期间一直悬浮在 Overlay 最顶层，
    // 盖住之后推入的播放器等路由（真机截图 bug 根因）。
    animation!.addStatusListener(_onRouteAnimationStatus);
    _sourceRect = _rectOf(sourceKey);
    _dockRect = dockKey == null ? null : _rectOf(dockKey!);
    // 源不可得（卡片已离屏/未布局）→ 退回普通淡入，不挂飞行层。
    if (_sourceRect == null) return;
    PosterTransitionSignal._begin(sourceKey);
  }

  void _onAnimationTick() {
    final anim = animation!;
    final v = anim.value;
    // 进入：线性时间过进入弹簧；退出：从当前进度按退出弹簧反演
    // （p = 1 - curve(1-v)），起点快、收尾稳，与 Marco Movie reversing 一致。
    final double p;
    if (anim.status == AnimationStatus.reverse) {
      p = 1 - _exitCurve.transform(1 - v);
    } else {
      p = _enterCurve.transform(v);
    }
    _updateFlight(p.clamp(0.0, 1.0));
  }

  static const CriticallyDampedCurve _enterCurve = CriticallyDampedCurve(8.4);
  static const CriticallyDampedCurve _exitCurve = CriticallyDampedCurve(9.0);

  /// 动画状态回调：进入落定撤下飞行层，返回动画开始再挂回。
  void _onRouteAnimationStatus(AnimationStatus status) {
    switch (status) {
      case AnimationStatus.completed:
        // HeroController 在推入路由的首帧会把本路由临时置为 offstage
        // （为测量 Hero 落点），此时 animation 代理被换成恒定 1.0
        // （见 ModalRoute.offstage=），会误报 completed。offstage 期间
        // 的状态是假信号，必须忽略；真正落定发生在恢复 onstage 之后。
        if (offstage) return;
        // 真正落定：详情头图本体已接管，撤下飞行层，避免它悬浮在
        // 之后推入的路由（播放器等）之上。
        _removeFlight();
      case AnimationStatus.reverse:
        // 返回动画开始：挂回飞行层做反向收拢。注意此时路由已处于
        // popping 状态（SDK 在 didPop 之前置位），isCurrent 恒为 false，
        // 不能用它做条件；reverse 只在本路由被 pop 时发生，直接挂回。
        _insertFlight();
      default:
        break;
    }
  }

  /// 幂等挂回飞行层（进入动画期间与返回动画期间需要）。
  void _insertFlight() {
    if (_reduced || _flight != null || _sourceRect == null) return;
    _flight = OverlayEntry(builder: _buildFlight);
    navigator?.overlay?.insert(_flight!);
  }

  /// 幂等撤下飞行层。
  void _removeFlight() {
    _flight?.remove();
    _flight = null;
  }

  @override
  TickerFuture didPush() {
    final future = super.didPush();
    if (_reduced || _sourceRect == null) return future;
    // 本路由的页面 OverlayEntry 已在 install 阶段插入 Overlay；didPush 在
    // 其后执行，此处直接置顶插入即可盖在本路由内容之上（无需 above 参数，
    // OverlayEntry.insert 的 above/below 只接受 OverlayEntry）。
    _insertFlight();
    return future;
  }

  @override
  bool didPop(T? result) {
    // 退出前重取源卡实时位置（首页可能已滚动），取不到则飞行件原地淡出。
    final live = _rectOf(sourceKey);
    if (live != null) _sourceRect = live;
    return super.didPop(result);
  }

  @override
  void dispose() {
    _removeFlight();
    PosterTransitionSignal._end(sourceKey);
    super.dispose();
  }

  Widget _buildFlight(BuildContext context) {
    final p = PosterTransitionSignal.progress;
    final heroRect = _rectOf(targets.heroKey);
    // 选集板目标在详情首帧后才可取；取不到时 Dock 副本原地淡出。
    final sheetRect = targets.sheetKey == null
        ? null
        : _rectOf(targets.sheetKey!);

    return RepaintBoundary(
      child: Stack(
        children: [
          // 海报飞行件：源卡矩形 → 详情头图矩形，圆角同步插值；
          // 跟手返回时整体平移 dragOffset 跟随手指。
          if (_sourceRect != null)
            Positioned.fromRect(
              rect:
                  (heroRect == null
                          ? _sourceRect!
                          : Rect.lerp(_sourceRect!, heroRect, p)!)
                      .shift(PosterTransitionSignal.dragOffset),
              child: Opacity(
                // 目标不可得时飞行件随进度淡出（内容淡入接管）。
                opacity: heroRect == null ? 1 - p : 1,
                child: ClipRRect(
                  // 源卡与详情头图圆角同为 14（DramaCover 默认档）。
                  borderRadius: BorderRadius.circular(14),
                  child: posterBuilder(context),
                ),
              ),
            ),
          // Dock 飞行副本：Dock 玻璃条矩形 → 详情选集板矩形。
          if (_dockRect != null && dockCopyBuilder != null)
            Positioned.fromRect(
              rect:
                  (sheetRect == null
                          ? _dockRect!
                          : Rect.lerp(_dockRect!, sheetRect, p)!)
                      .shift(PosterTransitionSignal.dragOffset),
              child: Opacity(
                opacity: sheetRect == null ? 1 - p : 1,
                child: dockCopyBuilder!(context),
              ),
            ),
        ],
      ),
    );
  }
}
