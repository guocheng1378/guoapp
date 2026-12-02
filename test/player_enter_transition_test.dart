import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:duanju_app/motion_tokens.dart';
import 'package:duanju_app/player_enter_transition.dart';
import 'package:duanju_app/player_speed_capsule.dart';

/// 第四批动效：影院门户转场档位解析、截图 pixelRatio 边界、快照释放幂等，
/// 以及倍速胶囊三态的测试环境契约。
void main() {
  group('PlayerEnterTransition.resolveMode 三档降级', () {
    test('减动效永远优先 → 线性交叉淡化', () {
      expect(
        PlayerEnterTransition.resolveMode(
          reduceMotion: true,
          hasShaderProgram: true,
          hasBackdropImage: true,
        ),
        PlayerEnterMode.reducedCrossFade,
      );
    });

    test('缺截图或无着色器 → 缩放淡化兜底', () {
      expect(
        PlayerEnterTransition.resolveMode(
          reduceMotion: false,
          hasShaderProgram: true,
          hasBackdropImage: false,
        ),
        PlayerEnterMode.scaleFadeFallback,
      );
      expect(
        PlayerEnterTransition.resolveMode(
          reduceMotion: false,
          hasShaderProgram: false,
          hasBackdropImage: true,
        ),
        PlayerEnterMode.scaleFadeFallback,
      );
    });

    test('快速档（Windows / 会话闩锁）→ 缩放淡化兜底', () {
      expect(
        PlayerEnterTransition.resolveMode(
          reduceMotion: false,
          hasShaderProgram: true,
          hasBackdropImage: true,
          preferFast: true,
        ),
        PlayerEnterMode.scaleFadeFallback,
      );
      expect(
        PlayerEnterTransition.resolveMode(
          reduceMotion: false,
          hasShaderProgram: true,
          hasBackdropImage: true,
          useFastWindowsMode: true,
        ),
        PlayerEnterMode.scaleFadeFallback,
      );
    });

    test('着色器 + 截图齐备 → 完整门户档', () {
      expect(
        PlayerEnterTransition.resolveMode(
          reduceMotion: false,
          hasShaderProgram: true,
          hasBackdropImage: true,
        ),
        PlayerEnterMode.shaderPortal,
      );
    });

    test('各档位时长契约', () {
      expect(
        PlayerEnterTransition.enterDurationFor(PlayerEnterMode.shaderPortal),
        MotionDurations.playerEnter,
      );
      expect(
        PlayerEnterTransition.exitDurationFor(PlayerEnterMode.shaderPortal),
        MotionDurations.playerExit,
      );
      // 降级二：进 220ms / 出 220ms；Windows 快速档 185/150ms。
      expect(
        PlayerEnterTransition.enterDurationFor(
          PlayerEnterMode.scaleFadeFallback,
        ),
        const Duration(milliseconds: 220),
      );
      expect(
        PlayerEnterTransition.enterDurationFor(
          PlayerEnterMode.scaleFadeFallback,
          useFastWindowsMode: true,
        ),
        const Duration(milliseconds: 185),
      );
      expect(
        PlayerEnterTransition.exitDurationFor(
          PlayerEnterMode.scaleFadeFallback,
          useFastWindowsMode: true,
        ),
        const Duration(milliseconds: 150),
      );
      expect(
        PlayerEnterTransition.enterDurationFor(
          PlayerEnterMode.reducedCrossFade,
        ),
        MotionDurations.reducedMotion,
      );
    });
  });

  group('computeCapturePixelRatio 有界截图', () {
    test('小屏直接用设备 pixelRatio', () {
      // 300×400 屏最长边 400lp：1280/400=3.2 > 3.0，不触发上限。
      expect(
        PlayerEnterTransition.computeCapturePixelRatio(
          logicalSize: const Size(300, 400),
          devicePixelRatio: 3.0,
        ),
        3.0,
      );
    });

    test('大屏压到最长边不超过上限', () {
      // 1280 / 1280 = 1.0：最长边 1280lp 的屏在 dpr=2 下被压到 1.0。
      expect(
        PlayerEnterTransition.computeCapturePixelRatio(
          logicalSize: const Size(1280, 800),
          devicePixelRatio: 2.0,
        ),
        1.0,
      );
    });

    test('非法 pixelRatio 回退 1.0', () {
      expect(
        PlayerEnterTransition.computeCapturePixelRatio(
          logicalSize: const Size(390, 844),
          devicePixelRatio: double.nan,
        ),
        1.0,
      );
      expect(
        PlayerEnterTransition.computeCapturePixelRatio(
          logicalSize: const Size(390, 844),
          devicePixelRatio: -1,
        ),
        1.0,
      );
    });

    test('非法逻辑尺寸回退 min(dpr, 1)', () {
      expect(
        PlayerEnterTransition.computeCapturePixelRatio(
          logicalSize: Size.zero,
          devicePixelRatio: 3.0,
        ),
        1.0,
      );
    });
  });

  group('PlayerEnterSnapshot 释放幂等', () {
    test('dispose 可重复调用，之后 getter 全部失效', () {
      final image = _makeTestImage();
      final snapshot = PlayerEnterSnapshot(
        backdropImage: image,
        ownsBackdrop: true,
      );
      expect(snapshot.hasBackdrop, isTrue);
      expect(snapshot.isDisposed, isFalse);

      snapshot.dispose();
      expect(snapshot.isDisposed, isTrue);
      expect(snapshot.hasBackdrop, isFalse);
      expect(snapshot.backdropImage, isNull);
      expect(snapshot.posterImage, isNull);

      // 第二次 dispose 不抛异常（幂等）；纹理已由快照释放，不再手动 dispose。
      snapshot.dispose();
      expect(snapshot.isDisposed, isTrue);
    });

    test('不拥有所有权时不释放纹理，仅解除引用', () {
      final image = _makeTestImage();
      final snapshot = PlayerEnterSnapshot(
        backdropImage: image,
        ownsBackdrop: false,
      );
      snapshot.dispose();
      expect(snapshot.isDisposed, isTrue);
      expect(snapshot.backdropImage, isNull);
      // 所有权在调用方：这里手动释放，验证纹理未被快照提前销毁。
      image.dispose();
    });
  });

  group('PlayerSpeedCapsule 三态渲染', () {
    Future<void> pumpCapsule(
      WidgetTester tester, {
      required SpeedCapsuleMode mode,
      VoidCallback? onUnlockTap,
    }) {
      return tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Align(
              alignment: Alignment.topCenter,
              child: PlayerSpeedCapsule(
                mode: mode,
                speed: 2.0,
                onUnlockTap: onUnlockTap,
              ),
            ),
          ),
        ),
      );
    }

    testWidgets('hidden 不渲染任何内容', (tester) async {
      await pumpCapsule(tester, mode: SpeedCapsuleMode.hidden);
      // 组件壳仍在树里，但内部返回 SizedBox.shrink：任何档位样式都不出现。
      expect(
        find.byKey(const Key('player-speed-boosting-capsule')),
        findsNothing,
      );
      expect(
        find.byKey(const Key('player-speed-locked-capsule')),
        findsNothing,
      );
    });

    testWidgets('boosting 渲染大号倍速标签与档位圆点', (tester) async {
      await pumpCapsule(tester, mode: SpeedCapsuleMode.boosting);
      expect(find.byKey(const Key('player-speed-boosting-capsule')), findsOneWidget);
      // 大号速度标签：整数倍速省小数（2.0 → "2"）。
      expect(find.text('2×'), findsOneWidget);
      // 默认三档圆点指示器全部渲染（新档位表 1.5/3/6）。
      expect(find.byKey(const Key('player-speed-detent-dot-0')), findsOneWidget);
      expect(find.byKey(const Key('player-speed-detent-dot-1')), findsOneWidget);
      expect(find.byKey(const Key('player-speed-detent-dot-2')), findsOneWidget);
      expect(find.text('左右滑调速'), findsOneWidget);
    });

    testWidgets('lockReady 渲染强调样式与锁定提示', (tester) async {
      await pumpCapsule(tester, mode: SpeedCapsuleMode.lockReady);
      expect(
        find.byKey(const Key('player-speed-lock-ready-capsule')),
        findsOneWidget,
      );
      expect(find.text('松手即可锁定 2×'), findsOneWidget);
    });

    testWidgets('locked 渲染紧凑胶囊，点按触发恢复回调', (tester) async {
      var unlocked = false;
      await pumpCapsule(
        tester,
        mode: SpeedCapsuleMode.locked,
        onUnlockTap: () => unlocked = true,
      );
      expect(
        find.byKey(const Key('player-speed-locked-capsule')),
        findsOneWidget,
      );
      expect(find.text('2× 锁定中 · 点击恢复'), findsOneWidget);
      await tester.tap(find.byKey(const Key('player-speed-locked-capsule')));
      expect(unlocked, isTrue);
    });

    test('formatSpeed 整数省小数，非整数保留精度', () {
      expect(PlayerSpeedCapsule.formatSpeed(2.0), '2');
      expect(PlayerSpeedCapsule.formatSpeed(6.0), '6');
      expect(PlayerSpeedCapsule.formatSpeed(1.25), '1.25');
      expect(PlayerSpeedCapsule.formatSpeed(1.5), '1.5');
    });
  });
}

/// 造一张 1×1 测试纹理（PictureRecorder → toImageSync）。
ui.Image _makeTestImage() {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  canvas.drawRect(
    const Rect.fromLTWH(0, 0, 1, 1),
    Paint()..color = const Color(0xFF000000),
  );
  final picture = recorder.endRecording();
  final image = picture.toImageSync(1, 1);
  picture.dispose();
  return image;
}
