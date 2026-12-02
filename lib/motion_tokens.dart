import 'dart:io' show Platform;
import 'dart:math' as math;

import 'package:flutter/animation.dart';

/// 全局动效时长档位。
///
/// 档位语义：
/// - `micro`      微交互：按压、焦点、开关
/// - `quick`      快速过渡：小组件淡入淡出、轻弹层
/// - `base`       组件过渡：菜单、玻璃弹层、控制栏
/// - `page`       页面转场
/// - `emphasized` 强调转场：大面板、抽屉
/// - `hero`       强调动画：轮播大卡、进度条
abstract final class MotionDurations {
  static const Duration micro = Duration(milliseconds: 120);
  static const Duration quick = Duration(milliseconds: 160);
  static const Duration base = Duration(milliseconds: 200);
  static const Duration page = Duration(milliseconds: 260);
  static const Duration emphasized = Duration(milliseconds: 320);
  static const Duration hero = Duration(milliseconds: 480);

  /// 海报→详情共享元素转场（借鉴 Marco Movie mobileSharedBounds 档）：
  /// 进入 400ms / 退出 360ms，配合 [CriticallyDampedCurve] 使用。
  static const Duration posterFlightIn = Duration(milliseconds: 400);
  static const Duration posterFlightOut = Duration(milliseconds: 360);

  /// 详情→播放器「影院门户」着色器转场（借鉴 Marco Movie
  /// durationTransitionEnter/Exit）：进入 420ms / 退出 300ms。
  static const Duration playerEnter = Duration(milliseconds: 420);
  static const Duration playerExit = Duration(milliseconds: 300);

  /// 减动效兜底：纯淡入淡出。
  static const Duration reducedMotion = Duration(milliseconds: 150);
  /// HUD 对话框/菜单路由过渡：全 App 弹窗统一 180ms
  /// （收敛自散落的 170/180/200ms）。
  static const Duration dialog = Duration(milliseconds: 180);

  /// 播放器侧板/大面板过渡（对齐 Marco Movie mobileSharedBounds 档 280ms）。
  static const Duration panel = Duration(milliseconds: 280);

  /// 门户转场降级档（scaleFadeFallback）：常规 220ms / Windows 快速 185ms /
  /// 退出快速 150ms（数值借鉴 Marco Movie 影院门户三级降级）。
  static const Duration portalFallback = Duration(milliseconds: 220);
  static const Duration portalFallbackFast = Duration(milliseconds: 185);
  static const Duration portalFallbackExitFast = Duration(milliseconds: 150);


  /// 门户转场截图预算（毫秒）：超预算本会话永久降级快速档
  /// （借鉴 Marco Movie hudTransitionCaptureBudgetMs）。
  static const int hudTransitionCaptureBudgetMs = 16;
}

/// 临界阻尼归一化弹簧曲线（借鉴 Marco Movie evaluateSpringProgress）：
///
/// p(t) = 1 - (1 + ωt)·e^(-ωt)，t∈[0,1] 为原始时间比例。
/// 特性：零过冲、p(0)=0、p(1)=1（归一化保证准时落定），起点加速度最大、
/// 收尾渐缓——「唰地出发、稳稳到位」。中断反演由调用方从当前进度继续。
class CriticallyDampedCurve extends Curve {
  const CriticallyDampedCurve(this.omega);

  /// 阻尼参数（rad/s）：进入 8.4、退出 9.0（数值借鉴 Marco Movie）。
  final double omega;

  @override
  double transform(double t) {
    final x = t * omega;
    // 归一化：除以 t=1 处的原函数值，保证 p(1) 精确等于 1（准时落定），
    // 否则 ω=8.4 时 p(1)≈0.9979，飞行件永远差最后半像素。
    final total = 1 - (1 + omega) * math.exp(-omega);
    return (1 - (1 + x) * math.exp(-x)) / total;
  }
}

/// 欠阻尼弹簧曲线（借鉴 Marco Movie 弹簧档位，与 folme.dart 的
/// [kHudPopupSpring] / [kPlayerTransitionSpring] 同源）：
///
/// p(t) = 1 - e^(-ζωt)·(cos(ω_d·t) + (ζω/ω_d)·sin(ω_d·t))，ω_d = ω√(1-ζ²)。
/// x = t·ω：t=1 处恰好一个自然周期，包络 e^(-2πζ) 已充分收敛（ζ=0.86 时
/// 残差 <0.5%），归一化保证 p(1)=1 准时落定。ζ<1 带轻微过冲——「到位还
/// 带一点回弹」，与零过冲的 [CriticallyDampedCurve]（第一批海报飞行用）
/// 互补：弹层/转场要弹性，飞行件要稳。
class UnderdampedSpringCurve extends Curve {
  const UnderdampedSpringCurve({required this.zeta, required this.response});

  /// 阻尼比：HUD 弹层 0.86、转场 0.92（数值借鉴 Marco Movie）。
  final double zeta;

  /// 自然周期（秒）：ω = 2π/response；动画时长 ≥ response 时曲线收敛。
  final double response;

  @override
  double transform(double t) {
    final omega = 2 * math.pi / response;
    // x = t·ω：把物理时间归一化成无量纲「ωt 积」，解在 x 域写作
    // p(x) = 1 - e^(-ζx)·(cos(ω_d x) + (ζ/ω_d)·sin(ω_d x))，ω_d=√(1-ζ²)。
    final x = t * omega;
    final wd = math.sqrt(1 - zeta * zeta);
    final decay = zeta / wd;
    // p(omega) 为 t=1 处原值，作分母归一化（与 CriticallyDampedCurve
    // 同一手法），保证 p(1)=1 准时落定。
    double p(double u) =>
        1 - math.exp(-zeta * u) * (math.cos(wd * u) + decay * math.sin(wd * u));
    return p(x) / p(omega);
  }
}

/// iOS 27 弹簧参数化（借鉴 SwiftUI `Spring(duration:bounce:)` 的参数化
/// 思路，只借公式，代码自写）：
///
/// - `durationSeconds`：视觉时长基准（秒），ω = 2π/duration；
/// - `bounce`：过冲量，0 = 临界阻尼、1 = 无阻尼，ζ = 1 − bounce；
/// - 换算（mass=1）：k = ω²，c = 2ζω。
///
/// 与 [UnderdampedSpringCurve] 的 (zeta, response) 是同一物理的两种写法，
/// 曲线路径与仿真路径（spring_transition.dart）共用同一组手感参数。
SpringDescription springFromDurationBounce({
  required double durationSeconds,
  required double bounce,
}) {
  final omega = 2 * math.pi / durationSeconds;
  final zeta = (1 - bounce).clamp(0.0, 1.0);
  return SpringDescription(
    mass: 1,
    stiffness: omega * omega,
    damping: 2 * zeta * omega,
  );
}

/// 弹簧仿真视界（秒）：settle = duration × (1.35 + bounce × 1.4)。
///
/// 正常参数下弹簧远早于此收敛；该视界只作兜底上界（如需限时截断仿真时用）。
double springSettleSeconds(double durationSeconds, double bounce) =>
    durationSeconds * (1.35 + bounce * 1.4);

/// 全局动效曲线令牌。
abstract final class MotionCurves {
  /// 入场减速（easeOutCubic 同族）。
  static const Curve standard = Cubic(0.33, 1, 0.68, 1);

  /// 强调转场（缓起急收）。
  static const Curve emphasized = Cubic(0.2, 0, 0, 1);

  /// 轻弹性按压回弹（轻微过冲）。
  static const Curve press = Cubic(0.34, 1.2, 0.64, 1);

  /// 退场加速。
  static const Curve exit = Curves.easeIn;

  /// 页面/播放器转场弹簧：ζ 对齐 Marco springPlayerTransition（0.92），
  /// response 收敛到 0.28s——路由动画窗口（≥260ms）内恰好落定。
  static const Curve pageTransition = UnderdampedSpringCurve(
    zeta: 0.92,
    response: 0.28,
  );

  /// HUD 弹层弹簧：对齐 Marco springHudPopup（ζ=0.86 / response 0.28s）。
  static const Curve hudPopup = UnderdampedSpringCurve(
    zeta: 0.86,
    response: 0.28,
  );
}

/// 动效环境开关。
abstract final class Motion {
  /// 测试环境（flutter test）：循环动画禁用、错峰入场静态渲染，
  /// 保证 pumpAndSettle 可收敛（与 home_carousel 的 FLUTTER_TEST 惯例同源）。
  static bool get inTest => Platform.environment.containsKey('FLUTTER_TEST');
}
