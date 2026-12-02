import 'dart:async';

import 'package:duanju_app/player_interactions.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:media_kit/media_kit.dart';

import 'player_fixtures.dart';

/// 第五批倍速对齐 HGhubX 的契约测试：横向换档（1.5/3/6，反向从转向点
/// 重算）、顶部 36% 区域锁定（区外滑入即待锁、区内起手需上移、松手在区内
/// 才落锁）、斜滑换档，以及连点快进组合窗（同侧 650ms 累计、换侧重计）。
PlayerInteractions _build(Player player, {double baseSpeed = 1}) {
  return PlayerInteractions(
    player: player,
    available: () => true,
    baseSpeed: () => baseSpeed,
    onTogglePlayback: () {},
  );
}

PointerDownEvent _down(Offset pos) => PointerDownEvent(
      pointer: 1,
      kind: PointerDeviceKind.touch,
      buttons: kPrimaryButton,
      position: pos,
    );

void main() {
  test('长按起步 3 倍速；滑入顶部区松手锁定，轻点恢复原速', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      // 视图 400x800：锁定区为顶部 288px。
      interactions.pointerDown(_down(const Offset(200, 400)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      async.flushMicrotasks();
      expect(interactions.boosting, true, reason: '按满 350ms 应进入倍速');
      expect(player.state.rate, 3, reason: '默认从 3.0 档起步');

      // 上滑进顶部区（dy 200 < 288）：进入「松手锁定」待锁态。
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(200, 200),
      ));
      expect(interactions.boosting, true, reason: '倍速期间的移动不再取消倍速');

      // 松手点仍在区内：落锁，倍速保持当前档位。
      interactions.pointerUp(const PointerUpEvent(
        pointer: 1,
        position: Offset(200, 200),
      ));
      expect(interactions.speedLocked, true);
      expect(player.state.rate, 3, reason: '锁定后倍速保持');

      // 轻点恢复：先回 1.5 再回 1（与长按松手同一套回落曲线）。
      interactions.restoreFromLock();
      async.elapse(const Duration(milliseconds: 200));
      async.flushMicrotasks();
      expect(player.state.rate, 1);
      expect(interactions.speedLocked, false);
    });
  });

  test('原速已达 3 倍时，长按从 6 档起步', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player, baseSpeed: 3);
      addTearDown(interactions.dispose);

      interactions.pointerDown(_down(const Offset(200, 400)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      async.flushMicrotasks();
      expect(player.state.rate, 6, reason: '原速即为 3.0 时从 6.0 起步');
    });
  });

  test('横向滑动换档：右滑升档、到顶后反向从极值点重算', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      interactions.pointerDown(_down(const Offset(200, 400)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      async.flushMicrotasks();

      // 右滑 40px（≥ 一格 28px）：升到 6（顶档）。
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(240, 400),
      ));
      async.flushMicrotasks();
      expect(player.state.rate, 6);
      // 胶囊取值必须跟随实际档位（回归：曾写死 2.0/固定下标，胶囊不动）。
      expect(interactions.boostSpeed, 6);
      expect(interactions.activeSpeedStep, 2);
      expect(interactions.speedDetents, const [1.5, 3, 6]);

      // 再滑 40px：已到顶，保持 6 倍。
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(280, 400),
      ));
      async.flushMicrotasks();
      expect(player.state.rate, 6);
      expect(interactions.boostSpeed, 6);
      expect(interactions.activeSpeedStep, 2);

      // 反向滑回峰左侧 28px：从转向点（极值 280）重算，降一档到 3，
      // 不要求先退回上次换档位置。
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(252, 400),
      ));
      async.flushMicrotasks();
      expect(player.state.rate, 3);
    });
  });

  test('斜滑（横向为主）同样计入换档位移', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      interactions.pointerDown(_down(const Offset(200, 400)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      async.flushMicrotasks();

      // 右上斜滑：横向 40、纵向 10，横向为主 → 换档到 6（顶档）。
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(240, 390),
      ));
      async.flushMicrotasks();
      expect(player.state.rate, 6);
    });
  });

  test('区内起手需主动上移约 8dp，原地长按松手不锁定', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      // 起手就在锁定区内（dy 100 < 288）。
      interactions.pointerDown(_down(const Offset(200, 100)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      async.flushMicrotasks();

      // 仅上移 4px（< 8dp）：不进入待锁，松手照常回落。
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(200, 96),
      ));
      interactions.pointerUp(const PointerUpEvent(
        pointer: 1,
        position: Offset(200, 96),
      ));
      async.elapse(const Duration(milliseconds: 200));
      async.flushMicrotasks();
      expect(interactions.speedLocked, false);
      expect(player.state.rate, 1, reason: '原地长按松手不锁定');

      // 重新长按并上移 10px（≥ 8dp）：待锁成立，区内松手落锁。
      interactions.pointerDown(_down(const Offset(200, 100)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      async.flushMicrotasks();
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(200, 90),
      ));
      interactions.pointerUp(const PointerUpEvent(
        pointer: 1,
        position: Offset(200, 90),
      ));
      expect(interactions.speedLocked, true);
    });
  });

  test('待锁后滑出区外松手不锁定，回落原速', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      interactions.pointerDown(_down(const Offset(200, 400)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      async.flushMicrotasks();

      // 上滑进区待锁 → 回拖出区（低于起手参考点，接近态解除）→ 松手。
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(200, 200),
      ));
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(200, 390),
      ));
      interactions.pointerUp(const PointerUpEvent(
        pointer: 1,
        position: Offset(200, 390),
      ));
      async.elapse(const Duration(milliseconds: 200));
      async.flushMicrotasks();
      expect(interactions.speedLocked, false, reason: '滑出区外松手不落锁');
      expect(player.state.rate, 1);
    });
  });

  test('长按倍速：未滑动直接松手照常恢复原速（回归保护）', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      interactions.pointerDown(_down(const Offset(200, 400)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      interactions.pointerUp(const PointerUpEvent(
        pointer: 1,
        position: Offset(200, 400),
      ));
      async.elapse(const Duration(milliseconds: 200));
      async.flushMicrotasks();
      expect(interactions.speedLocked, false);
      expect(player.state.rate, 1, reason: '没有锁定就松手，必须回落原速');
    });
  });

  test('打断清锁：锁定中收到 cancel 直接回原速', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      unawaited(player.play());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      interactions.pointerDown(_down(const Offset(200, 400)),
          swipeEnabled: true, width: 400, height: 800);
      async.elapse(const Duration(milliseconds: 350));
      interactions.pointerMove(const PointerMoveEvent(
        pointer: 1,
        position: Offset(200, 200),
      ));
      interactions.pointerUp(const PointerUpEvent(
        pointer: 1,
        position: Offset(200, 200),
      ));
      expect(interactions.speedLocked, true);

      interactions.cancel(GestureInterruptReason.episodeSwitch);
      async.flushMicrotasks();
      expect(interactions.speedLocked, false, reason: '切集等打断必须退出锁定');
      expect(player.state.rate, 1, reason: '打断后倍速回原速，不留悬空状态');
    });
  });

  test('连点快进：同侧 650ms 内逐次累计，换侧重新计数', () {
    final player = Player(platformPlayer: ScriptedPlayer());
    final interactions = _build(player);
    addTearDown(interactions.dispose);

    expect(interactions.registerMultiTap(forward: true), 10);
    expect(interactions.registerMultiTap(forward: true), 20);
    expect(interactions.registerMultiTap(forward: true), 30);
    expect(interactions.registerMultiTap(forward: false), 10,
        reason: '换侧说明用户想往回退，累计从一步重新开始');
  });

  test('连点窗口到期后重新从一步计起', () {
    FakeAsync().run((async) {
      final player = Player(platformPlayer: ScriptedPlayer());
      final interactions = _build(player);
      addTearDown(interactions.dispose);

      expect(interactions.registerMultiTap(forward: true), 10);
      async.elapse(const Duration(milliseconds: 700));
      expect(interactions.registerMultiTap(forward: true), 10,
          reason: '超出 650ms 组合窗视作新一轮连点');
    });
  });
}
