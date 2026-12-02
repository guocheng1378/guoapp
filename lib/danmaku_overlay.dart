import 'dart:math' as math;

import 'package:flutter/material.dart';

import 'danmaku_controller.dart';
import 'danmaku_models.dart';

class DanmakuFlight {
  const DanmakuFlight(this.item, this.text, this.lane, this.width);
  final DanmakuItem item;
  final String text;
  final int lane;
  final double width;
}

/// 弹幕行位置。
///
/// 黑边模式（[bar] 与 [viewportHeight] 都给出）：上下两组分别排进视频
/// 上下留黑区，绝不压到画面；调用方负责在无黑边时传 null 走回退。
/// 回退模式：[height] 为视频显示高度，竖屏前后半行贴视频顶/底、中间留空，
/// 横屏则从顶部顺序排布。
double danmakuLaneTop({
  required int lane,
  required int rows,
  required double height,
  required double rowHeight,
  required bool portrait,
  double? bar,
  double? viewportHeight,
}) {
  if (bar != null &&
      viewportHeight != null &&
      portrait &&
      bar > 0 &&
      rows >= 2) {
    final topCount = (rows + 1) ~/ 2; // 奇数行时上方多一行
    final bottomCount = rows - topCount;
    if (lane < topCount) {
      // 上黑边(0..bar)：整组在黑边内垂直居中，不再贴着视频顶边挤成一坨。
      final topStart = (bar - topCount * rowHeight) / 2;
      return topStart + lane * rowHeight;
    }
    // 下黑边(viewportHeight-bar..viewportHeight)：同样垂直居中。
    final bottomIndex = lane - topCount;
    final bottomStart = viewportHeight - bar + (bar - bottomCount * rowHeight) / 2;
    return bottomStart + bottomIndex * rowHeight;
  }
  if (!portrait || rows < 2) return 8 + lane * rowHeight;
  final topCount = (rows + 1) ~/ 2;
  if (lane < topCount) return 8 + lane * rowHeight;
  // 下方组从底部往上排：最靠底的一行贴底边距 8px。
  final bottomIndex = lane - topCount;
  return height - 8 - rowHeight * (rows - topCount - bottomIndex);
}

List<DanmakuFlight> planDanmaku(
  List<DanmakuItem> items, {
  required double width,
  required int rows,
  required double Function(String) measure,
  int lifetimeMs = danmakuLifetimeMs,
}) {
  if (!width.isFinite || width <= 0 || rows < 1) return const [];
  final lanes = List<DanmakuFlight?>.filled(rows.clamp(1, 4), null);
  final sorted = items.toList()..sort((a, b) => a.timeMs.compareTo(b.timeMs));
  final seen = <String>{};
  final flights = <DanmakuFlight>[];
  for (final item in sorted) {
    if (item.id.isEmpty ||
        item.text.trim().isEmpty ||
        item.timeMs < 0 ||
        !seen.add(item.id)) {
      continue;
    }
    if (flights.reversed
            .takeWhile(
              (flight) => item.timeMs - flight.item.timeMs < lifetimeMs,
            )
            .length >=
        24) {
      continue;
    }
    final runes = item.text.runes;
    final text =
        trimDanmakuText(item.text, 100) + (runes.length > 100 ? '…' : '');
    final size = measure(text).ceilToDouble() + 8;
    final lane = lanes.indexWhere((previous) {
      if (previous == null) return true;
      final gap = item.timeMs - previous.item.timeMs;
      if (gap >= lifetimeMs) return true;
      return (width + previous.width) * gap / lifetimeMs - previous.width >=
              24 &&
          width - (width + size) * (lifetimeMs - gap) / lifetimeMs >= 24;
    });
    if (lane < 0) continue;
    final flight = DanmakuFlight(item, text, lane, size);
    lanes[lane] = flight;
    flights.add(flight);
  }
  return flights;
}

class DanmakuOverlay extends StatefulWidget {
  const DanmakuOverlay({
    super.key,
    required this.controller,
    required this.aspectRatio,
    this.speed = 1,
    this.portrait = false,
  });
  final DanmakuController controller;
  final double aspectRatio;

  /// 滚动速度倍率：1 为默认（约 8 秒横穿一屏），越大飞得越快。
  final double speed;

  /// 竖屏沉浸形态：弹幕分到画面上下两端，中间留给正片不被遮挡。
  final bool portrait;

  @override
  State<DanmakuOverlay> createState() => _DanmakuOverlayState();
}

class _DanmakuOverlayState extends State<DanmakuOverlay> {
  Object? _layout;
  List<DanmakuFlight> _schedule = const [];

  /// 单条弹幕横穿一屏的时长：默认 8 秒，按速度倍率缩放。
  /// 速度只改这一处，排布（planDanmaku）与动画（_DanmakuMotion）同源，
  /// 否则弹幕会被排进错误的轨道或提前消失。
  int get _lifetimeMs =>
      (danmakuLifetimeMs /
              (widget.speed.isFinite && widget.speed > 0 ? widget.speed : 1))
          .round()
          .clamp(500, danmakuLifetimeMs * 4);

  /// [_schedule] 按 timeMs 升序（planDanmaku 保证），二分定位可见窗口起点，
  /// 把每帧 O(全部弹幕) 的线性过滤降为 O(log n + 可见数)。
  int _lowerBoundMs(int ms) {
    var low = 0;
    var high = _schedule.length;
    while (low < high) {
      final mid = (low + high) >> 1;
      if (_schedule[mid].item.timeMs < ms) {
        low = mid + 1;
      } else {
        high = mid;
      }
    }
    return low;
  }

  Iterable<DanmakuFlight> _visibleFlights(int positionMs) sync* {
    final from = _lowerBoundMs(positionMs - _lifetimeMs + 1);
    for (var i = from; i < _schedule.length; i++) {
      final flight = _schedule[i];
      if (flight.item.timeMs > positionMs) break;
      yield flight;
    }
  }

  @override
  Widget build(BuildContext context) => IgnorePointer(
    child: ExcludeSemantics(
      child: LayoutBuilder(
        builder: (context, constraints) {
          if (!constraints.hasBoundedWidth ||
              !constraints.hasBoundedHeight ||
              constraints.maxWidth <= 0 ||
              constraints.maxHeight <= 0) {
            return const SizedBox.shrink();
          }
          final aspect = widget.aspectRatio.isFinite && widget.aspectRatio > 0
              ? widget.aspectRatio
              : 16 / 9;
          final width = math.min(
            constraints.maxWidth,
            constraints.maxHeight * aspect,
          );
          final height = math.min(
            constraints.maxHeight,
            constraints.maxWidth / aspect,
          );
          final fontSize = width < 600 ? 16.0 : 20.0;
          final scaler = MediaQuery.textScalerOf(context);
          final rowHeight = scaler.scale(fontSize) * 1.5;
          // 竖屏全屏时视频按 contain 居中，上下留黑；弹幕只进黑边，不压画面。
          // 黑边不足一行则回退到「贴视频顶/底、中间留空」的旧布局。
          final bar = (constraints.maxHeight - height) / 2;
          final viewportHeight = constraints.maxHeight;
          final useBars = widget.portrait && bar >= rowHeight + 16;
          final rows = useBars
              ? (((bar - 8) / rowHeight).floor().clamp(0, 2) * 2)
              : ((height * .55 - 8) / rowHeight).floor().clamp(0, 4);
          final style = TextStyle(
            fontSize: fontSize,
            fontWeight: FontWeight.w600,
            color: Colors.white,
            height: 1.2,
            shadows: const [
              Shadow(color: Colors.black, blurRadius: 3, offset: Offset(1, 1)),
            ],
          );
          return Center(
            child: SizedBox(
              width: useBars ? constraints.maxWidth : width,
              height: useBars ? viewportHeight : height,
              child: ClipRect(
                child: AnimatedBuilder(
                  animation: widget.controller,
                  builder: (context, _) {
                    final controller = widget.controller;
                    if (!controller.visible || rows == 0) {
                      return const SizedBox.shrink();
                    }
                    final layout = (
                      controller,
                      controller.dataRevision,
                      width,
                      rows,
                      fontSize,
                      scaler,
                      _lifetimeMs,
                      widget.portrait,
                      useBars ? bar : null,
                      useBars ? viewportHeight : null,
                    );
                    if (_layout != layout) {
                      _layout = layout;
                      _schedule = planDanmaku(
                        controller.items,
                        width: width,
                        rows: rows,
                        lifetimeMs: _lifetimeMs,
                        measure: (text) {
                          final painter = TextPainter(
                            text: TextSpan(text: text, style: style),
                            textDirection: TextDirection.ltr,
                            textScaler: scaler,
                            maxLines: 1,
                          )..layout();
                          final measured = painter.width;
                          painter.dispose();
                          return measured;
                        },
                      );
                    }
                    return Stack(
                      clipBehavior: Clip.none,
                      children: [
                        for (final flight in _visibleFlights(
                          controller.positionMs,
                        ))
                          Positioned(
                            key: ValueKey('danmaku-item-${flight.item.id}'),
                            left: 0,
                            top: danmakuLaneTop(
                              lane: flight.lane,
                              rows: rows,
                              height: height,
                              rowHeight: rowHeight,
                              portrait: widget.portrait,
                              bar: useBars ? bar : null,
                              viewportHeight: useBars ? viewportHeight : null,
                            ),
                            width: flight.width,
                            height: rowHeight,
                            child: _DanmakuMotion(
                              flight: flight,
                              width: width,
                              positionMs: controller.positionMs,
                              moving: controller.moving,
                              rate: controller.rate,
                              revision: controller.motionRevision,
                              lifetimeMs: _lifetimeMs,
                              style: style,
                              scaler: scaler,
                            ),
                          ),
                      ],
                    );
                  },
                ),
              ),
            ),
          );
        },
      ),
    ),
  );
}

class _DanmakuMotion extends StatefulWidget {
  const _DanmakuMotion({
    required this.flight,
    required this.width,
    required this.positionMs,
    required this.moving,
    required this.rate,
    required this.revision,
    required this.lifetimeMs,
    required this.style,
    required this.scaler,
  });
  final DanmakuFlight flight;
  final double width;
  final int positionMs;
  final bool moving;
  final double rate;
  final int revision;
  final int lifetimeMs;
  final TextStyle style;
  final TextScaler scaler;

  @override
  State<_DanmakuMotion> createState() => _DanmakuMotionState();
}

class _DanmakuMotionState extends State<_DanmakuMotion>
    with SingleTickerProviderStateMixin {
  // AnimationBehavior.preserve：系统关闭过渡动画（缩放为 0）时默认
  // normal 会把动画时长压缩到约 5%，弹幕飞得快到看不清（移植自
  // Xanerix/guoapp 3521a84）。
  late final AnimationController _motion = AnimationController(
    vsync: this,
    animationBehavior: AnimationBehavior.preserve,
  );

  @override
  void initState() {
    super.initState();
    _sync();
  }

  @override
  void didUpdateWidget(_DanmakuMotion oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.revision != widget.revision ||
        oldWidget.width != widget.width ||
        oldWidget.lifetimeMs != widget.lifetimeMs ||
        oldWidget.flight.width != widget.flight.width ||
        oldWidget.flight.item.timeMs != widget.flight.item.timeMs) {
      _sync();
    }
  }

  void _sync() {
    _motion.stop();
    final lifetime = widget.lifetimeMs;
    final elapsed = (widget.positionMs - widget.flight.item.timeMs).clamp(
      0,
      lifetime,
    );
    _motion.value = elapsed / lifetime;
    if (widget.moving && elapsed < lifetime) {
      _motion.animateTo(
        1,
        duration: Duration(
          microseconds: ((lifetime - elapsed) * 1000 / widget.rate)
              .round()
              .clamp(1, 86400000000),
        ),
        curve: Curves.linear,
      );
    }
  }

  @override
  void dispose() {
    _motion.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: _motion,
    child: RepaintBoundary(
      child: Text(
        widget.flight.text,
        style: widget.style,
        textScaler: widget.scaler,
        textDirection: TextDirection.ltr,
        maxLines: 1,
        softWrap: false,
      ),
    ),
    builder: (context, child) => Transform.translate(
      key: ValueKey('danmaku-motion-${widget.flight.item.id}'),
      offset: Offset(
        widget.width - (widget.width + widget.flight.width) * _motion.value,
        0,
      ),
      child: child,
    ),
  );
}
