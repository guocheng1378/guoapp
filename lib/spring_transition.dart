import 'package:flutter/material.dart';
import 'package:flutter/physics.dart' show SpringSimulation;

import 'motion.dart';
import 'motion_tokens.dart';

/// 路由/弹层转场的**弹簧中断续传**壳（思路借鉴 Marco Movie 弹簧驱动，
/// 代码自写，与 folme.dart 的 SpringDriver 同一手法）：
///
/// 背景：`showGeneralDialog` 的 transitionBuilder 拿到的是路由控制器驱动
/// 的线性动画，外面套 CurvedAnimation 后，弹层**中途关闭**（forward→
/// reverse）时输出速度瞬间反向——曲线导数在反转点直接变号，观感是
/// 「啪一下掉头」；页面转场同理。
///
/// 本壳只把路由动画当**状态信号**（forward/reverse/completed/dismissed），
/// 进度由自己的 unbounded 控制器 + [SpringSimulation] 驱动：每次目标切换
/// 都携带当前速度续跳（`animateWith`），方向反转时速度连续——正在飞出的
/// 面板会先减速、再折返，而不是瞬间掉头。
///
/// 测试环境（[Motion.inTest]）退化为同参数的 [UnderdampedSpringCurve] 曲线
/// 镜像路由数值：不另起控制器，保证 pumpAndSettle 收敛（与 SpringDriver
/// 同一惯例）。
class SpringTransition extends StatefulWidget {
  const SpringTransition({
    super.key,
    required this.animation,
    required this.duration,
    required this.builder,
    this.bounce = 0.14,
  });

  /// 路由动画：只取状态与测试镜像数值，生产进度由弹簧仿真接管。
  final Animation<double> animation;

  /// 弹簧参数化的视觉时长（与路由 transitionDuration 同源，如
  /// [MotionDurations.panel]）。
  final Duration duration;

  /// 过冲量：0 = 临界阻尼。HUD 弹层档 0.14（ζ=0.86，对齐 Marco
  /// springHudPopup / folme.dart kHudPopupSpring）。
  final double bounce;

  /// 进度 0→1 的弹簧驱动动画（可过冲 >1，透明度会被钳制）。
  final Widget Function(BuildContext context, Animation<double> progress)
      builder;

  @override
  State<SpringTransition> createState() => _SpringTransitionState();
}

class _SpringTransitionState extends State<SpringTransition>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller =
      AnimationController.unbounded(vsync: this, value: 0);

  @override
  void initState() {
    super.initState();
    widget.animation.addStatusListener(_onStatus);
    _sync();
  }

  @override
  void didUpdateWidget(covariant SpringTransition oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.animation != widget.animation) {
      oldWidget.animation.removeStatusListener(_onStatus);
      widget.animation.addStatusListener(_onStatus);
      _sync();
    }
  }

  @override
  void dispose() {
    widget.animation.removeStatusListener(_onStatus);
    _controller.dispose();
    super.dispose();
  }

  void _onStatus(AnimationStatus status) => _sync();

  /// 路由状态 → 弹簧目标：forward 收向 1、reverse 收向 0，
  /// completed/dismissed 直接钉住终值（路由已认定转场结束）。
  void _sync() {
    switch (widget.animation.status) {
      case AnimationStatus.forward:
        _animateTo(1);
      case AnimationStatus.reverse:
        _animateTo(0);
      case AnimationStatus.completed:
        _controller.stop();
        _controller.value = 1;
      case AnimationStatus.dismissed:
        _controller.stop();
        _controller.value = 0;
    }
  }

  void _animateTo(double target) {
    _controller.stop();
    if (Motion.inTest) {
      // 测试环境：镜像路由数值（配合 build 里的曲线镜像），不另起仿真。
      _controller.value = widget.animation.value;
      return;
    }
    _controller.animateWith(
      SpringSimulation(
        springFromDurationBounce(
          durationSeconds:
              widget.duration.inMicroseconds / Duration.microsecondsPerSecond,
          bounce: widget.bounce,
        ),
        _controller.value,
        target,
        // 关键：携带当前速度续跳，中断/反转时速度连续。
        _controller.velocity,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    if (Motion.inTest) {
      // 测试镜像：同参数弹簧曲线直接套路由数值，形状与生产仿真一致。
      return widget.builder(
        context,
        CurvedAnimation(
          parent: widget.animation,
          curve: UnderdampedSpringCurve(
            zeta: (1 - widget.bounce).clamp(0.0, 1.0),
            response:
                widget.duration.inMicroseconds / Duration.microsecondsPerSecond,
          ),
        ),
      );
    }
    return AnimatedBuilder(
      animation: _controller,
      builder: (context, _) => widget.builder(context, _controller),
    );
  }
}
