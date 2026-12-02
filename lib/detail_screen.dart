import 'dart:async';
import 'dart:io' show Platform;
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';

import 'app_layout.dart';
import 'core_bridge.dart';
import 'detail_pop_gesture.dart';
import 'download_picker.dart';
import 'download_summary.dart';
import 'downloads_screen.dart';
import 'floating_card.dart';
import 'glass.dart';
import 'local_store.dart';
import 'models.dart';
import 'player_enter_transition.dart';
import 'player_screen.dart';
import 'poster_transition.dart';
import 'related_catalog_screen.dart';
import 'related_dramas.dart';
import 'remote_widgets.dart';
import 'widgets.dart';
import 'sources_screen.dart';
import 'source_search.dart';
import 'episode_browser.dart';
import 'follow_state.dart';
import 'hongguo_series.dart';
import 'app_icons.dart';
import 'motion_tokens.dart';

class DetailScreen extends StatefulWidget {
  const DetailScreen({
    super.key,
    required this.drama,
    required this.repository,
    required this.store,
    this.downloadOnOpen = false,
    this.transitionTargets,
  });
  final Drama drama;
  final AppRepository repository;
  final LocalStore store;
  final bool downloadOnOpen;

  /// 海报共享元素转场目标（见 poster_transition.dart）：头图封面与选集板
  /// 由调用方创建 key 传入；普通进详情（无转场）传 null。
  final PosterTransitionTargets? transitionTargets;
  @override
  State<DetailScreen> createState() => _DetailScreenState();
}

class _DetailScreenState extends State<DetailScreen> {
  DramaDetail? _detail;
  String? _error;
  bool _loading = true;
  int _generation = 0;
  int _episodePage = 0;
  bool _expandedDescription = false;
  // 「系列多季」折叠入口：默认收起，点开才平铺各季（移植自上游 5e3c4e9）。
  bool _seriesExpanded = false;
  final _episodeAnchor = GlobalKey();

  /// 详情页整页截图边界：进播放器前抓一帧做「影院门户」转场背景
  /// （见 player_enter_transition.dart）。
  final GlobalKey _captureKey = GlobalKey();

  final _detailScroll = ScrollController();
  final _playFocus = FocusNode(debugLabel: 'tv-detail-play');
  bool _initialActionHandled = false;
  late final int _profileEpoch;
  Widget? get _sourceDiagnostics => widget.repository.supportsSourceManagement
      ? SourceDiagnosticsButton(
          repository: widget.repository,
          store: widget.store,
          drama: widget.drama,
        )
      : null;

  @override
  void initState() {
    super.initState();
    _profileEpoch = widget.store.profileEpoch;
    widget.store.addListener(_onStoreChanged);
    // 预热门户着色器：用户浏览详情的间隙完成加载，进播放器零等待。
    // 加载失败会置位降级闩锁，后续转场自动走缩放淡化档。
    unawaited(PlayerEnterTransition.prewarmShader());
    _load();
  }

  @override
  void didUpdateWidget(covariant DetailScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.store != widget.store) {
      oldWidget.store.removeListener(_onStoreChanged);
      widget.store.addListener(_onStoreChanged);
    }
  }

  @override
  void dispose() {
    _detailScroll.dispose();
    _playFocus.dispose();
    widget.store.removeListener(_onStoreChanged);
    _generation++;
    super.dispose();
  }

  void _onStoreChanged() {
    if (mounted) {
      setState(() {});
    }
  }

  Future<void> _load() async {
    final generation = ++_generation;
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final detail = await widget.repository.detail(widget.drama);
      if (!mounted ||
          generation != _generation ||
          _profileEpoch != widget.store.profileEpoch) {
        return;
      }
      final merged = widget.repository.catalogUpdates
          .current(widget.drama)
          .merge(detail.drama);
      setState(() {
        _detail = DramaDetail(merged, detail.episodes, warning: detail.warning);
        _loading = false;
        _episodePage =
            resumeEpisodeIndex(
              detail.episodes,
              widget.store.watched(merged.id),
            ) ~/
            episodePageSize;
      });
      widget.repository.catalogUpdates.publish(merged, retryCover: true);
      unawaited(_supplement(merged, generation));
      await saveUserChange(context, () => widget.store.refreshDrama(merged));
      if (mounted &&
          generation == _generation &&
          _profileEpoch == widget.store.profileEpoch &&
          !_initialActionHandled &&
          detail.episodes.isNotEmpty) {
        _initialActionHandled = true;
        if (widget.downloadOnOpen && widget.store.canDownload) {
          unawaited(_download());
        } else if (widget.store.personalization.detailAutoPlay) {
          // 详情页自动起播：进详情直接播「继续观看」那一集（下载入口除外，
          // 别让用户想下片却被拽进播放器）。
          final index = resumeEpisodeIndex(
            detail.episodes,
            widget.store.watched(merged.id),
          );
          unawaited(_play(index, resume: true));
        }
      }
    } catch (error) {
      if (!mounted || generation != _generation) {
        return;
      }
      setState(() {
        _error = friendlyError(error);
        _loading = false;
      });
      widget.repository.catalogUpdates.publish(
        widget.repository.catalogUpdates.current(widget.drama),
        retryCover: true,
      );
    }
  }

  Future<void> _supplement(Drama drama, int generation) async {
    try {
      final fresh = await widget.repository.supplementMetadata(drama);
      if (!mounted ||
          generation != _generation ||
          fresh == null ||
          _detail == null) {
        return;
      }
      final updated = _detail!.drama.merge(fresh);
      setState(() {
        _detail = DramaDetail(
          updated,
          _detail!.episodes,
          warning: _detail!.warning,
        );
      });
      widget.repository.catalogUpdates.publish(updated);
      await saveUserChange(context, () => widget.store.refreshDrama(updated));
    } catch (_) {}
  }

  Future<void> _download() async {
    final detail = _detail;
    if (detail == null ||
        !widget.store.canDownload ||
        _profileEpoch != widget.store.profileEpoch) {
      return;
    }
    final selection = await Navigator.of(context).push<DownloadSelection>(
      MaterialPageRoute(
        builder: (_) => DownloadPicker(
          detail: detail,
          preferences: widget.store.downloadPreferences,
        ),
      ),
    );
    if (selection == null ||
        !mounted ||
        !widget.store.canDownload ||
        _profileEpoch != widget.store.profileEpoch) {
      return;
    }
    try {
      final added = await widget.repository.enqueueDownloads(
        detail,
        selection.episodes,
        quality: selection.quality,
      );
      if (!mounted) return;
      if (added > 0) DownloadSummary.instance.poke();
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(added == 0 ? '所选集数已在下载列表中' : '已加入 $added 集，已有任务自动跳过'),
          action: SnackBarAction(
            label: '查看',
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => DownloadsScreen(
                    repository: widget.repository,
                    store: widget.store,
                  ),
                ),
              );
            },
          ),
        ),
      );
    } catch (error) {
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text(friendlyError(error))));
      }
    }
  }

  Future<void> _play(int index, {bool resume = false}) async {
    final detail = _detail;
    if (detail == null ||
        index < 0 ||
        index >= detail.episodes.length ||
        _profileEpoch != widget.store.profileEpoch ||
        !widget.store.allowsSource(detail.drama.source)) {
      return;
    }
    if (detail.episodes[index].vip) {
      final accepted = await showFloatingDialog<bool>(
        context: context,
        barrierLabel: 'VIP 内容',
        title: const Text('这是一集 VIP 内容'),
        content: const Text('站源可能只提供试看或限制播放。'),
        actions: [
          TextButton(
            autofocus: AppLayout.isTelevision(context),
            onPressed: () => Navigator.pop(context, false),
            child: const Text('取消'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('尝试播放'),
          ),
        ],
      );
      if (accepted != true || !mounted) {
        return;
      }
    }
    // 续播进度按（剧, 集）读取：回头重看/换集互不覆盖（episodeWatched
    // 内含旧版单条记录的迁移兜底）。
    final saved = resume
        ? widget.store.episodeWatched(
            detail.drama.id,
            detail.episodes[index].number,
          )
        : null;
    final position = saved != null && !saved.finished ? saved.position : 0.0;
    if (!mounted || _profileEpoch != widget.store.profileEpoch) {
      return;
    }
    // 「影院门户」转场：推路由前抓详情页一帧 + 克隆头图海报纹理。
    // 任一环节失败都安全降级（快照缺背景 → 缩放淡化档）。
    final snapshot = await _capturePortalSnapshot();
    if (!mounted || _profileEpoch != widget.store.profileEpoch) {
      snapshot?.dispose();
      return;
    }
    await Navigator.of(context).push(
      // 播放器路由接管转场：门户完整档下页面本体不淡不缩（由着色器主导），
      // 降级档由 PlayerEnterTransition 内部的淡化/缩放动画承担。
      PlayerEnterRoute<void>(
        builder: (routeContext) {
          final anim =
              ModalRoute.of(routeContext)?.animation ??
              kAlwaysCompleteAnimation;
          return PlayerEnterTransition(
            animation: anim,
            snapshot: snapshot,
            useFastWindowsMode: Platform.isWindows,
            child: PlayerScreen(
              detail: detail,
              initialIndex: index,
              initialPosition: position,
              repository: widget.repository,
              store: widget.store,
            ),
          );
        },
      ),
    );
    if (mounted) {
      setState(() {});
    }
  }

  /// 抓取门户转场快照：整页截图（16ms 预算）+ 头图海报纹理克隆。
  /// 头图矩形/纹理不可得时返回无海报快照（门户前景抑制，背景后缩照常）。
  Future<PlayerEnterSnapshot?> _capturePortalSnapshot() async {
    try {
      final boundary =
          _captureKey.currentContext?.findRenderObject()
              as RenderRepaintBoundary?;
      // 头图源矩形（逻辑像素）：门户飞行的起点。
      Rect posterRect = Rect.zero;
      double posterRadius = 12.0;
      final heroCtx = widget.transitionTargets?.heroKey.currentContext;
      if (heroCtx != null) {
        final box = heroCtx.findRenderObject();
        if (box is RenderBox && box.attached && box.hasSize) {
          posterRect = box.localToGlobal(Offset.zero) & box.size;
          posterRadius = 14.0; // 与源卡/详情头图圆角同档（DramaCover 默认）。
        }
      }
      final posterImage = PlayerEnterTransition.cloneRenderedImage(
        widget.transitionTargets?.heroKey,
      );
      return await PlayerEnterTransition.captureBackdrop(
        boundary: boundary,
        posterOriginLogical: posterRect,
        posterRadiusLogical: posterRadius,
        posterImage: posterImage,
        ownsPoster: posterImage != null,
        devicePixelRatio: MediaQuery.devicePixelRatioOf(context),
        reduceMotion: MediaQuery.disableAnimationsOf(context),
      );
    } catch (_) {
      // 截图链路任何异常都不阻断播放：返回 null 走缩放淡化档。
      return null;
    }
  }

  Future<void> _openSeriesDrama(Drama drama) async {
    if (_profileEpoch != widget.store.profileEpoch ||
        drama.id == (_detail?.drama.id ?? widget.drama.id)) {
      return;
    }
    final anchor = _detail?.drama ?? widget.drama;
    if (widget.store.following(anchor.id)?.seriesSeasons[drama.id]?.read ==
        false) {
      await saveUserChange(
        context,
        () => widget.store.markSeriesSeasonRead(anchor.id, drama.id),
      );
      if (!mounted) return;
    }
    await Navigator.of(context).pushReplacement(
      MaterialPageRoute<void>(
        builder: (_) => DetailScreen(
          drama: drama,
          repository: widget.repository,
          store: widget.store,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final drama = _detail?.drama ?? widget.drama;
    final watched = widget.store.watched(drama.id);
    final episodes = _detail?.episodes ?? <Episode>[];
    final resumeIndex = resumeEpisodeIndex(episodes, watched);
    final television = AppLayout.isTelevision(context);
    final allowed =
        widget.store.profileEpoch == _profileEpoch &&
        widget.store.allowsSource(drama.source);
    final wide = MediaQuery.sizeOf(context).width >= 960;
    final actionBar = Row(
      children: [
        if (widget.repository.supportsDownloads &&
            widget.store.canDownload) ...[
          IconButton.filledTonal(
            tooltip: '下载选集',
            onPressed: allowed && !_loading && episodes.isNotEmpty
                ? _download
                : null,
            style: IconButton.styleFrom(minimumSize: const Size(52, 52)),
            icon: AppIcon(AppIcons.download),
          ),
          const SizedBox(width: 12),
        ],
        Expanded(
          child: FilledButton.icon(
            key: const ValueKey('start-play'),
            autofocus: television,
            focusNode: television ? _playFocus : null,
            style: FilledButton.styleFrom(
              minimumSize: const Size(0, 52),
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
            ),
            onPressed: !allowed || _loading || episodes.isEmpty
                ? null
                : () => _play(resumeIndex, resume: true),
            icon: AppIcon(AppIcons.play, size: 26),
            label: Text(
              watched != null && episodes.isNotEmpty
                  ? '继续播放 · 第 ${episodes[resumeIndex].number} 集'
                  : '立即播放',
              textAlign: TextAlign.center,
            ),
          ),
        ),
      ],
    );
    return CallbackShortcuts(
      bindings: {
        // 只接管 Esc（遥控/键盘）。Android 返回键会同时以 goBack 键事件和
        // 系统 popRoute 两条通道到达，这里再弹一次就成「一次返回退两级」，
        // 所以返回键一律交给系统（移植自上游 9096557）。
        const SingleActivator(LogicalKeyboardKey.escape): () =>
            Navigator.of(context).maybePop(),
      },
      child: // 跟手返回：左缘右滑 / 顶部下拉驱动路由动画，飞行层跟手收拢。
      DetailPopGesture(
        // 整页截图边界：进播放器前抓一帧做「影院门户」转场背景。
        child: RepaintBoundary(
          key: _captureKey,
          child: Scaffold(
            extendBody: !television && !wide,
            appBar: AppBar(
              flexibleSpace: const TopFog(),
              toolbarHeight: television ? 64 : null,
              title: Text(drama.title, overflow: TextOverflow.ellipsis),
              actions: [
                RefreshAction(
                  loading: _loading,
                  tooltip: '更新剧集信息',
                  onPressed: allowed ? _load : null,
                ),
              ],
            ),
            body: SafeArea(
              top: false,
              bottom: false,
              child: Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 1200),
                  child: LayoutBuilder(
                    builder: (context, constraints) {
                      if (!allowed) {
                        return const StatusPanel(
                          title: '当前用户无权访问',
                          message: '请返回剧库后重新选择。',
                        );
                      }
                      // 宽窗双栏仅限电视或真宽屏（含高度门槛）：
                      // 手机横屏高度 <600，旋转不会误入电视式布局。
                      if (television ||
                          (constraints.maxWidth >= 960 &&
                              constraints.maxHeight >= 600)) {
                        return Row(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            SizedBox(
                              width: (constraints.maxWidth * .34).clamp(
                                250.0,
                                360.0,
                              ),
                              child: SingleChildScrollView(
                                padding: const EdgeInsets.all(20),
                                child: _overview(drama),
                              ),
                            ),
                            const VerticalDivider(width: 1),
                            Expanded(
                              child:
                                  _loading || _error != null || episodes.isEmpty
                                  ? _episodeStatus()
                                  : Column(
                                      children: [
                                        _seriesSelector(drama),
                                        Expanded(
                                          child: EpisodeBrowser(
                                            episodes: episodes,
                                            currentNumber: watched?.episode,
                                            onExitDown: () =>
                                                _playFocus.requestFocus(),
                                            onSelected: (index) => _play(index),
                                          ),
                                        ),
                                      ],
                                    ),
                            ),
                          ],
                        );
                      }
                      final start = _episodePage * episodePageSize;
                      final visible = episodes
                          .skip(start)
                          .take(episodePageSize)
                          .toList();
                      return CustomScrollView(
                        controller: _detailScroll,
                        slivers: [
                          SliverToBoxAdapter(
                            child: Padding(
                              padding: const EdgeInsets.fromLTRB(20, 12, 20, 8),
                              child: _overview(drama),
                            ),
                          ),
                          if (_loading || _error != null || episodes.isEmpty)
                            SliverFillRemaining(
                              hasScrollBody: false,
                              child: _episodeStatus(),
                            )
                          else ...[
                            SliverToBoxAdapter(child: _seriesSelector(drama)),
                            SliverToBoxAdapter(
                              child: _episodeSummary(
                                episodes,
                                currentNumber: watched?.episode,
                              ),
                            ),
                            // 简介+选集合并：选集不再折叠，紧跟简介直出。
                            SliverToBoxAdapter(
                              child: EpisodeRangeBar(
                                key: _episodeAnchor,
                                episodes: episodes,
                                page: _episodePage,
                                title: '分组',
                                currentNumber: watched?.episode,
                                onLocate: _locateEpisode,
                              ),
                            ),
                            SliverPadding(
                              padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
                              sliver: SliverGrid(
                                gridDelegate:
                                    SliverGridDelegateWithFixedCrossAxisCount(
                                      crossAxisCount: _episodeColumns(
                                        constraints.maxWidth,
                                        episodes,
                                      ),
                                      mainAxisExtent: math.max(
                                        54,
                                        MediaQuery.textScalerOf(
                                              context,
                                            ).scale(20) +
                                            30,
                                      ),
                                      crossAxisSpacing: 10,
                                      mainAxisSpacing: 10,
                                    ),
                                delegate: SliverChildBuilderDelegate((
                                  context,
                                  index,
                                ) {
                                  final episode = visible[index];
                                  return RemoteEpisodeButton(
                                    key: ValueKey('episode-${episode.number}'),
                                    number: episode.number,
                                    label: episode.remoteLabel,
                                    semanticsLabel: episode.title,
                                    vip: episode.vip,
                                    current: episode.number == watched?.episode,
                                    onPressed: () => _play(start + index),
                                  );
                                }, childCount: visible.length),
                              ),
                            ),
                            const SliverToBoxAdapter(
                              child: SizedBox(height: 96),
                            ),
                          ],
                        ],
                      );
                    },
                  ),
                ),
              ),
            ),
            bottomNavigationBar: television || wide
                ? Material(
                    color: Theme.of(context).colorScheme.surface,
                    child: SafeArea(
                      top: false,
                      child: Center(
                        heightFactor: 1,
                        child: ConstrainedBox(
                          constraints: const BoxConstraints(maxWidth: 1000),
                          child: Padding(
                            padding: const EdgeInsets.fromLTRB(16, 10, 16, 12),
                            child: actionBar,
                          ),
                        ),
                      ),
                    ),
                  )
                : SafeArea(
                    top: false,
                    child: Padding(
                      padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
                      child: GlassSurface(
                        variant: GlassVariant.surface,
                        // 形态：方形圆角矩形（用户 2026-10-29「那些大胶囊换成方的」
                        // ——宽扁工具条不做药丸）。
                        radius: 24,
                        borderRadius: BorderRadius.circular(24),
                        // 双态玻璃材质：与分类条/底栏同源（pill 档）。
                        tint: GlassTint.pill,
                        child: Center(
                          heightFactor: 1,
                          child: ConstrainedBox(
                            constraints: const BoxConstraints(maxWidth: 1000),
                            child: Padding(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 16,
                                vertical: 8,
                              ),
                              child: actionBar,
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
          ),
        ),
      ),
    );
  }

  Widget _episodeStatus() {
    if (_loading) {
      return const Center(
        child: Padding(
          padding: EdgeInsets.all(32),
          child: CircularProgressIndicator(),
        ),
      );
    }
    return StatusPanel(
      title: _error != null ? '剧集信息暂时不可用' : '暂时没有可播放的集数',
      message: _error ?? '可以更新剧集信息后重试。',
      onRetry: _load,
      // 当前源拿不到可播剧集（源站下线/失效）时，按剧名在本分组内换源找。
      extraActions: GroupSearchButton(
        title: widget.drama.title,
        enabled: widget.store.sources.length > 1,
      ),
      secondaryAction: _sourceDiagnostics,
    );
  }

  Widget _episodeSummary(
    List<Episode> episodes, {
    required int? currentNumber,
  }) {
    final colors = Theme.of(context).colorScheme;
    final current = currentNumber == null ? '' : ' · 当前第 $currentNumber 集';
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 8, 20, 8),
      // 转场目标：Dock 收拢进选集板时，飞行副本最终对齐到这个头图容器。
      child: KeyedSubtree(
        key: widget.transitionTargets?.sheetKey,
        child: Material(
          color: colors.surfaceContainer,
          borderRadius: BorderRadius.circular(8),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            child: Row(
              children: [
                AppIcon(AppIcons.gridView, color: colors.onSurfaceVariant),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    '选集 · ${episodes.length} 集$current',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.titleSmall?.copyWith(
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  void _locateEpisode(int index) {
    final episodes = _detail!.episodes;
    setState(() {
      _episodePage = index ~/ episodePageSize;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final anchor = _episodeAnchor.currentContext;
      if (!mounted || anchor == null || !_detailScroll.hasClients) return;
      final render = anchor.findRenderObject();
      if (render is! RenderBox || !render.hasSize) return;
      final viewport = RenderAbstractViewport.maybeOf(render);
      if (viewport == null) return;
      final start = viewport.getOffsetToReveal(render, 0).offset;
      final extent = math.max(
        54,
        MediaQuery.textScalerOf(context).scale(20) + 30,
      );
      final columns = _episodeColumns(render.size.width, episodes);
      final target =
          start +
          render.size.height +
          (index % episodePageSize ~/ columns) * (extent + 10) -
          _detailScroll.position.viewportDimension * .3;
      _detailScroll.animateTo(
        target.clamp(0.0, _detailScroll.position.maxScrollExtent),
        duration: MotionDurations.quick,
        curve: MotionCurves.standard,
      );
    });
  }

  int _episodeColumns(double width, List<Episode> episodes) {
    final digits = episodes.fold<int>(
      1,
      (value, episode) => math.max(value, episode.number.toString().length),
    );
    final minimum = math.max(
      82,
      MediaQuery.textScalerOf(context).scale(20) * digits * .65 + 40,
    );
    return ((width - 40) / minimum).floor().clamp(1, 12);
  }

  Widget _overview(Drama drama) {
    final colors = Theme.of(context).colorScheme;
    final sourceName = SourceSite.byId(drama.source)?.name ?? '未知源';
    final metaStyle = TextStyle(color: colors.onSurfaceVariant, height: 1.5);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SizedBox(
              width: 92,
              height: 138,
              // 转场落点：海报飞行件的终点就是这枚头图封面。
              child: KeyedSubtree(
                key: widget.transitionTargets?.heroKey,
                child: DramaCover(drama: drama, repository: widget.repository),
              ),
            ),
            const SizedBox(width: 16),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    drama.title,
                    style: Theme.of(context).textTheme.titleLarge?.copyWith(
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(height: 10),
                  Wrap(
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      MetaLink(
                        label: sourceName,
                        tooltip: '查看$sourceName的全部作品',
                        onTap: () => openSourceCatalog(
                          context,
                          repository: widget.repository,
                          store: widget.store,
                          drama: drama,
                          sourceName: sourceName,
                        ),
                      ),
                      if (drama.episodes > 0) ...[
                        Text(' · ', style: metaStyle),
                        Text(drama.episodeLabel, style: metaStyle),
                      ],
                      if (drama.releaseStatus.isNotEmpty &&
                          drama.releaseStatus != 'unknown') ...[
                        Text(' · ', style: metaStyle),
                        Text(drama.releaseLabel, style: metaStyle),
                      ],
                    ],
                  ),
                  if (drama.category.isNotEmpty)
                    Padding(
                      padding: const EdgeInsets.only(top: 6),
                      child: MetaLink(
                        label: drama.category,
                        tooltip: '查看同类${drama.category}',
                        onTap: () => openRelatedCatalog(
                          context,
                          repository: widget.repository,
                          store: widget.store,
                          drama: drama,
                          label: drama.category,
                        ),
                      ),
                    ),
                  if (drama.source == 'huangdou')
                    Padding(
                      padding: const EdgeInsets.only(top: 6),
                      child: Text(
                        drama.vipStatus == null
                            ? 'VIP 状态待补齐'
                            : drama.vip
                            ? 'VIP 内容'
                            : '免费内容',
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        _followingControls(drama),
        if (drama.onlineDate.isNotEmpty ||
            drama.heat.isNotEmpty ||
            drama.views.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 10),
            child: Text(
              [
                if (drama.onlineDate.isNotEmpty) '${drama.onlineDate} 上线',
                if (drama.heat.isNotEmpty) '热度 ${drama.heat}',
                if (drama.views.isNotEmpty) '播放 ${drama.views}',
              ].join(' · '),
              style: TextStyle(color: colors.onSurfaceVariant, fontSize: 12),
            ),
          ),
        if (drama.tags.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 12),
            child: Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final tag in drama.tags.take(12))
                  Tooltip(
                    message: '查看「$tag」相关内容',
                    child: Material(
                      color: Colors.transparent,
                      child: InkWell(
                        borderRadius: BorderRadius.circular(6),
                        onTap: () => openRelatedCatalog(
                          context,
                          repository: widget.repository,
                          store: widget.store,
                          drama: drama,
                          label: tag,
                        ),
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            color: colors.surfaceContainerHighest,
                            borderRadius: BorderRadius.circular(6),
                          ),
                          child: Padding(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 8,
                              vertical: 5,
                            ),
                            child: Text(
                              tag,
                              style: Theme.of(context).textTheme.bodySmall,
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        if (drama.description.isNotEmpty) ...[
          const SizedBox(height: 12),
          Text(
            drama.description,
            maxLines: _expandedDescription ? null : 3,
            overflow: _expandedDescription
                ? TextOverflow.visible
                : TextOverflow.ellipsis,
            style: TextStyle(color: colors.onSurfaceVariant, height: 1.6),
          ),
          Align(
            alignment: Alignment.centerRight,
            child: TextButton(
              onPressed: () =>
                  setState(() => _expandedDescription = !_expandedDescription),
              child: Text(_expandedDescription ? '收起简介' : '展开简介'),
            ),
          ),
        ],
        if (_detail?.warning.isNotEmpty == true)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: Text(
              _detail!.warning,
              style: TextStyle(color: colors.error),
            ),
          ),
        RelatedDramaRail(
          repository: widget.repository,
          store: widget.store,
          drama: drama,
          onOpen: _openRelatedDrama,
        ),
      ],
    );
  }

  /// 点推荐卡条里的某部剧：推它自己的简介页（不复用 [openRelatedCatalog]，
  /// 那里指的是结果页）。
  Future<void> _openRelatedDrama(Drama next) async {
    await Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => DetailScreen(
          drama: next,
          repository: widget.repository,
          store: widget.store,
        ),
      ),
    );
  }

  Widget _seriesSelector(Drama drama) {
    final entries = hongguoSeriesEntries(
      drama,
      widget.store.seriesDramasFor(drama),
    );
    // 只有一季时没有「多季」可列，原先会渲染一颗指向自己的胶囊（纯噪声）。
    if (entries.length < 2) return const SizedBox.shrink();
    final colors = Theme.of(context).colorScheme;
    final theme = Theme.of(context);
    final notices = widget.store.following(drama.id)?.seriesSeasons ?? const {};
    final current = entries.firstWhere(
      (entry) => entry.drama.id == drama.id,
      orElse: () => entries.first,
    );
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 10, 20, 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          // 一条入口：折叠时只报「当前季 + 共 N 部」，点开才在下方平铺各季。
          // 上游 5e3c4e9 的意图是别让多季胶囊把剧集列表挤下一屏。
          InkWell(
            key: const ValueKey('series-toggle'),
            borderRadius: BorderRadius.circular(10),
            onTap: () => setState(() => _seriesExpanded = !_seriesExpanded),
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 6),
              child: Row(
                children: [
                  Text('系列多季', style: theme.textTheme.titleMedium),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      '${current.label} · ${current.drama.title}',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: colors.onSurfaceVariant,
                      ),
                    ),
                  ),
                  const SizedBox(width: 6),
                  Text(
                    '共 ${entries.length} 部',
                    style: theme.textTheme.bodySmall,
                  ),
                  AppIcon(
                    _seriesExpanded ? AppIcons.expandLess : AppIcons.expandMore,
                    size: 20,
                    color: colors.onSurfaceVariant,
                  ),
                ],
              ),
            ),
          ),
          if (_seriesExpanded) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (final entry in entries)
                  ChoiceChip(
                    key: ValueKey('series-${entry.drama.id}'),
                    label: ConstrainedBox(
                      constraints: const BoxConstraints(maxWidth: 260),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Flexible(
                            child: Text(
                              '${entry.label} · ${entry.drama.title}',
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                          ),
                          if (notices[entry.drama.id]?.read == false) ...[
                            const SizedBox(width: 6),
                            AppIcon(
                              AppIcons.fiberNew,
                              size: 18,
                              color: colors.primary,
                            ),
                          ],
                        ],
                      ),
                    ),
                    selected: entry.drama.id == drama.id,
                    onSelected: entry.drama.id == drama.id
                        ? null
                        : (_) => _openSeriesDrama(entry.drama),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }

  Widget _followingControls(Drama drama) {
    final state = widget.store.following(drama.id);
    return Wrap(
      spacing: 8,
      runSpacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        PopupMenuButton<String>(
          key: const ValueKey('follow-status'),
          tooltip: '追剧与观看状态',
          onSelected: (value) async {
            if (_profileEpoch != widget.store.profileEpoch) return;
            if (value == 'remove') {
              await saveUserChange(
                context,
                () => widget.store.toggleFavorite(drama),
              );
            } else {
              final status = FollowStatus.values.firstWhere(
                (status) => status.name == value,
              );
              await saveUserChange(
                context,
                () => widget.store.setFollowStatus(drama, status),
              );
            }
          },
          itemBuilder: (_) => [
            for (final status in FollowStatus.values)
              CheckedPopupMenuItem(
                value: status.name,
                checked: state?.status == status,
                child: Text(status.label),
              ),
            if (state != null)
              const PopupMenuItem(value: 'remove', child: Text('取消追剧')),
          ],
          child: Container(
            constraints: const BoxConstraints(minHeight: 48),
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            decoration: BoxDecoration(
              color: state == null
                  ? Theme.of(context).colorScheme.surfaceContainerHighest
                  : Theme.of(context).colorScheme.secondaryContainer,
              borderRadius: BorderRadius.circular(12),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                state?.status == FollowStatus.watched
                    ? AppIcon(AppIcons.checkCircle, size: 20)
                    : state == null
                    ? AppIcon(AppIcons.bookmarkAdd, size: 20)
                    : AppIcon(AppIcons.bookmark, filled: true, size: 20),
                const SizedBox(width: 8),
                Text(state?.label ?? '加入追剧'),
                const SizedBox(width: 4),
                AppIcon(AppIcons.expandMore, size: 18),
              ],
            ),
          ),
        ),
        if (state != null && state.hasUpdates)
          ActionChip(
            label: Text('${state.updateLabel} · 标为已读'),
            onPressed: () => saveUserChange(
              context,
              () => widget.store.markUpdatesRead(drama.id),
            ),
          ),
      ],
    );
  }
}
