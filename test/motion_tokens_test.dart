import 'package:duanju_app/motion_tokens.dart';
import 'package:flutter_test/flutter_test.dart';

/// 动效令牌契约测试：档位顺序、关键数值与弹簧曲线归一化。
///
/// 令牌收敛自五批动效散落的参数（2026-12-02），此后新增动效应优先
/// 复用本文件中的档位，不再散落硬编码时长。
void main() {
  group('MotionDurations 档位顺序', () {
    test('从微交互到强调动画单调递增', () {
      const tiers = [
        MotionDurations.micro,
        MotionDurations.quick,
        MotionDurations.dialog,
        MotionDurations.base,
        MotionDurations.page,
        MotionDurations.panel,
        MotionDurations.emphasized,
        MotionDurations.hero,
      ];
      for (var i = 0; i < tiers.length - 1; i++) {
        expect(
          tiers[i] <= tiers[i + 1],
          true,
          reason: '档位 $i (${tiers[i]}) 应不慢于 ${i + 1} (${tiers[i + 1]})',
        );
      }
    });

    test('关键档位数值', () {
      expect(MotionDurations.micro, const Duration(milliseconds: 120));
      expect(MotionDurations.quick, const Duration(milliseconds: 160));
      expect(MotionDurations.dialog, const Duration(milliseconds: 180));
      expect(MotionDurations.base, const Duration(milliseconds: 200));
      expect(MotionDurations.panel, const Duration(milliseconds: 280));
      expect(MotionDurations.hero, const Duration(milliseconds: 480));
    });

    test('转场专用档位对齐借鉴数值', () {
      // Marco Movie mobileSharedBounds / transitionEnter-Exit。
      expect(MotionDurations.posterFlightIn, const Duration(milliseconds: 400));
      expect(
        MotionDurations.posterFlightOut,
        const Duration(milliseconds: 360),
      );
      expect(MotionDurations.playerEnter, const Duration(milliseconds: 420));
      expect(MotionDurations.playerExit, const Duration(milliseconds: 300));
      // 门户降级档（scaleFadeFallback）。
      expect(
        MotionDurations.portalFallback,
        const Duration(milliseconds: 220),
      );
      expect(
        MotionDurations.portalFallbackFast,
        const Duration(milliseconds: 185),
      );
      expect(
        MotionDurations.portalFallbackExitFast,
        const Duration(milliseconds: 150),
      );
      // 减动效兜底。
      expect(MotionDurations.reducedMotion, const Duration(milliseconds: 150));
    });
  });

  group('弹簧曲线归一化', () {
    test('欠阻尼弹簧准时落定（p(1)=1）', () {
      const curve = UnderdampedSpringCurve(zeta: 0.86, response: 0.28);
      expect(curve.transform(0), 0);
      expect(curve.transform(1), moreOrLessEquals(1, epsilon: 1e-9));
      // ζ<1 应带过冲：峰值超过 1。
      var peak = 0.0;
      for (var i = 0; i <= 100; i++) {
        peak = peak > curve.transform(i / 100)
            ? peak
            : curve.transform(i / 100);
      }
      expect(peak, greaterThan(1.0), reason: '欠阻尼弹簧应有可见过冲');
    });

    test('临界阻尼曲线准时落定且零过冲', () {
      const curve = CriticallyDampedCurve(8.4);
      expect(curve.transform(0), 0);
      expect(curve.transform(1), moreOrLessEquals(1, epsilon: 1e-9));
      for (var i = 0; i <= 100; i++) {
        expect(curve.transform(i / 100), lessThanOrEqualTo(1.0000001),
            reason: '临界阻尼不应过冲');
      }
    });

    test('页面转场与 HUD 弹层档位', () {
      // ζ 对齐 Marco springPlayerTransition(0.92) / springHudPopup(0.86)。
      expect(MotionCurves.pageTransition, isA<UnderdampedSpringCurve>());
      final page = MotionCurves.pageTransition as UnderdampedSpringCurve;
      expect(page.zeta, 0.92);
      expect(MotionCurves.hudPopup, isA<UnderdampedSpringCurve>());
      final hud = MotionCurves.hudPopup as UnderdampedSpringCurve;
      expect(hud.zeta, 0.86);
    });
  });
}
