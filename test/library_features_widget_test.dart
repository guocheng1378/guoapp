import 'dart:async';

import 'package:duanju_app/batch_download_screen.dart';
import 'package:duanju_app/detail_screen.dart';
import 'package:duanju_app/follow_state.dart';
import 'package:duanju_app/folme.dart';
import 'package:duanju_app/home_screen.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/playback_launch_screen.dart';
import 'package:duanju_app/player_screen.dart';
import 'package:duanju_app/saved_library.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'library_feature_fixtures.dart';

void main() {
  const first = LibraryFeatureRepository.first;
  const second = LibraryFeatureRepository.second;

  Future<LocalStore> create() async {
    SharedPreferences.setMockInitialValues({});
    final store = LocalStore(await SharedPreferences.getInstance());
    addTearDown(store.dispose);
    return store;
  }

  void viewport(WidgetTester tester, Size size, {double scale = 1}) {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = scale;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
  }

  WatchEntry watch(Drama drama) => WatchEntry(
    drama: drama,
    episode: 1,
    position: 12,
    duration: 60,
    updatedAt: DateTime.utc(2026, 9, 21),
  );

  testWidgets(
    'history searches locally and deletes one entry while preserving its manual mark',
    (tester) async {
      viewport(tester, const Size(390, 844));
      final store = await create();
      final repository = LibraryFeatureRepository();
      await store.saveWatch(watch(first));
      await store.saveWatch(watch(second));
      await store.setFollowStatus(first, FollowStatus.watched);
      final opened = <String>[];
      final continued = <String>[];
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SavedLibrary(
              repository: repository,
              store: store,
              history: true,
              onOpen: (drama) => opened.add(drama.id),
              onContinue: (drama) => continued.add(drama.id),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      // 搜索框默认折叠成标题行图标：点开再输入。
      await tester.tap(find.byKey(const ValueKey('follow-search-toggle')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const ValueKey('history-search')),
        '一号',
      );
      await tester.pumpAndSettle();
      expect(find.byKey(ValueKey('saved-${first.id}')), findsOneWidget);
      expect(find.byKey(ValueKey('saved-${second.id}')), findsNothing);
      // 最近观看页不再挂「继续观看」卡：列表第一行本身就是它。
      expect(find.byKey(const ValueKey('continue-watching')), findsNothing);
      await tester.tap(find.byKey(ValueKey('saved-${first.id}')));
      expect(opened, [first.id]);
      expect(continued, isEmpty);
      await tester.tap(find.byKey(ValueKey('drama-actions-${first.id}')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('删除这条观看记录'));
      await tester.tap(find.text('删除这条观看记录'));
      await tester.pumpAndSettle();
      expect(store.history.single.drama.id, second.id);
      expect(store.following(first.id)!.manuallyWatched, isTrue);
      expect(repository.detailRequests, isEmpty);
      expect(repository.requests, isEmpty);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('follow page keeps its own continue-watching pill', (
    tester,
  ) async {
    viewport(tester, const Size(390, 844));
    final store = await create();
    await store.toggleFavorite(first);
    await store.saveWatch(watch(first));
    final continued = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SavedLibrary(
            repository: LibraryFeatureRepository(),
            store: store,
            history: false,
            onOpen: (_) {},
            onContinue: (drama) => continued.add(drama.id),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final pill = find.byKey(const ValueKey('continue-watching'));
    expect(pill, findsOneWidget);
    expect(find.textContaining('继续追剧'), findsOneWidget);
    await tester.tap(pill);
    expect(continued, [first.id]);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('find-source menu item forwards the drama title', (tester) async {
    viewport(tester, const Size(390, 844));
    final store = await create();
    final repository = LibraryFeatureRepository();
    await store.setFollowStatus(first, FollowStatus.watching);
    final found = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SavedLibrary(
            repository: repository,
            store: store,
            history: false,
            onOpen: (_) {},
            onContinue: (_) {},
            onFindSource: (title) => found.add(title),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey('drama-actions-${first.id}')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('换个源找'));
    await tester.pumpAndSettle();
    expect(found, [first.title]);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'follow filters show unread updates until explicitly marked read',
    (tester) async {
      viewport(tester, const Size(390, 844));
      final store = await create();
      await store.setFollowStatus(first, FollowStatus.planned);
      await store.setFollowStatus(second, FollowStatus.watching);
      await store.refreshDrama(
        const Drama(
          id: 'hongguo:one',
          source: 'hongguo',
          title: '合成一号',
          episodes: 5,
        ),
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SavedLibrary(
              repository: LibraryFeatureRepository(),
              store: store,
              history: false,
              onOpen: (_) {},
              onContinue: (_) {},
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final filter = find.byKey(const ValueKey('follow-filter-updates'));
      await tester.ensureVisible(filter);
      await tester.tap(filter);
      await tester.pumpAndSettle();
      expect(find.byKey(ValueKey('saved-${first.id}')), findsOneWidget);
      expect(find.byKey(ValueKey('saved-${second.id}')), findsNothing);
      await tester.tap(find.byKey(ValueKey('drama-actions-${first.id}')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('标记 3 集更新已读'));
      await tester.pumpAndSettle();
      expect(store.following(first.id)!.newEpisodes, 0);
      expect(find.text('没有匹配的记录'), findsOneWidget);
      expect(store.history, isEmpty);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('series season notices appear in follow filters and detail', (
    tester,
  ) async {
    viewport(tester, const Size(390, 844));
    const seasonOne = Drama(
      id: 'hongguo:series-one',
      source: 'hongguo',
      title: '合成系列 第一季',
      episodes: 12,
    );
    const seasonTwo = Drama(
      id: 'hongguo:series-two',
      source: 'hongguo',
      title: '合成系列 第二季',
      episodes: 10,
    );
    final store = await create();
    await store.toggleFavorite(seasonOne);
    await store.refreshDramas([seasonOne, seasonTwo]);
    expect(store.following(seasonOne.id)!.newSeasons, 1);
    final repository = LibraryFeatureRepository()
      ..details[seasonOne.id] = LibraryFeatureRepository.makeDetail(
        seasonOne,
        12,
      )
      ..details[seasonTwo.id] = LibraryFeatureRepository.makeDetail(
        seasonTwo,
        10,
      );
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SavedLibrary(
            repository: repository,
            store: store,
            history: false,
            onOpen: (_) {},
            onContinue: (_) {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('follow-filter-updates')));
    await tester.pumpAndSettle();
    expect(find.byKey(ValueKey('saved-${seasonOne.id}')), findsOneWidget);
    expect(find.textContaining('新季 1 部'), findsWidgets);
    await tester.pumpWidget(
      MaterialApp(
        home: DetailScreen(
          drama: seasonOne,
          repository: repository,
          store: store,
        ),
      ),
    );
    await tester.pumpAndSettle();
    // 2206 起详情页有两处「相关推荐」：系列 chips 段 + 底部横滑卡条，
    // 这里只断言存在，系列条目仍按下方 key 精确断言。
    expect(find.text('相关推荐'), findsWidgets);
    // 系列 chips 默认折叠进「系列多季」入口（5e3c4e9：别让多季胶囊把
    // 剧集列表挤下一屏），先点开折叠条再断言各季胶囊。
    await tester.tap(find.byKey(const ValueKey('series-toggle')));
    await tester.pumpAndSettle();
    expect(find.byKey(ValueKey('series-${seasonOne.id}')), findsOneWidget);
    expect(find.byKey(ValueKey('series-${seasonTwo.id}')), findsOneWidget);
    final seasonTwoChip = find.byKey(ValueKey('series-${seasonTwo.id}'));
    await tester.ensureVisible(seasonTwoChip);
    await tester.tap(seasonTwoChip);
    await tester.pumpAndSettle();
    expect(store.following(seasonOne.id)!.newSeasons, 0);
    expect(find.text('合成系列 第二季'), findsWidgets);
    expect(repository.detailRequests, contains(seasonTwo.id));
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('detail related series can use refreshed catalog candidates', (
    tester,
  ) async {
    viewport(tester, const Size(390, 844));
    const seasonOne = Drama(
      id: 'hongguo:plain-one',
      source: 'hongguo',
      title: '聚宝仙盆',
      episodes: 12,
    );
    const seasonTwo = Drama(
      id: 'hongguo:plain-two',
      source: 'hongguo',
      title: '聚宝仙盆 第二季',
      episodes: 10,
    );
    final store = await create();
    await store.refreshDramas([seasonOne, seasonTwo]);
    final repository = LibraryFeatureRepository()
      ..details[seasonOne.id] = LibraryFeatureRepository.makeDetail(
        seasonOne,
        12,
      )
      ..details[seasonTwo.id] = LibraryFeatureRepository.makeDetail(
        seasonTwo,
        10,
      );
    await tester.pumpWidget(
      MaterialApp(
        home: DetailScreen(
          drama: seasonOne,
          repository: repository,
          store: store,
        ),
      ),
    );
    await tester.pumpAndSettle();
    // 2206 起详情页有两处「相关推荐」：系列 chips 段 + 底部横滑卡条，
    // 这里只断言存在，系列条目仍按下方 key 精确断言。
    expect(find.text('相关推荐'), findsWidgets);
    // 系列 chips 默认折叠进「系列多季」入口，先点开折叠条再断言。
    await tester.tap(find.byKey(const ValueKey('series-toggle')));
    await tester.pumpAndSettle();
    expect(find.byKey(ValueKey('series-${seasonTwo.id}')), findsOneWidget);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'home pull-to-refresh force-reloads the visible list then runs the shared source job',
    (tester) async {
      viewport(tester, const Size(430, 844));
      final store = await create();
      await store.toggleFavorite(first);
      final repository = LibraryFeatureRepository();
      await tester.pumpWidget(
        MaterialApp(
          home: HomeScreen(repository: repository, store: store),
        ),
      );
      await tester.pumpAndSettle();
      final before = repository.requests.length;
      // 刷新入口为内容区下拉刷新（菜单条目已移除）。widget test 的手势
      // 链路触发不了刷新胶囊，改用公开 API show() 驱动同一链路。
      tester.state<FogRefreshState>(find.byType(FogRefresh).first).show();
      await tester.pump();
      // startSourceJob 异步链需要额外一帧才落账。
      await tester.pump(const Duration(milliseconds: 400));
      expect(repository.starts, ['hongguo:update']);
      repository.cachedPages['hongguo'] = CatalogPage(
        [
          // 垫 5 部：轮播吃掉前 5，新剧落在网格 tile 才可断言可见。
          for (var i = 1; i <= 5; i++)
            Drama(
              id: 'hongguo:pad$i',
              source: 'hongguo',
              title: '合成垫剧$i',
              episodes: 2,
            ),
          const Drama(
            id: 'hongguo:one',
            source: 'hongguo',
            title: '合成一号',
            episodes: 5,
          ),
          second,
          const Drama(id: 'hongguo:new', source: 'hongguo', title: '新发现的合成剧'),
        ],
        fresh: false,
        page: 4,
        hasMore: true,
      );
      repository.statuses['hongguo'] = repository.finished('hongguo');
      await tester.pump(const Duration(seconds: 2));
      await tester.pump(const Duration(milliseconds: 150));
      await tester.pumpAndSettle();
      // 真机分支现在先 force 重拉可见列表（用户感知得到），再跑后台库更新：
      // 因此会产生新的 catalog 请求，且带 force=true。
      expect(repository.requests.length, greaterThan(before));
      expect(repository.forced.last, isTrue);
      expect(find.text('新发现的合成剧'), findsOneWidget);
      expect(store.following(first.id)!.newEpisodes, 3);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('home pull-to-refresh still reloads the list when a source is busy', (
    tester,
  ) async {
    viewport(tester, const Size(430, 844));
    final store = await create();
    final repository = LibraryFeatureRepository();
    // 源处于 running：旧实现命中 `if (any busy) return` 直接静默早退，
    // 下拉刷新环转一圈但列表/板块一个都不刷——用户完全感知不到。
    repository.statuses['hongguo'] = repository.running('hongguo');
    await tester.pumpWidget(
      MaterialApp(home: HomeScreen(repository: repository, store: store)),
    );
    await tester.pumpAndSettle();
    final requestsBefore = repository.requests.length;

    tester.state<FogRefreshState>(find.byType(FogRefresh).first).show();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();

    // 即使源 busy，可见列表也必须强制重拉（不再静默早退）。
    expect(repository.requests.length, greaterThan(requestsBefore));
    expect(repository.forced.last, isTrue);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'multi-selection previews all selected dramas before creating any download',
    (tester) async {
      viewport(tester, const Size(390, 844));
      final store = await create();
      final repository = LibraryFeatureRepository();
      await tester.pumpWidget(
        MaterialApp(
          home: HomeScreen(repository: repository, store: store),
        ),
      );
      await tester.pumpAndSettle();
      // 顶栏已无多选按钮：从剧卡右上角"更多"胶囊菜单进入多选（选中 first）。
      await tester.tap(find.byKey(ValueKey('drama-actions-${first.id}')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('多选下载'));
      await tester.pumpAndSettle();
      // 菜单进入多选时 first 已被选中，这里再点 second 凑满 2 部。
      // 全源变体下轮播不再吃掉网格条目，second 落在首屏外，且多选态
      // 底部导航已换成选择栏：先把网格往上滚，让它完整露出再点。
      await tester.drag(
        find.byType(Scrollable).first,
        const Offset(0, -280),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey(second.id)));
      await tester.pump();
      expect(find.text('已选 2 部'), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('download-selected-dramas')));
      await tester.pumpAndSettle();
      expect(find.byType(BatchDownloadScreen), findsOneWidget);
      expect(repository.detailRequests, [first.id, second.id]);
      expect(repository.enqueues, isEmpty);
      await tester.tap(find.byKey(const ValueKey('submit-batch-downloads')));
      await tester.pumpAndSettle();
      expect(repository.enqueues.map((call) => call.$1), [first.id, second.id]);
      expect(repository.queued, hasLength(4));
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets(
    'catalog card waits on home then opens player without launch page',
    (tester) async {
      viewport(tester, const Size(390, 844));
      final store = await create();
      final repository = LibraryFeatureRepository()
        ..pendingDetail = Completer<DramaDetail>();
      await tester.pumpWidget(
        MaterialApp(
          home: HomeScreen(repository: repository, store: store),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey(first.id)));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 350));
      // 方案 B：点卡先进详情页（不起播浮层、也不直接进播放器），
      // 详情挂起时停在详情加载态，绝不 mount PlayerScreen。
      expect(find.byType(PlaybackLaunchScreen), findsNothing);
      expect(find.byType(PlayerScreen), findsNothing);
      expect(find.byType(DetailScreen), findsOneWidget);
      expect(repository.detailRequests, [first.id]);
      repository.pendingDetail!.complete(
        LibraryFeatureRepository.makeDetail(first, 2),
      );
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final size in [const Size(360, 640), const Size(1100, 720)]) {
    testWidgets('new library controls fit $size with large text', (
      tester,
    ) async {
      viewport(tester, size, scale: 1.8);
      final store = await create();
      await store.setFollowStatus(first, FollowStatus.planned);
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SavedLibrary(
              repository: LibraryFeatureRepository(),
              store: store,
              history: false,
              onOpen: (_) {},
              onContinue: (_) {},
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(
        MaterialApp(
          home: BatchDownloadScreen(
            repository: LibraryFeatureRepository(),
            store: store,
            dramas: [first, second],
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  }
}
