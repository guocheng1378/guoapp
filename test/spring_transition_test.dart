import 'package:duanju_app/motion_tokens.dart';
import 'package:duanju_app/spring_transition.dart';
import 'package:flutter/material.dart';
import 'package:flutter/physics.dart';
import 'package:flutter_test/flutter_test.dart';

/// 弹簧中断续传（spring_transition.dart）与 iOS27 参数化换算的单测。
void main() {
  group('iOS27 弹簧参数化换算', () {
    test('HUD 弹层档与 folme.dart kHudPopupSpring 等价', () {
      // duration 0.28s / bounce 0.14 → ω=2π/0.28≈22.44，k=ω²≈503.55，
      // d=2·0.86·ω≈38.60（与 folme.dart 注释里的换算值一致）。
      final spring = springFromDurationBounce(
        durationSeconds: 0.28,
        bounce: 0.14,
      );
      expect(spring.mass, 1);
      expect(spring.stiffness, closeTo(503.55, 0.01));
      expect(spring.damping, closeTo(38.60, 0.01));
    });

    test('bounce=0 退化为临界阻尼（d = 2ω）', () {
      final spring = springFromDurationBounce(
        durationSeconds: 0.3,
        bounce: 0,
      );
      final omega = 2 * 3.141592653589793 / 0.3;
      expect(spring.damping, closeTo(2 * omega, 1e-9));
      // 临界阻尼判据：d² = 4k（mass=1）。
      expect(
        spring.damping * spring.damping,
        closeTo(4 * spring.stiffness, 1e-6),
      );
    });

    test('settle 视界：duration × (1.35 + bounce × 1.4)', () {
      expect(springSettleSeconds(0.28, 0.14), closeTo(0.43288, 1e-9));
      expect(springSettleSeconds(0.2, 0), closeTo(0.27, 1e-9));
    });
  });

  group('弹簧中断续传数值', () {
    test('中断反向：续跳初速 == 打断时刻速度，且初段不瞬间掉头', () {
      final spring = springFromDurationBounce(
        durationSeconds: 0.28,
        bounce: 0.14,
      );
      // sim A：0 → 1 的入场弹簧，在 t=0.08s 处被打断。
      final simA = SpringSimulation(spring, 0, 1, 0);
      const tBreak = 0.08;
      final x = simA.x(tBreak);
      final v = simA.dx(tBreak);
      expect(x, inExclusiveRange(0, 1));
      expect(v, greaterThan(0));

      // sim B：反转目标（1 → 0），从打断位置与速度续跳——
      // 与 SpringTransition._animateTo 的调用方式一致。
      final simB = SpringSimulation(spring, x, 0, v);
      expect(simB.dx(0), closeTo(v, 1e-9));
      // 初段仍沿原方向运动（先减速再折返），速度没有瞬间变号。
      expect(simB.x(0.002), greaterThan(x));
      // 足够长时间后收敛到目标 0。
      expect(simB.x(2), closeTo(0, 1e-3));
      expect(simB.dx(2).abs(), lessThan(1e-3));
    });
  });

  group('SpringTransition 组件', () {
    testWidgets('测试环境镜像路由数值：弹层随路由进出场，无异常', (tester) async {
      const probeKey = ValueKey('spring-probe');
      late BuildContext hostContext;
      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) {
              hostContext = context;
              return const SizedBox.shrink();
            },
          ),
        ),
      );
      final routeFuture = showGeneralDialog<void>(
        context: hostContext,
        transitionDuration: MotionDurations.panel,
        transitionBuilder: (context, animation, _, child) {
          return SpringTransition(
            animation: animation,
            duration: MotionDurations.panel,
            // 用 FadeTransition 承接进度：逐帧值由动画本身驱动（与生产
            // 用法一致），测试直接读 opacity.value，不依赖重建时机。
            builder: (context, progress) => FadeTransition(
              key: probeKey,
              opacity: progress,
              child: const Text('面板'),
            ),
          );
        },
        pageBuilder: (_, _, _) => const SizedBox.shrink(),
      );
      double progress() => tester
          .widget<FadeTransition>(find.byKey(probeKey))
          .opacity
          .value;
      await tester.pump(); // forward 开始
      await tester.pump(const Duration(milliseconds: 120));
      expect(find.text('面板'), findsOneWidget);
      expect(progress(), greaterThan(0.9));
      // 欠阻尼弹簧在峰值附近带轻微过冲（>1，透明度侧被钳制），属预期。
      expect(progress(), lessThan(1.05));

      await tester.pump(const Duration(milliseconds: 300));
      expect(progress(), closeTo(1, 1e-6));

      // 反向关闭：进度沿曲线回落，不瞬间跳 0（重阻尼曲线前段停在峰值
      // 附近属正常形状，随后加速回落）。
      Navigator.of(hostContext).pop();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 60));
      expect(progress(), greaterThan(0.9));
      await tester.pump(const Duration(milliseconds: 200));
      expect(progress(), lessThan(0.6));
      // 路由退场完成后探针随树卸载。
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.byKey(probeKey), findsNothing);
      await routeFuture;
    });
  });
}
