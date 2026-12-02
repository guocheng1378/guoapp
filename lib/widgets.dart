import 'dart:io';
import 'dart:ui' show ImageFilter;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'core_bridge.dart';
import 'app_layout.dart';
import 'models.dart';
import 'poster_transition.dart';
import 'remote_widgets.dart';
import 'app_icons.dart';
import 'motion.dart';

export 'error_text.dart' show friendlyError;

Future<void> saveUserChange(
  BuildContext context,
  Future<void> Function() action,
) async {
  try {
    await action();
  } catch (_) {
    if (context.mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('未能保存，请检查存储空间和权限后重试。')));
    }
  }
}

class RefreshAction extends StatefulWidget {
  const RefreshAction({
    super.key,
    required this.loading,
    required this.tooltip,
    required this.onPressed,
  });
  final bool loading;
  final String tooltip;
  final VoidCallback? onPressed;

  @override
  State<RefreshAction> createState() => _RefreshActionState();
}

class _RefreshActionState extends State<RefreshAction>
    with SingleTickerProviderStateMixin {
  late final AnimationController _rotation;

  @override
  void initState() {
    super.initState();
    _rotation = AnimationController(
      vsync: this,
      duration: const Duration(seconds: 1),
    );
    if (widget.loading) _rotation.repeat();
  }

  @override
  void didUpdateWidget(covariant RefreshAction oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.loading == oldWidget.loading) return;
    if (widget.loading) {
      _rotation.repeat();
    } else {
      _rotation.reset();
    }
  }

  @override
  void dispose() {
    _rotation.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Semantics(
    liveRegion: true,
    value: widget.loading ? '正在更新' : null,
    child: IconButton(
      tooltip: widget.loading ? '正在更新' : widget.tooltip,
      onPressed: widget.loading ? null : widget.onPressed,
      disabledColor: widget.loading
          ? Theme.of(context).colorScheme.primary
          : null,
      icon: RotationTransition(
        turns: _rotation,
        child: AppIcon(AppIcons.refresh),
      ),
    ),
  );
}

/// 海报差异化角标：一个「语义 + 配色」的小胶囊。
/// 配色基准取自 HGhubX ios.css 的 poster-flag 体系（GPL 不适用，只借数值与设计、代码自写）。
class DramaFlag {
  const DramaFlag(this.label, {required this.background, this.foreground = Colors.white});
  final String label;
  final Color background;
  final Color foreground;

  /// 从剧档案推导常用角标，优先级：热播 > 评分 > 连载状态；最多保留 [limit] 个，
  /// 避免小卡上角标堆叠。字段缺失（源站没给）时自然少渲染，不做兜底编造。
  static List<DramaFlag> of(Drama drama, {int limit = 2}) {
    final result = <DramaFlag>[];
    if (drama.heat.isNotEmpty) {
      result.add(
        DramaFlag(
          '热播',
          background: const Color(0xFFFF591C),
          foreground: const Color(0xFF111111),
        ),
      );
    }
    if (drama.score.isNotEmpty) {
      result.add(DramaFlag('${drama.score}分', background: const Color(0xFF0EA5E9)));
    }
    if (drama.releaseStatus == 'finished') {
      result.add(
        DramaFlag(
          '已完结',
          background: const Color(0xFF89EED3),
          foreground: const Color(0xFF111111),
        ),
      );
    } else if (drama.releaseStatus == 'ongoing') {
      result.add(DramaFlag('连载', background: const Color(0xFF0284C7)));
    }
    return result.take(limit).toList();
  }
}

class DramaCover extends StatelessWidget {
  const DramaCover({
    super.key,
    required this.drama,
    required this.repository,
    this.radius = 14,
    this.blurred = false,
    this.watchedEpisode,
    this.viewsText,
    this.flags = const [],
  });
  final Drama drama;
  final AppRepository repository;
  final double radius;

  /// 模糊封面（移植自 Xanerix/guoapp 29e1afe）：只糊海报本身，
  /// 集数/VIP 角标与标题保持清晰。
  final bool blurred;

  /// 观看进度：非空时左下角显示「看到第 X 集」，替代总集数标签。
  final int? watchedEpisode;

  /// 观看数文案（源站原始字符串，如「1.2万」）；空串/null 不渲染。
  final String? viewsText;

  /// 差异化角标（热播/评分/完结/连载），渲染在 VIP 下方一排。
  final List<DramaFlag> flags;
  static const imagesDisabled = bool.fromEnvironment('DISABLE_REMOTE_IMAGES');

  /// 左下角主文案：有观看进度优先展示「看到第 X 集」，
  /// 否则回退总集数标签；两者皆无返回 null 不占位。
  String? get _progressLabel {
    if (watchedEpisode != null) return '看到第 $watchedEpisode 集';
    if (drama.episodes > 0) return drama.episodeLabel;
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final placeholder = Container(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [colors.surfaceContainerHighest, colors.surfaceContainer],
        ),
      ),
      child: Center(
        child: AppIcon(AppIcons.movie, size: 40, color: colors.onSurfaceVariant),
      ),
    );
    return ClipRRect(
      borderRadius: BorderRadius.circular(radius),
      child: Stack(
        fit: StackFit.expand,
        children: [
          placeholder,
          if (!imagesDisabled && drama.id.isNotEmpty)
            Positioned.fill(
              child: blurred
                  ? ImageFiltered(
                      imageFilter: ImageFilter.blur(sigmaX: 14, sigmaY: 14),
                      child: CachedCoverImage(
                        key: ValueKey('${drama.id}\u0000${drama.cover}'),
                        drama: drama,
                        repository: repository,
                        placeholder: placeholder,
                      ),
                    )
                  : CachedCoverImage(
                      key: ValueKey('${drama.id}\u0000${drama.cover}'),
                      drama: drama,
                      repository: repository,
                      placeholder: placeholder,
                    ),
            ),
          Positioned.fill(
            child: IgnorePointer(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  gradient: LinearGradient(
                    begin: Alignment.center,
                    end: Alignment.bottomCenter,
                    colors: [
                      Colors.transparent,
                      Colors.black.withValues(alpha: .78),
                    ],
                  ),
                ),
              ),
            ),
          ),
          // 0.5px 内描边质感线：压住封面边缘，浅色封面收边、深色封面不抢戏。
          Positioned.fill(
            child: IgnorePointer(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(radius),
                  border: Border.all(
                    color: Colors.black.withValues(alpha: .12),
                    width: 0.5,
                  ),
                ),
              ),
            ),
          ),
          // 底部信息条：左「看到第 X 集 / 总集数」、右观看数；都为空不占位。
          if (_progressLabel != null || (viewsText?.isNotEmpty ?? false))
            Positioned(
              left: 9,
              right: 9,
              bottom: 9,
              child: Row(
                children: [
                  if (_progressLabel != null)
                    Flexible(
                      child: Text(
                        _progressLabel!,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 12,
                          height: 1.2,
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                  if (viewsText != null && viewsText!.isNotEmpty) ...[
                    const SizedBox(width: 8),
                    Text(
                      viewsText!,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: 12,
                        height: 1.2,
                        fontFeatures: [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ],
              ),
            ),
          // 差异化角标一排：VIP 在最上，角标紧随其下，避开站源小标高度。
          if (flags.isNotEmpty)
            Positioned(
              left: 8,
              top: drama.vip ? 40 : 8,
              child: IgnorePointer(
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    for (final flag in flags)
                      Padding(
                        padding: const EdgeInsets.only(right: 4),
                        child: Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 6,
                            vertical: 2.5,
                          ),
                          decoration: BoxDecoration(
                            color: flag.background,
                            borderRadius: BorderRadius.circular(999),
                          ),
                          child: Text(
                            flag.label,
                            style: TextStyle(
                              color: flag.foreground,
                              fontSize: 10.5,
                              height: 1,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ),
          if (drama.vip)
            Positioned(
              left: 8,
              top: 8,
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
                decoration: BoxDecoration(
                  color: const Color(0xFFF6C86B),
                  borderRadius: BorderRadius.circular(6),
                ),
                child: const Text(
                  'VIP',
                  style: TextStyle(
                    color: Color(0xFF40300D),
                    fontSize: 11,
                    fontWeight: FontWeight.w800,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class CachedCoverImage extends StatefulWidget {
  const CachedCoverImage({
    super.key,
    required this.drama,
    required this.repository,
    required this.placeholder,
  });
  final Drama drama;
  final AppRepository repository;
  final Widget placeholder;
  @override
  State<CachedCoverImage> createState() => _CachedCoverImageState();
}

class _CachedCoverImageState extends State<CachedCoverImage> {
  late Future<String> _file;
  int _coverRevision = 0;
  bool _coverFailed = false;
  bool _retryOnFailure = false;
  bool _retryQueued = false;
  bool _staleCacheRetried = false;
  String? _failedPath;

  @override
  void initState() {
    super.initState();
    _coverRevision = widget.repository.catalogUpdates.coverRevision(
      widget.drama.id,
    );
    widget.repository.catalogUpdates.addListener(_metadataChanged);
    _file = _traceCover(widget.repository.cover(widget.drama));
  }

  /// 封面失败留一条可诊断日志（成功路径不打，避免上万条卡片刷爆 logcat）。
  Future<String> _traceCover(Future<String> future) {
    final started = DateTime.now();
    return future.then<String>(
      (path) => path,
      onError: (Object error) {
        debugPrint(
          '[cover] ERR id=${widget.drama.id} '
          '${DateTime.now().difference(started).inMilliseconds}ms $error',
        );
        return '';
      },
    );
  }

  @override
  void didUpdateWidget(covariant CachedCoverImage oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.repository != widget.repository) {
      oldWidget.repository.catalogUpdates.removeListener(_metadataChanged);
      widget.repository.catalogUpdates.addListener(_metadataChanged);
    }
    if (oldWidget.repository != widget.repository ||
        oldWidget.drama.id != widget.drama.id ||
        oldWidget.drama.cover != widget.drama.cover ||
        oldWidget.drama.source != widget.drama.source) {
      _coverFailed = _retryOnFailure = _staleCacheRetried = false;
      _failedPath = null;
      _coverRevision = widget.repository.catalogUpdates.coverRevision(
        widget.drama.id,
      );
      _file = _traceCover(widget.repository.cover(widget.drama));
    }
  }

  void _metadataChanged() {
    final revision = widget.repository.catalogUpdates.coverRevision(
      widget.drama.id,
    );
    if (revision == _coverRevision) return;
    _coverRevision = revision;
    _retryOnFailure = true;
    if (_coverFailed) _queueRetry();
  }

  void _queueRetry() {
    if (_retryQueued || !_retryOnFailure) return;
    _retryQueued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _retryQueued = false;
      if (!mounted || !_retryOnFailure) return;
      _retryOnFailure = false;
      _retry(_failedPath);
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  @override
  void dispose() {
    widget.repository.catalogUpdates.removeListener(_metadataChanged);
    super.dispose();
  }

  Future<void> _retry(String? path) async {
    if (path != null) {
      await ResizeImage.resizeIfNeeded(
        440,
        null,
        FileImage(File(path)),
      ).evict();
    }
    if (mounted) {
      setState(() {
        _coverFailed = _retryOnFailure = false;
        _failedPath = null;
        _file = _traceCover(
          widget.repository.cover(
            widget.repository.catalogUpdates.current(widget.drama),
            force: true,
          ),
        );
      });
    }
  }

  Widget _failed(String? path) {
    _coverFailed = true;
    _failedPath = path;
    if (_retryOnFailure) _queueRetry();
    return Center(
      child: IconButton(
        tooltip: '重试海报',
        onPressed: () => _retry(path),
        icon: AppIcon(AppIcons.refresh, color: Theme.of(context).colorScheme.onSurfaceVariant),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => FutureBuilder<String>(
    future: _file,
    builder: (context, snapshot) {
      if (snapshot.connectionState != ConnectionState.done) {
        return widget.placeholder;
      }
      if (snapshot.hasError || !snapshot.hasData || snapshot.data!.isEmpty) {
        return _failed(null);
      }
      return Image.file(
        File(snapshot.data!),
        fit: BoxFit.cover,
        cacheWidth: 440,
        excludeFromSemantics: true,
        // 首帧未就绪时继续显示占位（否则 Image 会先画一张空白，
        // 看起来和「一直没加载」完全一样，排查时极易误判）。
        frameBuilder: (context, child, frame, wasSyncLoaded) =>
            frame == null && !wasSyncLoaded ? widget.placeholder : child,
        errorBuilder: (_, error, stack) {
          // 同步缓存给出的路径可能已被原生/转码清理淘汰：作废缓存并
          // 自动重取一次（force 绕过同步表重新落盘），失败才落到
          // 「重试海报」按钮。旧行为是每次调用自然重下，不能因为加了
          // 同步表就让淘汰场景退化成手动重试。
          if (snapshot.data != null && snapshot.data!.isNotEmpty &&
              !_staleCacheRetried) {
            _staleCacheRetried = true;
            widget.repository.evictCoverPath(widget.drama);
            _retryOnFailure = true;
            _failedPath = snapshot.data;
            _queueRetry();
          }
          return _failed(snapshot.data);
        },
      );
    },
  );
}

class DramaTile extends StatelessWidget {
  const DramaTile({
    super.key,
    required this.drama,
    required this.repository,
    required this.onTap,
    this.subtitle,
    this.focusNode,
    this.onFocus,
    this.actions,
    this.badge,
    this.sourceTag,
    this.selected,
    this.onMore,
    this.onLongPress,
    this.blurred = false,
    this.posterKey,
    this.watched,
  });
  final Drama drama;

  /// 观看进度（「看到第 X 集」）：由调用方从 store.watched(id) 查询后传入，
  /// 组件不持有 store，保持无状态可复用；空值时海报不显示进度。
  final WatchEntry? watched;
  final AppRepository repository;
  final VoidCallback onTap;

  /// 模糊封面（首页「模糊封面」开关打开时由调用方传入）
  final bool blurred;

  /// 海报共享元素转场的源标记：传入后海报包防重影隐藏层，点卡进详情时
  /// 转场层按此 key 取实时位置（见 poster_transition.dart）。
  final GlobalKey? posterKey;
  final String? subtitle;
  final FocusNode? focusNode;
  final VoidCallback? onFocus;
  final Widget? actions;
  final String? badge;

  /// 封面左上角的站源小标（最近观看/追剧页：「来自哪个源」一眼可见）。
  /// 空串/未传不渲染。
  final String? sourceTag;
  final bool? selected;
  final VoidCallback? onMore;
  final VoidCallback? onLongPress;

  static double titleHeight(BuildContext context) {
    final scaler = MediaQuery.textScalerOf(context);
    // 手机横屏紧凑档文字降一档。
    final size = AppLayout.isTelevision(context)
        ? 17.0
        : AppLayout.landscapePhone(context)
        ? 12.5
        : 14.0;
    return scaler.scale(size) * 2.6;
  }

  static double subtitleHeight(BuildContext context) {
    final scaler = MediaQuery.textScalerOf(context);
    final size = AppLayout.isTelevision(context)
        ? 14.0
        : AppLayout.landscapePhone(context)
        ? 10.5
        : 12.0;
    return scaler.scale(size) * 1.3;
  }

  static double extentFor(BuildContext context, double width) =>
      (width * 1.5 + 13 + titleHeight(context) + subtitleHeight(context))
          .ceilToDouble();

  @override
  Widget build(BuildContext context) {
    final television = AppLayout.isTelevision(context);
    final compact = AppLayout.landscapePhone(context);
    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        AspectRatio(
          aspectRatio: 2 / 3,
          child: Stack(
            fit: StackFit.expand,
            children: [
              // 飞行源：包 KeyedSubtree 供转场取实时位置，FlightHider 在
              // 飞行进度过阈值后隐藏本体防重影（未传 key 时直通）。
              if (posterKey != null)
                PosterFlightHider(
                  posterKey: posterKey!,
                  child: KeyedSubtree(
                    key: posterKey,
                    child: DramaCover(
                      drama: drama,
                      repository: repository,
                      blurred: blurred,
                      watchedEpisode: watched?.episode,
                      viewsText: drama.views,
                      flags: DramaFlag.of(drama),
                    ),
                  ),
                )
              else
                DramaCover(
                  drama: drama,
                  repository: repository,
                  blurred: blurred,
                  watchedEpisode: watched?.episode,
                  viewsText: drama.views,
                  flags: DramaFlag.of(drama),
                ),
              // 站源小标：贴左上角，右上角留给「更多」/多选圆标。
              if (sourceTag != null && sourceTag!.isNotEmpty)
                Positioned(
                  left: 6,
                  top: 6,
                  right: actions != null && selected == null ? 44 : 6,
                  child: Align(
                    alignment: Alignment.topLeft,
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        color: Colors.black.withValues(alpha: .62),
                        borderRadius: BorderRadius.circular(6),
                      ),
                      child: Padding(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 5,
                          vertical: 2,
                        ),
                        child: Text(
                          sourceTag!,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            color: Colors.white,
                            fontSize: television ? 13 : (compact ? 9.5 : 10.5),
                            height: 1.25,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              if (badge != null && badge!.isNotEmpty)
                Positioned(
                  left: 6,
                  right: 6,
                  bottom: 6,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: Colors.black.withValues(alpha: .72),
                      borderRadius: BorderRadius.circular(6),
                    ),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 6,
                        vertical: 4,
                      ),
                      child: Text(
                        badge!,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 12,
                        ),
                      ),
                    ),
                  ),
                ),
              if (actions != null && selected == null)
                Positioned(top: 2, right: 2, child: actions!),
              if (selected != null)
                Positioned(
                  top: 6,
                  right: 6,
                  child: CircleAvatar(
                    radius: 16,
                    backgroundColor: selected!
                        ? Theme.of(context).colorScheme.primary
                        : Colors.black.withValues(alpha: .64),
                    child: selected!
                        ? AppIcon(AppIcons.check,
                            size: 22, color: Theme.of(context).colorScheme.onPrimary)
                        : AppIcon(AppIcons.radioUnchecked, size: 22, color: Colors.white),
                  ),
                ),
            ],
          ),
        ),
        const SizedBox(height: 9),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 2),
          child: SizedBox(
            height: titleHeight(context),
            child: Text(
              drama.title,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontWeight: FontWeight.w600,
                height: 1.3,
                fontSize: television ? 17 : (compact ? 12.5 : 14),
              ),
            ),
          ),
        ),
        const SizedBox(height: 4),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 2),
          child: SizedBox(
            height: subtitleHeight(context),
            child: Text(
              subtitle ?? drama.category,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: television ? 14 : (compact ? 10.5 : 12),
                height: 1.3,
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ),
        ),
      ],
    );
    if (television) {
      return CallbackShortcuts(
        bindings: {
          const SingleActivator(LogicalKeyboardKey.contextMenu): ?onMore,
        },
        child: RemoteTarget(
          focusNode: focusNode,
          onFocus: onFocus,
          onPressed: onTap,
          selected: selected ?? false,
          label:
              '${drama.title}，${drama.episodes}集${badge == null ? '' : '，$badge'}',
          child: content,
        ),
      );
    }
    return Semantics(
      button: true,
      selected: selected,
      label: '${drama.title}，${drama.episodes}集',
      child: InkWell(
        onTap: onTap,
        onLongPress: onLongPress ?? onMore,
        onSecondaryTap: onMore,
        borderRadius: BorderRadius.circular(14),
        child: PressableScale(child: content),
      ),
    );
  }
}

class StatusPanel extends StatelessWidget {
  const StatusPanel({
    super.key,
    required this.title,
    this.message = '',
    this.onRetry,
    this.icon,
    this.action = '重试',
    this.secondaryAction,
    this.extraActions,
  });
  final String title;
  final String message;
  final VoidCallback? onRetry;
  final Widget? icon;
  final String action;
  final Widget? secondaryAction;

  /// 主操作与次要操作之外的补充入口（如播放失败时的「换个源找」）。
  final Widget? extraActions;
  @override
  Widget build(BuildContext context) => Center(
    child: SingleChildScrollView(
      padding: const EdgeInsets.all(28),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          icon ?? AppIcon(AppIcons.movieFilter, size: 56, color: Theme.of(context).colorScheme.primary),
          const SizedBox(height: 20),
          Text(
            title,
            textAlign: TextAlign.center,
            style: Theme.of(context).textTheme.titleLarge,
          ),
          if (message.isNotEmpty) ...[
            const SizedBox(height: 12),
            Text(
              message,
              textAlign: TextAlign.center,
              style: TextStyle(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ],
          if (onRetry != null) ...[
            const SizedBox(height: 24),
            FilledButton.icon(
              autofocus: AppLayout.isTelevision(context),
              onPressed: onRetry,
              icon: AppIcon(AppIcons.refresh),
              label: Text(action),
            ),
          ],
          if (secondaryAction != null) ...[
            const SizedBox(height: 8),
            secondaryAction!,
          ],
          if (extraActions != null) ...[
            const SizedBox(height: 8),
            extraActions!,
          ],
        ],
      ),
    ),
  );
}

SliverGridDelegate dramaGridDelegate(BuildContext context, double width) {
  // 手机横屏紧凑档：/150 分母 + 行距收窄（869 宽 ≈ 6 列，横屏一屏
  // 从 4 列提到 6 列）；竖屏与桌面/TV 分档不变。
  final landscapeCompact = AppLayout.landscapePhone(context);
  final columns = width < 600
      ? 3
      : (width / (landscapeCompact ? 150 : 180)).ceil().clamp(4, 9);
  final spacing = width < 600 ? 10.0 : 18.0;
  final tileWidth = (width - (columns - 1) * spacing) / columns;
  return SliverGridDelegateWithFixedCrossAxisCount(
    crossAxisCount: columns,
    mainAxisSpacing: landscapeCompact ? 14 : 22,
    crossAxisSpacing: spacing,
    mainAxisExtent: DramaTile.extentFor(context, tileWidth),
  );
}

String formatPosition(double seconds) {
  final value = seconds.isFinite ? seconds.toInt().clamp(0, 999999) : 0;
  return '${value ~/ 60}:${(value % 60).toString().padLeft(2, '0')}';
}
