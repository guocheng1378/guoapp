import 'dart:math' as math;

import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/material.dart';

import 'motion_tokens.dart';
import 'poster_transition.dart';

/// 详情页跟手返回手势。
///
/// 交互设计借鉴 Marco Movie `PosterExpandRoute` 的交互式缩回（GPL-3.0，
/// 仅参考数值与交互，实现为自有代码）：
/// - 左缘 28pt 右滑：进度 = 1 - dx/屏宽，飞行层与详情内容全程跟手；
/// - 顶部下拉：滚动置顶后继续下拉触发，进度 = 1 - (dy / 0.52 屏高) × 0.78
///   （下限 0.14，保证详情始终可见一角，不会凭空消失）；
/// - 松手：拖动过半或手速足够 → 飞回源卡（走正常 pop 退出弹簧）；
///   否则从当前位置弹回全屏（进入弹簧续跳）。
///
/// 进度直接驱动所在路由的动画控制器：海报飞行层、详情内容淡入淡出、
/// Dock 形变全部复用既有转场链路，不另起一套渲染。
class DetailPopGesture extends StatefulWidget {
  const DetailPopGesture({super.key, required this.child});

  final Widget child;

  @override
  State<DetailPopGesture> createState() => _DetailPopGestureState();
}

/// TransitionRoute.controller 被框架标记 @protected（预期由路由子类内部
/// 使用）。跟手返回与框架内嵌返回手势同权限：把拖动进度直接写回路由动画。
/// 集中在这个扩展里访问，ignore 只落一处，不散落到各调用点。
extension _RouteGestureController on TransitionRoute<dynamic> {
  AnimationController? get gestureController {
    // ignore: invalid_use_of_protected_member
    return controller;
  }
}

class _DetailPopGestureState extends State<DetailPopGesture> {
  /// 左缘手势热区宽度（逻辑像素，数值借鉴 Marco Movie）。
  static const double _edgeWidth = 28.0;

  bool _edgeDragging = false;
  double _edgeDx = 0;
  double _edgeDy = 0;

  bool _pullDragging = false;
  double _pullDy = 0;
  double _pullDx = 0;
  double _lastSampleDy = 0;
  int _lastSampleUs = 0;
  double _estimatedVy = 0;
  bool _atScrollTop = true;

  TransitionRoute<dynamic>? get _route {
    final route = ModalRoute.of(context);
    return route is TransitionRoute<dynamic> ? route : null;
  }

  bool get _canStart {
    final route = _route;
    if (route == null || route.isFirst || !route.isCurrent) return false;
    final nav = route.navigator;
    return nav != null && !nav.userGestureInProgress;
  }

  // —— 左缘右滑 ——

  void _onEdgeStart(DragStartDetails details) {
    if (!_canStart || details.globalPosition.dx > _edgeWidth) return;
    _edgeDragging = true;
    _edgeDx = 0;
    _edgeDy = 0;
    _route?.navigator?.didStartUserGesture();
  }

  void _onEdgeUpdate(DragUpdateDetails details) {
    if (!_edgeDragging) return;
    final size = MediaQuery.sizeOf(context);
    if (size.width <= 0) return;
    _edgeDx = (_edgeDx + details.delta.dx).clamp(0.0, size.width);
    // 纵向漂移按 0.25 倍跟随，避免斜着滑时上下乱窜。
    _edgeDy += details.delta.dy * 0.25;
    final progress = (1.0 - (_edgeDx / size.width)).clamp(0.0, 1.0);
    _route?.gestureController?.value = progress;
    PosterTransitionSignal.setDragOffset(Offset(0, _edgeDy.clamp(-40.0, 80.0)));
  }

  void _onEdgeEnd(DragEndDetails details) {
    if (!_edgeDragging) return;
    _edgeDragging = false;
    _finishDrag(
      velocity: details.velocity.pixelsPerSecond.dx,
      referenceExtent: MediaQuery.sizeOf(context).width,
    );
  }

  void _onEdgeCancel() {
    if (!_edgeDragging) return;
    _edgeDragging = false;
    _returnToFull();
  }

  // —— 顶部下拉（滚动置顶继续下拉）——

  bool _onScrollNotification(ScrollNotification notification) {
    if (notification.metrics.axis != Axis.vertical) return false;
    _atScrollTop = notification.metrics.pixels <= 0.5;
    // ScrollUpdateNotification / OverscrollNotification 才带 dragDetails：
    // ClampingScrollPhysics 下溢出走 OverscrollNotification，Bouncing 物理
    // 下 pixels 变负同样命中 ScrollUpdateNotification。
    final drag = switch (notification) {
      ScrollUpdateNotification() => notification.dragDetails,
      OverscrollNotification() => notification.dragDetails,
      _ => null,
    };
    if (drag != null) {
      if (!_pullDragging) {
        // 置顶且向下拖才起手；ClampingScrollPhysics 下溢出走
        // OverscrollNotification，Bouncing 物理下 pixels 变负同样命中。
        if (!_canStart || !_atScrollTop || drag.delta.dy <= 0) {
          return false;
        }
        _pullDragging = true;
        _pullDy = 0;
        _pullDx = 0;
        _estimatedVy = 0;
        _lastSampleDy = 0;
        _lastSampleUs = DateTime.now().microsecondsSinceEpoch;
        _route?.navigator?.didStartUserGesture();
      } else {
        _applyPullDelta(drag.delta.dx, drag.delta.dy);
      }
    } else if (notification is ScrollEndNotification && _pullDragging) {
      _finishDrag(
        velocity: _estimatedVy,
        referenceExtent: MediaQuery.sizeOf(context).height * 0.52,
      );
    }
    return false;
  }

  void _applyPullDelta(double dx, double dy) {
    final size = MediaQuery.sizeOf(context);
    if (size.height <= 0) return;
    _pullDy = math.max(0.0, _pullDy + dy);
    _pullDx += dx * 0.35;
    // 手速估计：两次采样位移差 / 时间差（窗口 2ms~200ms 之外丢弃）。
    final nowUs = DateTime.now().microsecondsSinceEpoch;
    final dtSec = (nowUs - _lastSampleUs) / 1000000.0;
    if (dtSec > 0.002 && dtSec < 0.2) {
      _estimatedVy = (_pullDy - _lastSampleDy) / dtSec;
      _lastSampleDy = _pullDy;
      _lastSampleUs = nowUs;
    }
    final extent = size.height * 0.52;
    final progress = (1.0 - (_pullDy / extent) * 0.78).clamp(0.14, 1.0);
    _route?.gestureController?.value = progress;
    PosterTransitionSignal.setDragOffset(
      Offset(_pullDx.clamp(-48.0, 48.0), (_pullDy * 0.36).clamp(0.0, 140.0)),
    );
  }

  // —— 收尾 ——

  /// 松手判定：拖动过半（进度 < 0.5）或手速足够 → pop 飞回源卡；
  /// 否则从当前位置弹回全屏。
  void _finishDrag({
    required double velocity,
    required double referenceExtent,
  }) {
    PosterTransitionSignal.setDragOffset(null);
    final route = _route;
    final nav = route?.navigator;
    nav?.didStopUserGesture();
    if (route == null) return;
    final progress = route.gestureController?.value ?? 1.0;
    final distanceOk = progress < 0.5;
    final velocityOk = velocity > 800;
    if (distanceOk || velocityOk) {
      // pop：退出弹簧从当前进度反演收拢（复用第一批退出曲线）。
      nav?.pop();
    } else {
      _animateBack(route);
    }
  }

  void _returnToFull() {
    PosterTransitionSignal.setDragOffset(null);
    final route = _route;
    route?.navigator?.didStopUserGesture();
    if (route != null) {
      _animateBack(route);
    }
  }

  void _animateBack(TransitionRoute<dynamic> route) {
    if ((route.gestureController?.value ?? 1.0) >= 1.0) return;
    route.gestureController?.animateTo(
      1,
      duration: MotionDurations.posterFlightIn,
      curve: MotionCurves.pageTransition,
    );
  }

  @override
  Widget build(BuildContext context) {
    return NotificationListener<ScrollNotification>(
      onNotification: _onScrollNotification,
      child: Stack(
        fit: StackFit.expand,
        children: [
          widget.child,
          // 左缘手势热区：透明命中条，不遮挡内容。
          Positioned(
            left: 0,
            top: 0,
            bottom: 0,
            width: _edgeWidth,
            child: GestureDetector(
              behavior: HitTestBehavior.translucent,
              dragStartBehavior: DragStartBehavior.down,
              onHorizontalDragStart: _onEdgeStart,
              onHorizontalDragUpdate: _onEdgeUpdate,
              onHorizontalDragEnd: _onEdgeEnd,
              onHorizontalDragCancel: _onEdgeCancel,
            ),
          ),
        ],
      ),
    );
  }
}
