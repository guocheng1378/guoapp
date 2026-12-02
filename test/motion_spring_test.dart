import 'dart:async' show unawaited;
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:duanju_app/folme.dart';
import 'package:duanju_app/motion_tokens.dart';
import 'package:duanju_app/route_transition.dart';

/// 第三批弹簧化：Marco Movie 档位对齐与欠阻尼弹簧曲线契约。
///
/// 档位来源（Marco motion-tokens.json 原值）：
/// - springHudPopup：response=0.28 / ζ=0.86 → k≈503.55 / d≈38.60
/// - springPlayerTransition：response=0.42 / ζ=0.92 → k≈223.80 / d≈27.53
void main() {
  double zetaOf(SpringDescription s) =>
      s.damping / (2 * math.sqrt(s.stiffness * s.mass));

  test('HUD 弹层档位：k/d 与 ζ=0.86 对齐 Marco springHudPopup', () {
    expect(kHudPopupSpring.stiffness, closeTo(503.55, 0.01));
    expect(kHudPopupSpring.damping, closeTo(38.60, 0.01));
    expect(zetaOf(kHudPopupSpring), closeTo(0.86, 0.001));
  });

  test('播放器转场档位：k/d 与 ζ=0.92 对齐 Marco springPlayerTransition', () {
    expect(kPlayerTransitionSpring.stiffness, closeTo(223.80, 0.01));
    expect(kPlayerTransitionSpring.damping, closeTo(27.53, 0.01));
    expect(zetaOf(kPlayerTransitionSpring), closeTo(0.92, 0.001));
  });

  test('弹簧曲线端点：p(0)=0、p(1)=1（归一化准时落定）', () {
    for (final curve in [MotionCurves.hudPopup, MotionCurves.pageTransition]) {
      expect(curve.transform(0), 0.0);
      expect(curve.transform(1), closeTo(1.0, 1e-6));
    }
  });

  test('欠阻尼特性：ζ<1 档位带过冲，ζ 越小过冲越大', () {
    double maxOver(Curve curve) {
      var peak = 0.0;
      for (var i = 0; i <= 2000; i++) {
        peak = math.max(peak, curve.transform(i / 2000));
      }
      return peak;
    }

    // HUD（ζ=0.86）过冲约 0.5%；转场（ζ=0.92）过冲约 0.06%。
    expect(maxOver(MotionCurves.hudPopup), greaterThan(1.002));
    expect(maxOver(MotionCurves.pageTransition), greaterThan(1.0002));
    expect(
      maxOver(MotionCurves.pageTransition),
      lessThan(maxOver(MotionCurves.hudPopup)),
    );
  });

  testWidgets('页面转场接线：弹簧曲线下 push/pop 仍可 pumpAndSettle 收敛', (tester) async {
    final navKey = GlobalKey<NavigatorState>();
    await tester.pumpWidget(
      MaterialApp(
        navigatorKey: navKey,
        theme: ThemeData(
          pageTransitionsTheme: const PageTransitionsTheme(
            builders: <TargetPlatform, PageTransitionsBuilder>{
              TargetPlatform.android: FadeScalePageTransitionsBuilder(),
            },
          ),
        ),
        home: const Scaffold(body: Text('首页')),
      ),
    );
    unawaited(
      navKey.currentState!.push(
        MaterialPageRoute<void>(
          builder: (_) => const Scaffold(body: Text('详情')),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('详情'), findsOneWidget);
    // 弹簧过冲期透明度可能 >1，页面必须仍在上层树里（不被断言打断）。
    navKey.currentState!.pop();
    await tester.pumpAndSettle();
    expect(find.text('首页'), findsOneWidget);
  });
}
