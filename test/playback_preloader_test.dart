// 片尾预热下一集的预加载器单测：覆盖首载早触发、就绪早退、
// 过期后窗外不重签、片尾窗口内重签、身份变更重置与失败静默重试。
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:duanju_app/core_bridge.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/playback_preloader.dart';

// 只覆写预加载相关的三个方法，其余抽象成员走 no-op 占位。
class _FakeRepository extends AppRepository {
  // plan 与 fail 通过字段赋值（测试中途可改），不走构造参数。
  PlaybackPlan? plan;
  bool fail = false;
  int preloadCount = 0;
  final List<String> released = [];

  @override
  Future<void> initialize() async {}

  @override
  Future<CatalogPage> catalog(
    String source, {
    int page = 1,
    String query = '',
    String category = '',
    String sort = '',
    bool force = false,
  }) async => CatalogPage(const []);

  @override
  Future<CatalogPage> cached(String source, {String category = ''}) async =>
      CatalogPage(const []);

  @override
  Future<String> cover(Drama drama, {bool force = false}) async => '';

  @override
  Future<DramaDetail> detail(Drama drama) async =>
      DramaDetail(drama, const []);

  @override
  Future<PlaybackPlan> resolve(
    Drama drama,
    Episode episode, {
    int quality = 0,
  }) async => _plan();

  @override
  Future<PlaybackPlan> fallback(PlaybackPlan current) async => current;

  @override
  Future<PlaybackPlan> selectPlayback(PlaybackPlan current, int route) async =>
      current;

  @override
  Future<void> cancelPlayback() async {}

  @override
  Future<PlaybackPlan?> preload(
    Drama drama,
    Episode episode, {
    int quality = 0,
    bool online = false,
  }) async {
    preloadCount++;
    if (fail) throw AppFailure('解析失败');
    return plan;
  }

  @override
  Future<void> release(String session) async {
    released.add(session);
  }
}

Drama _drama() => Drama(id: 'd1', source: 'demo', title: '测试剧');

Episode _episode(int number) =>
    Episode({'id': 'ep$number', 'title': '第$number集'}, number);

PlaybackPlan _plan({String session = 's1'}) => PlaybackPlan(
  url: 'https://example.com/next.m3u8',
  session: session,
  prefetchedBytes: 2048,
);

void main() {
  test('首载早触发：开播即准备，1.5 秒后取得就绪计划，take 秒切', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 1, 12);
      final repo = _FakeRepository()..plan = _plan();
      final preloader = PlaybackPreloader(repo, now: () => now);
      addTearDown(preloader.dispose);

      // 首次准备不受片尾窗口限制：进度任意位置都放行。
      expect(
        preloader.shouldPrepare(durationMs: 45 * 60000, positionMs: 3000),
        isTrue,
      );
      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(preloader.hasReady, isTrue);
      expect(preloader.attempted, isTrue);
      expect(repo.preloadCount, 1);

      final taken = preloader.take(_drama(), _episode(2));
      expect(taken?.url, 'https://example.com/next.m3u8');
      // take 消费后再取为空（计划交给播放器使用，不走 release）。
      expect(preloader.take(_drama(), _episode(2)), isNull);
    });
  });

  test('就绪早退：hasReady 期间 shouldPrepare 恒为假，不重复准备', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 1, 12);
      final repo = _FakeRepository()..plan = _plan();
      final preloader = PlaybackPreloader(repo, now: () => now);
      addTearDown(preloader.dispose);

      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(repo.preloadCount, 1);

      // 凭证有效期内（2 分钟）反复同步都不该再发起准备。
      for (final positionMs in [3000, 60000, 110000]) {
        expect(
          preloader.shouldPrepare(
            durationMs: 45 * 60000,
            positionMs: positionMs,
          ),
          isFalse,
          reason: 'position=$positionMs',
        );
      }
      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(repo.preloadCount, 1, reason: '就绪期间 prepare 不应重签');
    });
  });

  test('过期后窗外不重签：长视频整集只解析+预取一次', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 1, 12);
      final repo = _FakeRepository()..plan = _plan();
      final preloader = PlaybackPreloader(repo, now: () => now);
      addTearDown(preloader.dispose);

      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(preloader.hasReady, isTrue);

      // 播到 5 分钟，凭证早已过期（2 分钟有效期）。
      now = now.add(const Duration(minutes: 5));
      expect(preloader.hasReady, isFalse);
      // 45 分钟片子的片尾窗口是 18 秒：剩 40 分钟远在窗外，不重签。
      expect(
        preloader.shouldPrepare(durationMs: 45 * 60000, positionMs: 300000),
        isFalse,
      );
      // 过期未重签时状态文案表达「片尾会自动重备」。
      expect(preloader.status, '下一集已就绪，片尾自动重备');
    });
  });

  test('片尾窗口内重签：剩余时间进入 min(18s, 一半时长) 后放行', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 1, 12);
      final repo = _FakeRepository()..plan = _plan(session: 's2');
      final preloader = PlaybackPreloader(repo, now: () => now);
      addTearDown(preloader.dispose);

      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      now = now.add(const Duration(minutes: 5));

      // 45 分钟片子：剩 17 秒已进 18 秒窗口，放行重签。
      final remainingMs = 17 * 1000;
      expect(
        preloader.shouldPrepare(
          durationMs: 45 * 60000,
          positionMs: 45 * 60000 - remainingMs,
        ),
        isTrue,
      );
      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(repo.preloadCount, 2);
      expect(preloader.hasReady, isTrue);

      // 重签的计划也过期后，再看短剧窗口：90 秒取 min(18s, 一半时长)=18
      // 秒，剩 15 秒已进窗口。
      now = now.add(const Duration(minutes: 3));
      expect(
        preloader.shouldPrepare(durationMs: 90000, positionMs: 75000),
        isTrue,
      );
      // 更短的 20 秒视频窗口只有一半时长=10 秒：剩 12 秒还在窗外。
      expect(
        preloader.shouldPrepare(durationMs: 20000, positionMs: 8000),
        isFalse,
      );
    });
  });

  test('身份变更重置：换下一集后窗口门控重新计数', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 1, 12);
      final repo = _FakeRepository()..plan = _plan();
      final preloader = PlaybackPreloader(repo, now: () => now);
      addTearDown(preloader.dispose);

      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      now = now.add(const Duration(minutes: 5));
      expect(preloader.attempted, isTrue);

      // 切到第 3 集后，下一集变成第 4 集：新身份从未尝试过，照常早触发。
      preloader.prepare(_drama(), _episode(4));
      expect(preloader.attempted, isFalse);
      expect(
        preloader.shouldPrepare(durationMs: 45 * 60000, positionMs: 300000),
        isTrue,
      );
      async.elapse(const Duration(milliseconds: 1600));
      expect(repo.preloadCount, 2);
    });
  });

  test('失败静默重试：失败计入尝试，窗外不重试，片尾窗口内按 30 秒节奏重试', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 1, 12);
      final repo = _FakeRepository()..fail = true;
      final preloader = PlaybackPreloader(repo, now: () => now);
      addTearDown(preloader.dispose);

      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(preloader.error, contains('解析失败'));
      expect(preloader.attempted, isTrue);
      expect(preloader.status, '下一集预加载暂不可用，切集时会重新获取');

      // 窗外即使过了 30 秒重试间隔也不重试（失败也算已尝试）。
      now = now.add(const Duration(seconds: 31));
      expect(
        preloader.shouldPrepare(durationMs: 45 * 60000, positionMs: 300000),
        isFalse,
      );

      // 进片尾窗口后放行；仓库恢复后重试成功。
      repo.fail = false;
      repo.plan = _plan(session: 's3');
      final remainingMs = 10 * 1000;
      expect(
        preloader.shouldPrepare(
          durationMs: 45 * 60000,
          positionMs: 45 * 60000 - remainingMs,
        ),
        isTrue,
      );
      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(repo.preloadCount, 2);
      expect(preloader.hasReady, isTrue);
      expect(preloader.error, isEmpty);
    });
  });

  test('中途 pause 取消的尝试不占名额：条件恢复后照常重试', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 1, 12);
      final repo = _FakeRepository()..plan = _plan();
      final preloader = PlaybackPreloader(repo, now: () => now);
      addTearDown(preloader.dispose);

      preloader.prepare(_drama(), _episode(2));
      // 1.5 秒延迟还没到就 pause（如用户暂停/缓冲）：尝试被取消。
      async.elapse(const Duration(milliseconds: 500));
      preloader.pause();
      async.elapse(const Duration(seconds: 5));
      expect(repo.preloadCount, 0);
      expect(preloader.attempted, isFalse);

      // 恢复播放后重新 prepare，正常完成预取。
      preloader.prepare(_drama(), _episode(2));
      async.elapse(const Duration(milliseconds: 1600));
      expect(repo.preloadCount, 1);
      expect(preloader.hasReady, isTrue);
    });
  });
}
