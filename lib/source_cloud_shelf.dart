import 'package:flutter/material.dart';

import 'app_scaffold.dart';
import 'core_bridge.dart';
import 'detail_screen.dart';
import 'folme.dart';
import 'local_store.dart';
import 'models.dart';
import 'widgets.dart';

/// 站源账号数据页：拉模块的 favorites（云端追剧书架）或 history（观看
/// 历史）动作，点按进详情页继续观看。模块未声明 cloudShelf 能力时入口
/// 不出现。
class SourceCloudShelfScreen extends StatefulWidget {
  const SourceCloudShelfScreen({
    super.key,
    required this.repository,
    required this.store,
    required this.source,
    this.sourceName = '',
    this.mode = SourceCloudShelfMode.shelf,
  });

  final AppRepository repository;
  final LocalStore store;
  final String source;
  final String sourceName;

  /// 页面形态：追剧书架（favorites）或观看历史（history）。
  final SourceCloudShelfMode mode;

  @override
  State<SourceCloudShelfScreen> createState() =>
      _SourceCloudShelfScreenState();
}

/// 账号数据页形态。
enum SourceCloudShelfMode { shelf, history }

/// 列表条目：模块 accountParse(favorites/history) 的 items 字段
/// （id/title/cover/episodes/updatedAt；history 另有 episode=看到第几集），
/// 缺字段按空处理。
class _ShelfItem {
  const _ShelfItem({
    required this.id,
    this.title = '',
    this.cover = '',
    this.episodes = 0,
    this.updatedAt = 0,
    this.episode = 0,
  });

  final String id;
  final String title;
  final String cover;
  final int episodes;
  final int updatedAt;

  /// 观看历史：看到第几集（模块回执 episode，书架模式为 0）。
  final int episode;

  factory _ShelfItem.fromJson(Map<Object?, Object?> json) {
    String text(Object? value) => '$value'.trim();
    return _ShelfItem(
      id: text(json['id']),
      title: text(json['title']),
      cover: text(json['cover']),
      episodes: intValue(json['episodes']),
      updatedAt: intValue(json['updatedAt']),
      episode: intValue(json['episode']),
    );
  }
}

class _SourceCloudShelfScreenState extends State<SourceCloudShelfScreen> {
  final _scroll = ScrollController();
  List<_ShelfItem> _items = const [];
  String? _error;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  /// 拉取账号数据列表。[showSpinner] 仅首次进页为 true（整页转圈）；
  /// 下拉刷新传 false，保留旧列表靠刷新指示器反馈，避免网格闪没。
  Future<void> _load({bool showSpinner = false}) async {
    if (showSpinner) setState(() => _loading = true);
    try {
      final result = await widget.repository.sourceAccountData(
        widget.source,
        widget.mode == SourceCloudShelfMode.history ? 'history' : 'favorites',
        {},
      );
      final rawItems = result is Map ? result['items'] : null;
      final items = <_ShelfItem>[];
      if (rawItems is List) {
        for (final row in rawItems) {
          if (row is Map) {
            final item = _ShelfItem.fromJson(Map<Object?, Object?>.from(row));
            if (item.id.isNotEmpty) items.add(item);
          }
        }
      }
      if (!mounted) return;
      setState(() {
        _items = items;
        _error = rawItems is List ? null : '追剧列表返回格式已变化';
        _loading = false;
      });
    } catch (failure) {
      if (!mounted) return;
      setState(() {
        _error = '$failure';
        _loading = false;
      });
    }
  }

  void _open(_ShelfItem item) {
    Navigator.push<void>(
      context,
      MaterialPageRoute(
        builder: (_) => DetailScreen(
          drama: Drama(
            id: item.id,
            source: widget.source,
            title: item.title,
            cover: item.cover,
            episodes: item.episodes,
          ),
          repository: widget.repository,
          store: widget.store,
        ),
      ),
    );
  }

  /// 收藏时间：只到天（书架按收藏先后排序，精确到分秒没有阅读价值）。
  String _collectedAt(_ShelfItem item) {
    if (item.updatedAt <= 0) return '';
    final date = DateTime.fromMillisecondsSinceEpoch(item.updatedAt);
    final now = DateTime.now();
    final sameYear = date.year == now.year;
    final month = date.month.toString().padLeft(2, '0');
    final day = date.day.toString().padLeft(2, '0');
    return sameYear ? '$month-$day' : '${date.year}-$month-$day';
  }

  Widget _body(ColorScheme colors) {
    final isHistory = widget.mode == SourceCloudShelfMode.history;
    if (_loading) return const Center(child: CircularProgressIndicator());
    if (_items.isEmpty) {
      final failure = _error;
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                failure == null ? Icons.video_library_outlined : Icons.cloud_off,
                size: 48,
                color: colors.onSurfaceVariant,
              ),
              const SizedBox(height: 12),
              Text(
                failure ?? (isHistory ? '还没有观看记录，去看几集吧' : '追剧书架还是空的，去红果 App 收藏几部剧吧'),
                textAlign: TextAlign.center,
                style: TextStyle(color: colors.onSurfaceVariant),
              ),
              if (failure != null) ...[
                const SizedBox(height: 12),
                TextButton(onPressed: _load, child: const Text('重试')),
              ],
            ],
          ),
        ),
      );
    }
    return FogRefresh(
      onRefresh: () async {
        await _load();
      },
      refreshFailed: () => _error != null,
      displacement: 6,
      child: GridView.builder(
        physics: const AlwaysScrollableScrollPhysics(),
        controller: _scroll,
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 24),
        gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
          maxCrossAxisExtent: 140,
          // 与相关目录页同构：格子高度 = 宽/0.52，避免窄列溢出。
          childAspectRatio: 0.52,
          crossAxisSpacing: 12,
          mainAxisSpacing: 16,
        ),
        itemCount: _items.length,
        itemBuilder: (context, index) {
          final item = _items[index];
          // 历史条目副标题优先显示看到第几集；书架条目显示收藏时间。
          final subtitle = isHistory && item.episode > 0
              ? '看到第 ${item.episode} 集'
              : _collectedAt(item);
          return InkWell(
            borderRadius: BorderRadius.circular(8),
            onTap: () => _open(item),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // 封面内部是 Stack，必须有界高度：网格给的是高度无限的外框。
                AspectRatio(
                  aspectRatio: 0.74,
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(8),
                    child: DramaCover(
                      drama: Drama(
                        id: item.id,
                        source: widget.source,
                        title: item.title,
                        cover: item.cover,
                        episodes: item.episodes,
                      ),
                      repository: widget.repository,
                    ),
                  ),
                ),
                const SizedBox(height: 6),
                Text(
                  item.title.isEmpty ? '未命名剧集' : item.title,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: Theme.of(context).textTheme.bodySmall,
                ),
                if (subtitle.isNotEmpty)
                  Text(
                    subtitle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 11,
                      color: colors.onSurfaceVariant,
                    ),
                  ),
              ],
            ),
          );
        },
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final pageTitle = widget.mode == SourceCloudShelfMode.history
        ? '观看历史'
        : '云端追剧';
    final subtitle = widget.sourceName.isEmpty
        ? pageTitle
        : '${widget.sourceName} · $pageTitle';
    return AppScaffold(
      titleWidget: Text(subtitle),
      actions: [
        IconButton(
          tooltip: '重新加载',
          icon: const Icon(Icons.refresh),
          onPressed: _loading ? null : _load,
        ),
      ],
      body: _body(Theme.of(context).colorScheme),
    );
  }
}
