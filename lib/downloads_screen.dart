import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'app_layout.dart';
import 'core_bridge.dart';
import 'download_collections.dart';
import 'download_summary.dart';
import 'floating_card.dart';
import 'glass.dart';
import 'local_store.dart';
import 'local_media_screen.dart';
import 'media_pipeline.dart';
import 'models.dart';
import 'player_screen.dart';
import 'remote_widgets.dart';
import 'settings_screen.dart';
import 'widgets.dart';
import 'app_icons.dart';

class DownloadsScreen extends StatefulWidget {
  const DownloadsScreen({
    super.key,
    required this.repository,
    required this.store,
    this.embedded = false,
    this.playerBuilder,
    this.bottomInset = 0,
    this.topInset = 0,
  });
  final AppRepository repository;
  final LocalStore store;
  final bool embedded;
  @visibleForTesting
  final Widget Function(DramaDetail, int, double)? playerBuilder;

  /// 悬浮玻璃底栏出现时的内容底部避让高度。
  final double bottomInset;

  /// 悬浮玻璃顶栏的避让高度（手机端 > 0）。
  final double topInset;
  @override
  State<DownloadsScreen> createState() => _DownloadsScreenState();
}

class _CollectionMenu {
  const _CollectionMenu(this.collection);
  final DownloadCollection collection;
}

class _DownloadsScreenState extends State<DownloadsScreen> {
  Timer? _timer;
  final _search = TextEditingController();
  final _selected = <String>{};
  final _expanded = <String>{};
  final _listKey = GlobalKey<RemoteListState>();
  final _toolbarKey = GlobalKey<RemoteRowState>();
  final _batchKey = GlobalKey<RemoteRowState>();
  late final DownloadCollectionUpdater _updater;
  late final int _epoch;
  List<DownloadJob> _jobs = [];
  bool _loading = true,
      _refreshing = false,
      _opening = false,
      _selecting = false,
      _busy = false,
      _stopBatch = false;
  String? _error, _retryCommand;
  String _filter = 'all', _release = '', _operation = '';
  bool get _allowed =>
      widget.store.profileEpoch == _epoch && widget.store.canDownload;
  List<DownloadCollection> get _collections => downloadCollections(
    _jobs,
    query: _search.text,
    filter: _filter,
    release: _release,
  );

  @override
  void initState() {
    super.initState();
    // 用户正在看下载页：清空全局汇总徽标，避免边看边累计。
    DownloadSummary.instance.markSeen();
    _epoch = widget.store.profileEpoch;
    _updater = DownloadCollectionUpdater(widget.repository, widget.store)
      ..addListener(_changed);
    widget.store.addListener(_changed);
    _refresh();
    _timer = Timer.periodic(const Duration(seconds: 2), (_) => _refresh());
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    _stopBatch = true;
    _timer?.cancel();
    _search.dispose();
    widget.store.removeListener(_changed);
    _updater.removeListener(_changed);
    _updater.dispose();
    super.dispose();
  }

  Future<void> _refresh() async {
    if (_refreshing || !_allowed) return;
    _refreshing = true;
    try {
      final jobs = await widget.repository.downloads();
      if (mounted && _allowed) {
        _selected.retainAll(jobs.map((job) => job.id));
        // 核心按内容指纹返回同一份列表实例（见 core_bridge 的 downloads）：
        // 2 秒一次的轮询在状态没变时不能 setState 重建整页。
        if (!identical(jobs, _jobs) || _error != null) {
          setState(() {
            _jobs = jobs;
            _error = null;
          });
        }
      }
    } catch (error) {
      final message = friendlyError(error);
      if (mounted && _allowed && _error != message) {
        setState(() => _error = message);
      }
    } finally {
      _refreshing = false;
      if (mounted && _loading) setState(() => _loading = false);
    }
  }

  void _message(String message) {
    if (mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(message)));
    }
  }

  Future<void> _batch(String command, Iterable<DownloadJob> source) async {
    if (_busy || !_allowed) return;
    final jobs = source
        .where(
          (job) => switch (command) {
            'pause' => job.active,
            'resume' => job.resumable,
            'archive' => job.completed && !job.archived,
            'restore' => job.completed && job.archived,
            'remove' => true,
            _ => false,
          },
        )
        .toList();
    if (jobs.isEmpty) {
      _message('没有适合此操作的任务');
      return;
    }
    if (command == 'remove') {
      final completed = jobs.where((job) => job.completed).length;
      final accepted = await showFloatingDialog<bool>(
        context: context,
        barrierLabel: '删除所选',
        title: Text(completed > 0 ? '删除所选视频？' : '取消所选下载？'),
        content: Text(
          '共 ${jobs.length} 项${completed > 0 ? '，包含 $completed 个已下载视频' : ''}，文件也会删除。\n需要保留视频时，请选择"清理任务，保留视频"。',
        ),
        actions: [
          TextButton(
            autofocus: AppLayout.isTelevision(context),
            onPressed: () => Navigator.pop(context, false),
            child: const Text('保留'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('确认删除'),
          ),
        ],
      );
      if (accepted != true || !mounted || !_allowed) return;
    }
    setState(() {
      _busy = true;
      _stopBatch = false;
      _retryCommand = null;
    });
    final failures = <String, String>{};
    var completed = 0;
    try {
      for (var offset = 0; offset < jobs.length; offset += 500) {
        if (!mounted || !_allowed || _stopBatch) break;
        setState(
          () => _operation =
              '正在处理 ${math.min(offset + 500, jobs.length)}/${jobs.length} 项',
        );
        final ids = jobs
            .sublist(offset, math.min(offset + 500, jobs.length))
            .map((job) => job.id)
            .toList();
        try {
          final result = await widget.repository.controlDownloadBatch(
            command,
            ids,
          );
          if (!mounted || !_allowed) return;
          completed += result.completed.length;
          // 继续/重试会让任务重新活跃：唤醒全局汇总轮询，别让它停摆。
          if (command == 'resume' && result.completed.isNotEmpty) {
            DownloadSummary.instance.poke();
          }
          _selected.removeAll(result.completed);
          failures.addAll(result.failures);
        } catch (error) {
          failures.addAll({for (final id in ids) id: friendlyError(error)});
        }
      }
      if (!mounted || !_allowed) return;
      if (failures.isNotEmpty) {
        _selected.addAll(failures.keys);
        _selecting = true;
        _retryCommand = command;
        _message(
          '已处理 $completed 项，${failures.length} 项失败：${failures.values.first}',
        );
      } else {
        _message(
          _stopBatch
              ? '已停止，已处理 $completed 项'
              : command == 'archive'
              ? '已清理 $completed 项任务，视频仍可本地播放'
              : '已处理 $completed 项',
        );
      }
      await _refresh();
    } finally {
      if (mounted) {
        setState(() {
          _busy = false;
          _operation = '';
        });
      }
    }
  }

  Future<void> _update(Drama drama) async {
    await _updater.update(drama);
    if (mounted && _allowed) {
      _message(_updater.error ?? _updater.status);
      await _refresh();
    }
  }

  /// 解析一集的时长：优先用任务记录，缺失时打开本地播放会话探测。
  Future<int> _resolveJobDurationMs(DownloadJob job) async {
    if (job.durationMs > 0) return job.durationMs;
    final plan = await widget.repository.localPlayback(job.drama, job.episode);
    if (plan == null) {
      throw AppFailure('第 ${job.episode.number} 集本地文件不可用');
    }
    try {
      final probe = await FFmpegExecutor().probe(plan.url);
      if (probe.duration > 0) return (probe.duration * 1000).round();
      throw AppFailure('无法读取第 ${job.episode.number} 集时长');
    } finally {
      // 探测用的本地会话用完即还，避免占着播放通道。
      if (plan.session.isNotEmpty) {
        unawaited(widget.repository.release(plan.session));
      }
    }
  }

  /// 手动补缓存所选任务的离线弹幕：带进度对话框逐集拉取，结束给汇总。
  /// 对齐上游 #263 的「仅补未缓存 / 全部更新」交互，这里简化为按所选
  /// 任务执行（已缓存的集由核心侧覆盖更新）。
  Future<void> _cacheDanmaku(Iterable<DownloadJob> source) async {
    if (_busy || !_allowed) return;
    // 只处理已下载的任务：未完成的集没有本地文件，弹幕也无从按时间切片。
    final jobs = source.where((job) => job.completed).toList();
    if (jobs.isEmpty) {
      _message('没有已下载的任务可缓存弹幕');
      return;
    }
    final messenger = ScaffoldMessenger.of(context);
    final navigator = Navigator.of(context, rootNavigator: true);
    setState(() {
      _busy = true;
      _stopBatch = false;
      _retryCommand = null;
    });
    final progress = ValueNotifier(0);
    var stopped = false;
    showDialog<void>(
      context: context,
      barrierDismissible: false,
      builder: (context) => PopScope(
        canPop: false,
        child: AlertDialog(
          title: const Text('缓存弹幕'),
          content: ValueListenableBuilder(
            valueListenable: progress,
            builder: (context, count, _) => Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text('已处理 $count / ${jobs.length} 集'),
                const SizedBox(height: 16),
                LinearProgressIndicator(value: count / jobs.length),
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => stopped = true,
              child: const Text('停止'),
            ),
          ],
        ),
      ),
    );
    var succeeded = 0;
    var totalItems = 0;
    final failures = <String>[];
    for (final job in jobs) {
      if (stopped || !mounted || !_allowed) break;
      try {
        final durationMs = await _resolveJobDurationMs(job);
        if (stopped) break;
        totalItems += await widget.repository.cacheDownloadDanmaku(
          job.id,
          durationMs: durationMs,
        );
        succeeded++;
      } catch (error) {
        failures.add(friendlyError(error));
      }
      progress.value++;
    }
    navigator.pop();
    progress.dispose();
    if (mounted) {
      setState(() {
        _busy = false;
        _operation = '';
      });
    }
    await _refresh();
    messenger.showSnackBar(
      SnackBar(
        content: Text(
          stopped
              ? '已停止，已缓存 $succeeded 集弹幕（共 $totalItems 条）'
              : failures.isEmpty
              ? '已缓存 $succeeded 集弹幕，共 $totalItems 条'
              : '已缓存 $succeeded 集，${failures.length} 集失败：${failures.first}',
        ),
      ),
    );
  }

  Future<void> _play(DownloadJob job) async {
    if (_opening || !_allowed) return;
    _opening = true;
    final completed =
        _jobs
            .where((entry) => entry.completed && entry.drama.id == job.drama.id)
            .toList()
          ..sort((a, b) => a.episode.number.compareTo(b.episode.number));
    final index = completed.indexWhere((entry) => entry.id == job.id);
    if (index < 0) {
      _opening = false;
      return;
    }
    final detail = DramaDetail(
      job.drama,
      completed.map((entry) => entry.episode).toList(),
    );
    final saved = widget.store.episodeWatched(job.drama.id, job.episode.number);
    final position = saved != null && !saved.finished ? saved.position : 0.0;
    try {
      await Navigator.of(context).push(
        MaterialPageRoute<void>(
          builder: (_) =>
              widget.playerBuilder?.call(detail, index, position) ??
              PlayerScreen(
                detail: detail,
                initialIndex: index,
                initialPosition: position,
                repository: widget.repository,
                store: widget.store,
                localOnly: true,
              ),
        ),
      );
    } finally {
      _opening = false;
      if (mounted) await _refresh();
    }
  }

  void _select(Iterable<DownloadJob> jobs) {
    final ids = jobs.map((job) => job.id).toSet();
    setState(() {
      _selecting = true;
      if (ids.every(_selected.contains)) {
        _selected.removeAll(ids);
      } else {
        _selected.addAll(ids);
      }
    });
  }

  Future<void> _filters() async {
    var state = _filter, release = _release;
    final result = await showFloatingDialog<bool>(
      context: context,
      barrierLabel: '筛选下载合集',
      width: 340,
      title: const Text('筛选下载合集'),
      content: StatefulBuilder(
        builder: (context, change) => SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Text('任务状态'),
              const SizedBox(height: 8),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final entry in const {
                    'all': '全部任务',
                    'pending': '未完成',
                    'active': '进行中',
                    'paused': '已暂停',
                    'failed': '失败',
                    'completed': '已下载',
                    'archived': '已保留视频',
                  }.entries)
                    ChoiceChip(
                      label: Text(entry.value),
                      selected: state == entry.key,
                      onSelected: (_) => change(() => state = entry.key),
                    ),
                ],
              ),
              const SizedBox(height: 20),
              const Text('剧集状态'),
              const SizedBox(height: 8),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final entry in const {
                    '': '全部',
                    'ongoing': '连载中',
                    'finished': '已完结',
                  }.entries)
                    ChoiceChip(
                      label: Text(entry.value),
                      selected: release == entry.key,
                      onSelected: (_) => change(() => release = entry.key),
                    ),
                ],
              ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context, false),
          child: const Text('取消'),
        ),
        FilledButton(
          onPressed: () => Navigator.pop(context, true),
          child: const Text('应用'),
        ),
      ],
    );
    if (result == true && mounted) {
      setState(() {
        _filter = state;
        _release = release;
      });
    }
  }

  List<Widget> _titleActions(List<DownloadCollection> collections) => [
    if (_selecting) ...[
      IconButton(
        tooltip: '全选当前',
        onPressed: _busy
            ? null
            : () => _select(collections.expand((c) => c.jobs)),
        icon: AppIcon(AppIcons.selectAll),
      ),
      IconButton(
        tooltip: '退出多选',
        onPressed: _busy
            ? null
            : () => setState(() {
                _selecting = false;
                _selected.clear();
                _retryCommand = null;
              }),
        icon: AppIcon(AppIcons.close),
      ),
    ] else ...[
      IconButton(
        tooltip: '筛选下载合集',
        onPressed: _filters,
        icon: Badge(
          isLabelVisible: _filter != 'all' || _release.isNotEmpty,
          child: AppIcon(AppIcons.filter),
        ),
      ),
      IconButton(
        tooltip: '多选下载任务',
        onPressed: () => setState(() => _selecting = true),
        icon: AppIcon(AppIcons.checklist),
      ),
      IconButton(
        key: const ValueKey('download-local-media'),
        tooltip: '本地媒体与合并',
        onPressed: () => Navigator.push(
          context,
          MaterialPageRoute<void>(
            builder: (_) => LocalMediaScreen(
              repository: widget.repository,
              store: widget.store,
            ),
          ),
        ),
        icon: AppIcon(AppIcons.videoLibrary),
      ),
      IconButton(
        key: const ValueKey('download-storage'),
        tooltip: '下载目录与空间',
        onPressed: _openStorage,
        icon: AppIcon(AppIcons.folder),
      ),
    ],
    PopupMenuButton<String>(
      key: const ValueKey('download-queue-actions'),
      tooltip: '队列操作',
      enabled: !_busy,
      onSelected: (value) {
        if (value == 'refresh') {
          _refresh();
        } else {
          _batch(value, _jobs);
        }
      },
      itemBuilder: (_) => const [
        PopupMenuItem(value: 'pause', child: Text('全部暂停')),
        PopupMenuItem(value: 'resume', child: Text('全部继续')),
        PopupMenuItem(value: 'archive', child: Text('清理已完成任务，保留视频')),
        PopupMenuItem(value: 'refresh', child: Text('刷新记录')),
      ],
    ),
  ];

  Widget _collection(DownloadCollection collection) {
    final count = collection.jobs
        .where((job) => _selected.contains(job.id))
        .length;
    final expanded = _expanded.contains(collection.drama.id);
    return Card(
      child: ListTile(
        leading: _selecting
            ? Checkbox(
                tristate: true,
                value: count == 0
                    ? false
                    : count == collection.jobs.length
                    ? true
                    : null,
                onChanged: _busy ? null : (_) => _select(collection.jobs),
              )
            : expanded ? AppIcon(AppIcons.folderOpen) : AppIcon(AppIcons.folder),
        title: Text(
          collection.drama.title,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(fontWeight: FontWeight.w600),
        ),
        subtitle: Text(
          '${collection.completed}/${collection.jobs.length} 集已下载 · ${storageSize(collection.bytes)}'
          '${collection.active > 0 ? ' · ${collection.active} 项进行中' : ''}${collection.failed > 0 ? ' · ${collection.failed} 项失败' : ''}',
        ),
        onTap: () => setState(() {
          if (!_expanded.remove(collection.drama.id)) {
            _expanded.add(collection.drama.id);
          }
        }),
        trailing: PopupMenuButton<String>(
          tooltip: '${collection.drama.title} · 合集操作',
          enabled: !_busy,
          onSelected: (value) {
            if (value == 'update') {
              _update(collection.drama);
            } else if (value == 'select') {
              _select(collection.jobs);
            } else if (value == 'danmaku') {
              _cacheDanmaku(collection.jobs);
            } else {
              _batch(value, collection.jobs);
            }
          },
          itemBuilder: (_) => [
            PopupMenuItem(
              value: 'update',
              enabled: !_updater.busy,
              child: const Text('更新本剧 · 补充新增与缺失'),
            ),
            const PopupMenuItem(value: 'danmaku', child: Text('缓存本合集弹幕')),
            const PopupMenuItem(value: 'select', child: Text('选择本合集')),
            const PopupMenuItem(value: 'pause', child: Text('暂停本合集')),
            const PopupMenuItem(value: 'resume', child: Text('继续 / 重试本合集')),
            const PopupMenuItem(value: 'archive', child: Text('清理已完成任务，保留视频')),
            if (_filter == 'archived')
              const PopupMenuItem(value: 'restore', child: Text('恢复到任务列表')),
            const PopupMenuItem(value: 'remove', child: Text('取消任务并删除视频')),
          ],
        ),
      ),
    );
  }

  Widget _episode(DownloadJob job) => Padding(
    padding: const EdgeInsets.only(left: 12),
    child: Card(
      key: ValueKey('download-task-${job.id}'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ListTile(
            leading: _selecting
                ? Checkbox(
                    value: _selected.contains(job.id),
                    onChanged: _busy ? null : (_) => _select([job]),
                  )
                : job.completed
                    ? AppIcon(AppIcons.offlinePin)
                    : job.state == 'failed'
                    ? AppIcon(AppIcons.error)
                    : AppIcon(AppIcons.downloading),
            title: Text(
              '第 ${job.episode.number} 集${job.episode.vip ? ' · VIP' : ''}',
            ),
            subtitle: Text(
              '${job.archived ? '已保留视频' : job.stateLabel} · ${storageSize(job.bytes)}'
              '${job.actualQuality > 0 ? ' · ${job.actualQuality}P' : ''}${job.error.isNotEmpty ? '\n${job.error}' : ''}',
            ),
            onTap: _busy
                ? null
                : _selecting
                ? () => _select([job])
                : job.completed
                ? () => _play(job)
                : null,
            trailing: _selecting
                ? null
                : PopupMenuButton<String>(
                    enabled: !_busy,
                    tooltip: '分集操作',
                    onSelected: (value) {
                      if (value == 'play') {
                        _play(job);
                      } else if (value == 'danmaku') {
                        _cacheDanmaku([job]);
                      } else {
                        _batch(value, [job]);
                      }
                    },
                    itemBuilder: (_) => [
                      if (job.completed)
                        const PopupMenuItem(value: 'play', child: Text('本地播放')),
                      if (job.completed)
                        const PopupMenuItem(
                          value: 'danmaku',
                          child: Text('缓存弹幕'),
                        ),
                      if (job.active)
                        const PopupMenuItem(value: 'pause', child: Text('暂停')),
                      if (job.resumable)
                        const PopupMenuItem(
                          value: 'resume',
                          child: Text('继续 / 重试'),
                        ),
                      if (job.completed)
                        PopupMenuItem(
                          value: job.archived ? 'restore' : 'archive',
                          child: Text(job.archived ? '恢复任务' : '清理任务，保留视频'),
                        ),
                      PopupMenuItem(
                        value: 'remove',
                        child: Text(job.completed ? '删除视频' : '取消下载'),
                      ),
                    ],
                  ),
          ),
          if (!job.completed)
            LinearProgressIndicator(
              value: job.progress > 0 || !job.active ? job.progress : null,
              minHeight: 2,
            ),
        ],
      ),
    ),
  );

  Widget _batchBar() => Material(
    color: Theme.of(context).colorScheme.surfaceContainerHighest,
    child: SafeArea(
      top: false,
      child: Padding(
        padding: const EdgeInsets.all(8),
        child: Wrap(
          spacing: 6,
          runSpacing: 4,
          alignment: WrapAlignment.center,
          children: [
            if (_busy)
              TextButton(
                onPressed: () => setState(() => _stopBatch = true),
                child: const Text('停止批量操作'),
              )
            else ...[
              for (final entry in const {
                'pause': '暂停',
                'resume': '继续 / 重试',
                'archive': '保留视频',
                'remove': '删除',
              }.entries)
                TextButton(
                  onPressed: _selected.isEmpty
                      ? null
                      : () => _batch(
                          entry.key,
                          _jobs.where((job) => _selected.contains(job.id)),
                        ),
                  child: Text(entry.value),
                ),
              TextButton(
                onPressed: _selected.isEmpty
                    ? null
                    : () => _cacheDanmaku(_selectedJobs),
                child: const Text('缓存弹幕'),
              ),
              if (_retryCommand != null)
                FilledButton(
                  onPressed: () => _batch(
                    _retryCommand!,
                    _jobs.where((job) => _selected.contains(job.id)),
                  ),
                  child: const Text('重试失败项'),
                ),
            ],
          ],
        ),
      ),
    ),
  );

  Iterable<DownloadJob> get _selectedJobs =>
      _jobs.where((job) => _selected.contains(job.id));

  void _openStorage() {
    Navigator.push(
      context,
      MaterialPageRoute<void>(
        builder: (_) => StorageScreen(
          repository: widget.repository,
          store: widget.store,
        ),
      ),
    );
  }

  Future<void> _televisionSearch() async {
    final value = await showDialog<String>(
      context: context,
      builder: (_) => TelevisionSearchDialog(
        title: '搜索下载合集',
        initialValue: _search.text,
      ),
    );
    if (value == null || !mounted) return;
    setState(() => _search.text = value);
  }

  Future<void> _queueActions() async {
    final value = await showDialog<String>(
      context: context,
      builder: (_) => const TelevisionActionDialog(
        title: '队列操作',
        options: [
          TelevisionAction(
            value: 'pause',
            label: '全部暂停',
            description: '暂停所有进行中的下载任务',
            icon: AppIcon(AppIcons.pause),
          ),
          TelevisionAction(
            value: 'resume',
            label: '全部继续',
            description: '继续或重试可恢复的任务',
            icon: AppIcon(AppIcons.play),
          ),
          TelevisionAction(
            value: 'archive',
            label: '清理已完成任务',
            description: '从任务列表移除，保留已下载视频',
            icon: AppIcon(AppIcons.archive),
          ),
          TelevisionAction(
            value: 'refresh',
            label: '刷新记录',
            description: '重新读取本机下载记录',
            icon: AppIcon(AppIcons.refresh),
          ),
        ],
      ),
    );
    if (value == null || !mounted) return;
    if (value == 'refresh') {
      await _refresh();
    } else {
      await _batch(value, _jobs);
    }
  }

  Future<void> _collectionActions(DownloadCollection collection) async {
    final value = await showDialog<String>(
      context: context,
      builder: (_) => TelevisionActionDialog(
        title: collection.drama.title,
        options: [
          TelevisionAction(
            value: 'update',
            label: '更新本剧',
            description: '补充新增与缺失的分集',
            icon: AppIcon(AppIcons.cloudDownload),
            enabled: !_updater.busy,
          ),
          TelevisionAction(
            value: 'danmaku',
            label: '缓存弹幕',
            description: '为已下载分集补齐离线弹幕',
            icon: AppIcon(AppIcons.danmaku),
          ),
          const TelevisionAction(
            value: 'select',
            label: '选择本合集',
            description: '把整部剧加入多选',
            icon: AppIcon(AppIcons.checklist),
          ),
          const TelevisionAction(
            value: 'pause',
            label: '暂停本合集',
            icon: AppIcon(AppIcons.pause),
          ),
          const TelevisionAction(
            value: 'resume',
            label: '继续 / 重试本合集',
            icon: AppIcon(AppIcons.play),
          ),
          const TelevisionAction(
            value: 'archive',
            label: '清理已完成任务',
            description: '保留视频，从任务列表移除',
            icon: AppIcon(AppIcons.archive),
          ),
          if (_filter == 'archived')
            const TelevisionAction(
              value: 'restore',
              label: '恢复到任务列表',
              icon: AppIcon(AppIcons.unarchive),
            ),
          const TelevisionAction(
            value: 'remove',
            label: '取消任务并删除视频',
            icon: AppIcon(AppIcons.delete),
          ),
        ],
      ),
    );
    if (value == null || !mounted) return;
    if (value == 'update') {
      await _update(collection.drama);
    } else if (value == 'select') {
      _select(collection.jobs);
    } else if (value == 'danmaku') {
      await _cacheDanmaku(collection.jobs);
    } else {
      await _batch(value, collection.jobs);
    }
  }

  Future<void> _episodeActions(DownloadJob job) async {
    final value = await showDialog<String>(
      context: context,
      builder: (_) => TelevisionActionDialog(
        title: '${job.drama.title} · 第 ${job.episode.number} 集',
        options: [
          if (job.completed)
            const TelevisionAction(
              value: 'play',
              label: '本地播放',
              icon: AppIcon(AppIcons.playCircle),
            ),
          if (job.completed)
            const TelevisionAction(
              value: 'danmaku',
              label: '缓存弹幕',
              description: '拉取本集离线弹幕',
              icon: AppIcon(AppIcons.danmaku),
            ),
          if (job.active)
            const TelevisionAction(
              value: 'pause',
              label: '暂停',
              icon: AppIcon(AppIcons.pause),
            ),
          if (job.resumable)
            const TelevisionAction(
              value: 'resume',
              label: '继续 / 重试',
              icon: AppIcon(AppIcons.play),
            ),
          if (job.completed)
            TelevisionAction(
              value: job.archived ? 'restore' : 'archive',
              label: job.archived ? '恢复任务' : '清理任务，保留视频',
              icon: AppIcon(AppIcons.archive),
            ),
          TelevisionAction(
            value: 'remove',
            label: job.completed ? '删除视频' : '取消下载',
            icon: AppIcon(AppIcons.delete),
          ),
        ],
      ),
    );
    if (value == null || !mounted) return;
    if (value == 'play') {
      await _play(job);
    } else if (value == 'danmaku') {
      await _cacheDanmaku([job]);
    } else {
      await _batch(value, [job]);
    }
  }

  Widget _televisionToolbar(List<DownloadCollection> collections) {
    final actions = <(String, String, Widget, VoidCallback?)>[
      (
        'search',
        _search.text.isEmpty ? '搜索' : '搜索：${_search.text}',
        AppIcon(AppIcons.search),
        _televisionSearch,
      ),
      (
        'filter',
        _filter == 'all' && _release.isEmpty ? '筛选' : '筛选：已设置',
        AppIcon(AppIcons.filter),
        _filters,
      ),
      if (_selecting) ...[
        (
          'select-all',
          '全选',
          AppIcon(AppIcons.selectAll),
          _busy ? null : () => _select(collections.expand((c) => c.jobs)),
        ),
        (
          'exit-select',
          '退出多选',
          AppIcon(AppIcons.close),
          _busy
              ? null
              : () => setState(() {
                  _selecting = false;
                  _selected.clear();
                  _retryCommand = null;
                }),
        ),
      ] else ...[
        (
          'select',
          '多选',
          AppIcon(AppIcons.checklist),
          _busy ? null : () => setState(() => _selecting = true),
        ),
        (
          'local',
          '本地媒体',
          AppIcon(AppIcons.videoLibrary),
          () => Navigator.push(
            context,
            MaterialPageRoute<void>(
              builder: (_) => LocalMediaScreen(
                repository: widget.repository,
                store: widget.store,
              ),
            ),
          ),
        ),
        ('queue', '队列操作', AppIcon(AppIcons.tune), _busy ? null : _queueActions),
        ('storage', '下载目录', AppIcon(AppIcons.folder), _openStorage),
      ],
      ('refresh', '刷新', AppIcon(AppIcons.refresh), _refresh),
    ];
    return RemoteRow(
      key: _toolbarKey,
      itemKeys: [for (final action in actions) action.$1],
      autofocus: true,
      onExitDown: () => _listKey.currentState?.focusCurrent(),
      itemBuilder: (_, index, node, onFocus) => RemoteButton(
        key: ValueKey('tv-download-${actions[index].$1}'),
        label: actions[index].$2,
        icon: actions[index].$3,
        focusNode: node,
        onFocus: onFocus,
        onPressed: actions[index].$4,
      ),
    );
  }

  Widget _televisionBatchBar() {
    final actions = <(String, String, Widget, VoidCallback?)>[
      if (_busy)
        (
          'stop',
          '停止批量操作',
          AppIcon(AppIcons.stop),
          () => setState(() => _stopBatch = true),
        )
      else ...[
        (
          'pause',
          '暂停',
          AppIcon(AppIcons.pause),
          _selected.isEmpty ? null : () => _batch('pause', _selectedJobs),
        ),
        (
          'resume',
          '继续',
          AppIcon(AppIcons.play),
          _selected.isEmpty ? null : () => _batch('resume', _selectedJobs),
        ),
        (
          'archive',
          '保留视频',
          AppIcon(AppIcons.archive),
          _selected.isEmpty ? null : () => _batch('archive', _selectedJobs),
        ),
        (
          'danmaku',
          '缓存弹幕',
          AppIcon(AppIcons.danmaku),
          _selected.isEmpty ? null : () => _cacheDanmaku(_selectedJobs),
        ),
        (
          'remove',
          '删除',
          AppIcon(AppIcons.delete),
          _selected.isEmpty ? null : () => _batch('remove', _selectedJobs),
        ),
        if (_retryCommand != null)
          (
            'retry',
            '重试失败项',
            AppIcon(AppIcons.refresh),
            () => _batch(_retryCommand!, _selectedJobs),
          ),
        (
          'exit-select',
          '退出多选',
          AppIcon(AppIcons.close),
          () => setState(() {
            _selecting = false;
            _selected.clear();
            _retryCommand = null;
          }),
        ),
      ],
    ];
    return Material(
      color: Theme.of(context).colorScheme.surfaceContainerHighest,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.all(8),
          child: RemoteRow(
            key: _batchKey,
            itemKeys: [for (final action in actions) action.$1],
            onExitUp: () => _listKey.currentState?.focusCurrent(),
            itemBuilder: (_, index, node, onFocus) => RemoteButton(
              key: ValueKey('tv-download-batch-${actions[index].$1}'),
              label: actions[index].$2,
              icon: actions[index].$3,
              focusNode: node,
              onFocus: onFocus,
              onPressed: actions[index].$4,
            ),
          ),
        ),
      ),
    );
  }

  Widget _collectionTile(
    DownloadCollection collection, {
    FocusNode? focusNode,
    VoidCallback? onFocus,
  }) {
    final count = collection.jobs
        .where((job) => _selected.contains(job.id))
        .length;
    final expanded = _expanded.contains(collection.drama.id);
    return RemoteListTile(
      key: ValueKey('download-collection-${collection.drama.id}'),
      title: collection.drama.title,
      subtitle:
          '${_selecting ? '$count/${collection.jobs.length} 集已选 · ' : ''}'
          '${collection.completed}/${collection.jobs.length} 集已下载 · ${storageSize(collection.bytes)}'
          '${collection.active > 0 ? ' · ${collection.active} 项进行中' : ''}'
          '${collection.failed > 0 ? ' · ${collection.failed} 项失败' : ''}'
          '${expanded ? ' · 已展开' : ' · 按确认展开分集'}',
      leading: expanded
          ? AppIcon(AppIcons.folderOpen, size: 28)
          : AppIcon(AppIcons.folder, size: 28),
      trailing: _selecting && count == collection.jobs.length
          ? AppIcon(AppIcons.checkCircleFilled, size: 24)
          : AppIcon(AppIcons.chevronRight, size: 24),
      focusNode: focusNode,
      onFocus: onFocus,
      onPressed: () {
        if (_selecting) {
          _select(collection.jobs);
          return;
        }
        setState(() {
          if (!_expanded.remove(collection.drama.id)) {
            _expanded.add(collection.drama.id);
          }
        });
      },
    );
  }

  Widget _episodeTile(
    DownloadJob job, {
    FocusNode? focusNode,
    VoidCallback? onFocus,
  }) {
    final selected = _selected.contains(job.id);
    return RemoteListTile(
      key: ValueKey('download-task-${job.id}'),
      title: '第 ${job.episode.number} 集${job.episode.vip ? ' · VIP' : ''}',
      subtitle:
          '${_selecting ? '${selected ? '已选' : '未选'} · ' : ''}'
          '${job.archived ? '已保留视频' : job.stateLabel} · ${storageSize(job.bytes)}'
          '${job.actualQuality > 0 ? ' · ${job.actualQuality}P' : ''}'
          '${job.active ? ' · ${(job.progress * 100).round()}%' : ''}',
      leading: job.completed
          ? AppIcon(AppIcons.offlinePin, size: 28)
          : job.state == 'failed'
          ? AppIcon(AppIcons.error, size: 28)
          : AppIcon(AppIcons.downloading, size: 28),
      trailing: selected
          ? AppIcon(AppIcons.checkCircleFilled, size: 24)
          : AppIcon(AppIcons.chevronRight, size: 24),
      focusNode: focusNode,
      onFocus: onFocus,
      onPressed: _busy
          ? null
          : _selecting
          ? () => _select([job])
          : () => _episodeActions(job),
    );
  }

  @override
  Widget build(BuildContext context) {
    if (!_allowed) {
      // 之前直接返回裸 StatusPanel：切用户/关权限后整页变成无标题、无返回
      // 入口的空白面板（嵌入式 tab 甚至退不出去）。
      return Scaffold(
        appBar: AppBar(
          flexibleSpace: const TopFog(),
          title: const Text('下载合集'),
        ),
        body: const StatusPanel(
          title: '当前用户无权访问下载',
          message: '请返回后重新操作。',
        ),
      );
    }
    final collections = _collections;
    final television = AppLayout.isTelevision(context);
    final rows = <Object>[
      for (final collection in collections) ...[
        collection,
        if (_expanded.contains(collection.drama.id)) ...[
          if (television) _CollectionMenu(collection),
          ...collection.jobs,
        ],
      ],
    ];
    final title = _selecting ? '已选 ${_selected.length} 项' : '下载合集';
    final actions = _titleActions(collections);
    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (widget.embedded)
          Padding(
            // 手机端首页 extendBodyBehindAppBar：嵌入的标题等固定行必须让出
            // 悬浮玻璃顶栏整体高度（topInset=状态栏+顶栏），与 SavedLibrary 头部同款。
            padding: EdgeInsets.fromLTRB(16, 4 + widget.topInset, 4, 0),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.titleLarge,
                  ),
                ),
                if (!television) ...actions,
              ],
            ),
          ),
        if (television)
          Padding(
            padding: const EdgeInsets.fromLTRB(8, 4, 8, 0),
            child: _televisionToolbar(collections),
          )
        else
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
            child: TextField(
              controller: _search,
              onChanged: (_) => setState(() {}),
              decoration: InputDecoration(
                hintText: '搜索剧名、站源或分类',
                prefixIcon: AppIcon(AppIcons.search),
                suffixIcon: _search.text.isEmpty
                    ? null
                    : IconButton(
                        tooltip: '清空搜索',
                        onPressed: () => setState(_search.clear),
                        icon: AppIcon(AppIcons.close),
                      ),
              ),
            ),
          ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 4),
          child: Text(
            '${collections.length} 部 · ${collections.fold<int>(0, (sum, c) => sum + c.jobs.length)} 集'
            '${_filter == 'archived' ? ' · 已清理任务，视频仍保留' : ''}',
            style: Theme.of(context).textTheme.bodySmall,
          ),
        ),
        if (_updater.busy || _busy) LinearProgressIndicator(minHeight: 2),
        if (_updater.busy || _busy)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    _busy ? _operation : _updater.status,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
                if (_updater.busy)
                  TextButton(
                    onPressed: _updater.cancel,
                    child: const Text('停止'),
                  ),
              ],
            ),
          ),
        if (_error != null && _jobs.isNotEmpty)
          Padding(padding: const EdgeInsets.all(12), child: Text(_error!)),
        Expanded(
          child: _loading
              ? const Center(child: CircularProgressIndicator())
              : _error != null && _jobs.isEmpty
              ? StatusPanel(
                  title: '无法读取下载记录',
                  message: _error!,
                  onRetry: _refresh,
                )
              : rows.isEmpty
              ? StatusPanel(
                  title: _jobs.isEmpty ? '还没有下载任务' : '暂无符合条件的任务',
                  message: '在剧集详情选择下载，或调整筛选查看已保留的视频。',
                  icon: AppIcon(AppIcons.download),
                )
              : television
              ? RemoteList(
                  key: _listKey,
                  itemKeys: [
                    for (var index = 0; index < rows.length; index++)
                      switch (rows[index]) {
                        DownloadCollection collection =>
                          'c-${collection.drama.id}',
                        DownloadJob job => 'j-${job.id}',
                        _CollectionMenu menu => 'm-${menu.collection.drama.id}',
                        _ => 'row-$index',
                      },
                  ],
                  itemExtent: RemoteListTile.extentFor(context),
                  spacing: 8,
                  padding: const EdgeInsets.fromLTRB(12, 4, 12, 20),
                  onExitUp: () => _toolbarKey.currentState?.focusCurrent(),
                  onExitDown: _selecting
                      ? () => _batchKey.currentState?.focusCurrent()
                      : null,
                  itemBuilder: (_, index, node, onFocus) =>
                      switch (rows[index]) {
                        DownloadCollection collection => _collectionTile(
                          collection,
                          focusNode: node,
                          onFocus: onFocus,
                        ),
                        DownloadJob job => _episodeTile(
                          job,
                          focusNode: node,
                          onFocus: onFocus,
                        ),
                        _CollectionMenu menu => RemoteListTile(
                          title: '合集操作',
                          subtitle: '更新本剧、选择、暂停、继续、清理或删除整部剧',
                          leading: AppIcon(AppIcons.moreHoriz, size: 26),
                          focusNode: node,
                          onFocus: onFocus,
                          onPressed: () => _collectionActions(menu.collection),
                        ),
                        _ => const SizedBox.shrink(),
                      },
                )
              : ListView.builder(
                  // 顶部只留 4：topInset 已由上方嵌入标题行让出，避免双重留白；
                  // 底部仍要 bottomInset 让开悬浮玻璃底栏（无批量操作栏时的滚动尽头）。
                  padding: EdgeInsets.fromLTRB(
                    12,
                    4,
                    12,
                    20 + widget.bottomInset,
                  ),
                  itemCount: rows.length,
                  itemBuilder: (_, index) => switch (rows[index]) {
                    DownloadCollection collection => _collection(collection),
                    DownloadJob job => _episode(job),
                    _ => const SizedBox.shrink(),
                  },
                ),
        ),
        if (_selecting)
          Padding(
            // 手机端悬浮玻璃底栏（extendBody）同理：批量操作栏让出 bottomInset。
            padding: EdgeInsets.only(bottom: widget.bottomInset),
            child: television ? _televisionBatchBar() : _batchBar(),
          ),
      ],
    );
    if (widget.embedded) return body;
    return CallbackShortcuts(
      bindings: {
        // 返回键交给系统 popRoute，避免与 goBack 键事件双通道各弹一层。
        const SingleActivator(LogicalKeyboardKey.escape): () =>
            Navigator.of(context).maybePop(),
      },
      child: Scaffold(
        appBar: AppBar(
          flexibleSpace: const TopFog(),
          title: Text(title),
          actions: AppLayout.isTelevision(context) ? null : actions,
        ),
        body: SafeArea(top: false, child: body),
      ),
    );
  }
}
