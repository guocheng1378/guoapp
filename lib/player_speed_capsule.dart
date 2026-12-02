import 'dart:async';

import 'package:flutter/cupertino.dart';
import 'package:flutter/material.dart' show Colors;

import 'motion_tokens.dart';

/// 长按倍速胶囊的显示档位（借鉴 Marco Movie PlayerSpeedCapsule 的档位设计，
/// GPL-3.0 仅参考数值与视觉，实现为自有代码）。
enum SpeedCapsuleMode {
  /// 隐藏。
  hidden,

  /// 倍速进行中：大号 `2×` + 浅蓝双箭头 + 圆点档位指示器 + `左右滑调速`。
  boosting,

  /// 锁定预备：上滑超过阈值松手即锁，强调样式 `松手即可锁定 2×`。
  lockReady,

  /// 已锁定：紧凑可点胶囊 `🔒 2× 锁定中 · 点击恢复`，3 秒后降为 0.72 透明度。
  locked,
}

/// 长按倍速 / 上滑锁定的顶部胶囊（真果·鉴自绘实现）。
///
/// 与 [SpeedCapsuleMode] 对应的三态：
/// - boosting：全圆角深底胶囊，大号速度标签 + 浅蓝双箭头 + 圆点档位刻度 + 操作提示；
/// - lockReady：强调边框 + 轻微放大（1.04），提示变强调色；
/// - locked：紧凑单行胶囊，可点恢复，3 秒后降透明度减少打扰。
class PlayerSpeedCapsule extends StatefulWidget {
  const PlayerSpeedCapsule({
    super.key,
    required this.mode,
    required this.speed,
    this.activeDetentIndex = 1,
    this.detents = const <double>[1.5, 3.0, 6.0],
    this.onUnlockTap,
  });

  final SpeedCapsuleMode mode;
  final double speed;
  final int activeDetentIndex;
  final List<double> detents;
  final VoidCallback? onUnlockTap;

  /// 速度标签：整数倍速省小数（3.0→"3"），非整数保留原有精度（1.5→"1.5"）。
  static String formatSpeed(double value) {
    if (value == value.roundToDouble()) return value.round().toString();
    final fixed = value.toStringAsFixed(2);
    return fixed
        .replaceAll(RegExp(r'0+$'), '')
        .replaceAll(RegExp(r'\.$'), '');
  }

  @override
  State<PlayerSpeedCapsule> createState() => _PlayerSpeedCapsuleState();
}

class _PlayerSpeedCapsuleState extends State<PlayerSpeedCapsule> {
  Timer? _dimTimer;
  bool _dimmedLocked = false;

  @override
  void initState() {
    super.initState();
    _syncLockedDimTimer();
  }

  @override
  void didUpdateWidget(covariant PlayerSpeedCapsule oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.mode != widget.mode || oldWidget.speed != widget.speed) {
      _syncLockedDimTimer();
    }
  }

  @override
  void dispose() {
    _dimTimer?.cancel();
    _dimTimer = null;
    super.dispose();
  }

  /// 锁定态 3 秒后降到 0.72 透明度（数值借鉴 Marco Movie）；
  /// 其余档位立即恢复满透明度。
  void _syncLockedDimTimer() {
    _dimTimer?.cancel();
    _dimTimer = null;
    if (widget.mode == SpeedCapsuleMode.locked) {
      _dimmedLocked = false;
      _dimTimer = Timer(const Duration(seconds: 3), () {
        if (mounted && widget.mode == SpeedCapsuleMode.locked) {
          setState(() => _dimmedLocked = true);
        }
      });
    } else {
      _dimmedLocked = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    if (widget.mode == SpeedCapsuleMode.hidden) {
      return const SizedBox.shrink();
    }
    final reduceMotion =
        Motion.inTest || MediaQuery.disableAnimationsOf(context);
    final speedLabel = PlayerSpeedCapsule.formatSpeed(widget.speed);

    // 锁定态：紧凑单行可点胶囊。
    if (widget.mode == SpeedCapsuleMode.locked) {
      return AnimatedOpacity(
        opacity: _dimmedLocked ? 0.72 : 1.0,
        duration: Duration(milliseconds: reduceMotion ? 0 : MotionDurations.base.inMilliseconds),
        child: GestureDetector(
          key: const Key('player-speed-locked-capsule'),
          behavior: HitTestBehavior.opaque,
          onTap: widget.onUnlockTap,
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 7.5),
            decoration: BoxDecoration(
              color: const Color(0xC814151B),
              borderRadius: BorderRadius.circular(999),
              border: Border.all(color: const Color(0x8C22D3EE), width: 0.9),
              boxShadow: const [
                BoxShadow(
                  color: Color(0x4D000000),
                  blurRadius: 14,
                  offset: Offset(0, 5),
                ),
              ],
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Icon(
                  CupertinoIcons.lock_fill,
                  color: Color(0xFF22D3EE),
                  size: 13.5,
                ),
                const SizedBox(width: 6),
                Text(
                  '$speedLabel× 锁定中 · 点击恢复',
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                    fontFeatures: [FontFeature.tabularFigures()],
                  ),
                ),
              ],
            ),
          ),
        ),
      );
    }

    final isLockReady = widget.mode == SpeedCapsuleMode.lockReady;
    return IgnorePointer(
      child: AnimatedScale(
        scale: (!reduceMotion && isLockReady) ? 1.04 : 1.0,
        duration: Duration(milliseconds: reduceMotion ? 0 : MotionDurations.quick.inMilliseconds),
        curve: MotionCurves.standard,
        child: Container(
          key: Key(
            isLockReady
                ? 'player-speed-lock-ready-capsule'
                : 'player-speed-boosting-capsule',
          ),
          padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 10),
          decoration: BoxDecoration(
            color: isLockReady
                ? const Color(0xE013233A)
                : const Color(0xD416171E),
            borderRadius: BorderRadius.circular(999),
            border: Border.all(
              color: isLockReady
                  ? const Color(0xE60A84FF)
                  : Colors.white.withValues(alpha: 0.24),
              width: isLockReady ? 1.2 : 0.85,
            ),
            boxShadow: [
              BoxShadow(
                color: isLockReady
                    ? const Color(0x470A84FF)
                    : const Color(0x52000000),
                blurRadius: 18,
                offset: const Offset(0, 6),
              ),
            ],
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              // 第一行：大号倍速标签 + 浅蓝双箭头（对齐设计稿的「2× >>」）。
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    '$speedLabel×',
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 22,
                      fontWeight: FontWeight.w800,
                      fontFeatures: [FontFeature.tabularFigures()],
                    ),
                  ),
                  const SizedBox(width: 7),
                  // 双箭头：前亮后淡、轻微重叠，营造「加速中」的层次感。
                  const Icon(
                    CupertinoIcons.chevron_forward,
                    color: Color(0xFF8ECDFF),
                    size: 15,
                  ),
                  Transform.translate(
                    offset: const Offset(-7, 0),
                    child: Icon(
                      CupertinoIcons.chevron_forward,
                      color: const Color(0xFF8ECDFF).withValues(alpha: 0.55),
                      size: 15,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 7),
              // 第二行：圆点档位指示器（当前档拉长蓝色药丸，其余灰点）。
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  for (var i = 0; i < widget.detents.length; i++) ...[
                    if (i > 0) const SizedBox(width: 5),
                    _DetentDot(
                      key: Key('player-speed-detent-dot-$i'),
                      active: i == widget.activeDetentIndex,
                    ),
                  ],
                ],
              ),
              const SizedBox(height: 6),
              Text(
                isLockReady ? '松手即可锁定 $speedLabel×' : '左右滑调速',
                style: TextStyle(
                  color: isLockReady
                      ? const Color(0xFF22D3EE)
                      : Colors.white.withValues(alpha: 0.62),
                  fontSize: 11.5,
                  fontWeight: isLockReady ? FontWeight.w700 : FontWeight.w500,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// 档位圆点指示器：当前档为拉长的蓝色药丸，其余为半透明灰点。
class _DetentDot extends StatelessWidget {
  final bool active;

  const _DetentDot({required this.active, super.key});

  @override
  Widget build(BuildContext context) {
    return AnimatedContainer(
      duration: Duration(milliseconds: Motion.inTest ? 0 : MotionDurations.quick.inMilliseconds),
      width: active ? 18 : 5,
      height: 5,
      decoration: BoxDecoration(
        color: active
            ? const Color(0xFF0A84FF)
            : Colors.white.withValues(alpha: 0.28),
        borderRadius: BorderRadius.circular(999),
      ),
    );
  }
}
