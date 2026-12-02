import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:duanju_app/motion_tokens.dart';
import 'package:duanju_app/poster_transition.dart';

void main() {
  group('CriticallyDampedCurve（临界阻尼归一化弹簧）', () {
    test('端点：p(0)=0、p(1)=1（归一化保证准时落定）', () {
      for (final omega in const [8.4, 9.0]) {
        final curve = CriticallyDampedCurve(omega);
        expect(curve.transform(0), moreOrLessEquals(0));
        expect(curve.transform(1), moreOrLessEquals(1));
      }
    });

    test('单调不减且零过冲（0≤p≤1）', () {
      final curve = CriticallyDampedCurve(8.4);
      var prev = -1.0;
      for (var i = 0; i <= 100; i++) {
        final v = curve.transform(i / 100);
        expect(v, inInclusiveRange(0, 1), reason: 't=${i / 100}');
        expect(v, greaterThanOrEqualTo(prev), reason: 't=${i / 100}');
        prev = v;
      }
    });
  });

  testWidgets('push→pop 全流程：飞行进度收敛、dockHidden 置位/复位、源卡过阈值隐藏', (tester) async {
    final sourceKey = GlobalKey(debugLabel: 'source');
    final heroKey = GlobalKey(debugLabel: 'hero');
    final sheetKey = GlobalKey(debugLabel: 'sheet');
    final dockKey = GlobalKey(debugLabel: 'dock');

    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => Scaffold(
            body: Stack(
              children: [
                // 源卡：PosterFlightHider 包裹，飞行中过阈值应隐藏本体。
                Center(
                  child: PosterFlightHider(
                    posterKey: sourceKey,
                    child: KeyedSubtree(
                      key: sourceKey,
                      child: SizedBox(
                        width: 100,
                        height: 150,
                        child: ColoredBox(color: Colors.red),
                      ),
                    ),
                  ),
                ),
                // Dock 替身：转场取景键的落点。
                Align(
                  alignment: Alignment.bottomCenter,
                  child: SizedBox(
                    key: dockKey,
                    width: 300,
                    height: 60,
                    child: ColoredBox(color: Colors.blue),
                  ),
                ),
              ],
            ),
            floatingActionButton: FloatingActionButton(
              onPressed: () {
                pushPosterTransition<void>(
                  context: context,
                  sourceKey: sourceKey,
                  targets: PosterTransitionTargets(
                    heroKey: heroKey,
                    sheetKey: sheetKey,
                  ),
                  posterBuilder: (_) => const ColoredBox(color: Colors.red),
                  dockKey: dockKey,
                  dockCopyBuilder: (_) => const ColoredBox(color: Colors.blue),
                  builder: (_) => Scaffold(
                    body: Stack(
                      children: [
                        Align(
                          alignment: Alignment.topLeft,
                          child: SizedBox(
                            key: heroKey,
                            width: 100,
                            height: 150,
                          ),
                        ),
                        Align(
                          alignment: Alignment.topRight,
                          child: SizedBox(
                            key: sheetKey,
                            width: 200,
                            height: 48,
                          ),
                        ),
                      ],
                    ),
                  ),
                );
              },
            ),
          ),
        ),
      ),
    );

    await tester.tap(find.byType(FloatingActionButton));
    await tester.pump();
    // 飞行 60ms（400ms 档的 15%）：进度已过 3.5% 阈值。
    await tester.pump(const Duration(milliseconds: 60));
    expect(PosterTransitionSignal.progress, greaterThan(0.035));
    expect(PosterTransitionSignal.dockHidden.value, isTrue);
    // 源卡本体已隐藏（防重影），但 maintainSize 保持占位。
    final hider = find.byType(PosterFlightHider);
    final visibility = tester.widget<Visibility>(
      find.descendant(of: hider, matching: find.byType(Visibility)),
    );
    expect(visibility.visible, isFalse);

    // 进入动画落定：进度精确到 1（归一化），Dock 仍让位。
    await tester.pumpAndSettle();
    expect(PosterTransitionSignal.progress, moreOrLessEquals(1));
    expect(PosterTransitionSignal.dockHidden.value, isTrue);

    // 返回：反向收拢，落定后信号全部复位。
    tester.state<NavigatorState>(find.byType(Navigator)).pop();
    await tester.pump();
    await tester.pumpAndSettle();
    expect(PosterTransitionSignal.dockHidden.value, isFalse);
    expect(PosterTransitionSignal.progress, moreOrLessEquals(0));
    // 源卡本体恢复可见。
    final restored = tester.widget<Visibility>(
      find.descendant(of: hider, matching: find.byType(Visibility)),
    );
    expect(restored.visible, isTrue);
  });

  testWidgets('飞行层生命周期：进入落定即撤下、返回动画再挂回、不悬浮在后续路由上', (tester) async {
    final sourceKey = GlobalKey(debugLabel: 'source');
    final heroKey = GlobalKey(debugLabel: 'hero');
    // 飞行件探针：只在飞行层里出现，用于断言其挂载/撤下时机。
    const flightProbe = Key('flight-probe');

    late BuildContext homeContext;
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) {
            homeContext = context;
            return Scaffold(
              body: Center(
                child: PosterFlightHider(
                  posterKey: sourceKey,
                  child: KeyedSubtree(
                    key: sourceKey,
                    child: SizedBox(
                      width: 100,
                      height: 150,
                      child: ColoredBox(color: Colors.red),
                    ),
                  ),
                ),
              ),
            );
          },
        ),
      ),
    );

    Navigator.of(homeContext).push(
      PosterTransitionRoute<void>(
        sourceKey: sourceKey,
        targets: PosterTransitionTargets(heroKey: heroKey),
        posterBuilder: (_) => const SizedBox(key: flightProbe),
        builder: (_) => Scaffold(
          body: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(key: heroKey, width: 100, height: 150),
          ),
        ),
      ),
    );

    // 飞行中：飞行件在层上。
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 60));
    expect(find.byKey(flightProbe), findsOneWidget);

    // 进入落定：飞行件必须撤下（头图本体接管），否则会悬浮在之后
    // 推入的路由（如播放器）之上，形成「海报贴死」漏贴。
    await tester.pumpAndSettle();
    expect(find.byKey(flightProbe), findsNothing);

    // 再推一层普通路由（模拟播放器），飞行件不得重新出现。
    final navigator = tester.state<NavigatorState>(find.byType(Navigator));
    navigator.push(
      MaterialPageRoute<void>(
        builder: (_) => const Scaffold(body: SizedBox.shrink()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(flightProbe), findsNothing);

    // 回到详情：覆盖路由的推入/弹出都不改变详情已落定的动画状态，
    // 飞行件不得重新出现。
    navigator.pop();
    await tester.pump();
    await tester.pumpAndSettle();
    expect(find.byKey(flightProbe), findsNothing);

    // 再 pop 详情：反向动画一开始飞行件重新挂载，落定后再次撤下、
    // 进度复位。
    navigator.pop();
    await tester.pump();
    expect(find.byKey(flightProbe), findsOneWidget);
    await tester.pumpAndSettle();
    expect(find.byKey(flightProbe), findsNothing);
    expect(PosterTransitionSignal.progress, moreOrLessEquals(0));
  });
}
