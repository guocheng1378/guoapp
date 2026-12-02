import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'core_bridge.dart';
import 'error_text.dart';
import 'live_sources_pane.dart';
import 'floating_card.dart';
import 'folme.dart';
import 'glass.dart';
import 'local_store.dart';
import 'custom_sources.dart';
import 'models.dart';
import 'source_status.dart';
import 'app_icons.dart';
import 'tvbox_import.dart';

String sourceTimestamp(DateTime? value) {
  if (value == null) return '尚无记录';
  final local = value.toLocal();
  String two(int number) => number.toString().padLeft(2, '0');
  return '${local.month}/${local.day} ${two(local.hour)}:${two(local.minute)}';
}

/// 站源页的视图：
/// - [all]：站源管理——模块源与自定义源合并一页，加源/导入/开关/检测都在这里；
/// - [custom]：只看用户自建源（兼容旧入口）；
/// - [builtin]：只管直播源与 TVBox 导入（站源列表已移到 [all]）。
enum SourcesScreenMode { builtin, custom, all }

class SourcesScreen extends StatefulWidget {
  const SourcesScreen({
    super.key,
    required this.repository,
    required this.store,
    this.mode = SourcesScreenMode.builtin,
    this.initialSource,
    this.drama,
  });

  final AppRepository repository;
  final LocalStore store;
  final SourcesScreenMode mode;
  final String? initialSource;
  final Drama? drama;

  @override
  State<SourcesScreen> createState() => _SourcesScreenState();
}

class _SourcesScreenState extends State<SourcesScreen> {
  final _statuses = <String, SourceStatus>{};
  final _errors = <String, String>{};
  final _pending = <String>{};
  final _revisions = <String, int>{};
  final _expandedHealth = <String>{};
  final _expandedCategories = <String>{};
  // 自定义直播源分区默认展开（与站源分类的默认收起不同，便于一眼看到）。
  bool _liveExpanded = true;
  Timer? _timer;
  bool _polling = false;
  bool _bulk = false;
  int _ticks = 0;

  @override
  void initState() {
    super.initState();
    // 从剧卡「站源诊断」进入时自动展开目标站源所在分类，其余分类默认收起。
    final initial = widget.initialSource;
    if (initial != null) {
      final site = SourceSite.byId(initial);
      if (site != null) _expandedCategories.add(_categoryIdOf(site));
    }
    unawaited(_refresh());
    _timer = Timer.periodic(const Duration(seconds: 1), (_) {
      _ticks++;
      if (_statuses.values.any((status) => status.retryAt != null)) {
        setState(() {});
      }
      if (_ticks % 2 == 0 &&
          (_statuses.values.any((status) => status.running) ||
              // 空闲兜底轮询从 10s 放宽到 30s：此前停在站源页会每 10 秒
              // 把全部源（最多 25 个）并发拉一遍，纯耗流量与电量。
              _ticks % 30 == 0)) {
        unawaited(_refresh());
      }
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  bool get _customMode => widget.mode == SourcesScreenMode.custom;
  bool get _allMode => widget.mode == SourcesScreenMode.all;
  // builtin 现在只承载直播 + TVBox，不再列站源。
  bool get _liveOnly => widget.mode == SourcesScreenMode.builtin;

  /// 当前视图可见的站源：[all] 显示模块源 + 自定义源；[custom] 只看自建源；
  /// [builtin] 不列站源（只直播/TVBox）。都延续「未解锁隐藏黄果类/成人类」。
  List<SourceSite> visibleSources() {
    if (_liveOnly) return const [];
    return widget.store.permittedSources.where((source) {
      final isCustom = source.id.startsWith('custom-');
      if (_customMode && !isCustom) return false;
      // 受限隐藏按 classKey 判定：改分类覆盖（如自定义源移入黄果类）
      // 与官方黄果名单同口径，否则弹窗标了「黄果类（当前）」列表却仍显示。
      return widget.store.restrictedUnlocked ||
          !(source.classKey == 'huangguo' || source.classKey == 'adult');
    }).toList();
  }

  Future<void> _refresh() async {
    if (_polling) return;
    _polling = true;
    final epoch = widget.store.profileEpoch;
    try {
      await Future.wait([
        for (final source in visibleSources())
          (() async {
            final revision = _revisions[source.id] ?? 0;
            try {
              final status = await widget.repository.sourceStatus(source.id);
              if (!mounted ||
                  epoch != widget.store.profileEpoch ||
                  revision != (_revisions[source.id] ?? 0)) {
                return;
              }
              setState(() {
                _statuses[source.id] = status;
                _errors.remove(source.id);
              });
            } catch (error) {
              if (mounted &&
                  epoch == widget.store.profileEpoch &&
                  revision == (_revisions[source.id] ?? 0)) {
                setState(() => _errors[source.id] = error.toString());
              }
            }
          })(),
      ]);
    } finally {
      _polling = false;
    }
  }

  Future<void> _run(SourceSite source, String operation) async {
    if (_pending.contains(source.id)) return;
    final epoch = widget.store.profileEpoch;
    setState(() {
      _pending.add(source.id);
      _errors.remove(source.id);
      _revisions[source.id] = (_revisions[source.id] ?? 0) + 1;
      if (operation == 'check' || operation == 'checkCatalog') {
        _expandedHealth.add(source.id);
      }
    });
    try {
      final status = operation == 'cancel'
          ? await widget.repository.cancelSourceJob(source.id)
          : await widget.repository.startSourceJob(
              source.id,
              operation,
              drama: source.id == widget.drama?.source ? widget.drama : null,
            );
      if (mounted && epoch == widget.store.profileEpoch) {
        setState(() => _statuses[source.id] = status);
      }
    } catch (error) {
      if (mounted && epoch == widget.store.profileEpoch) {
        setState(() => _errors[source.id] = error.toString());
      }
    } finally {
      if (mounted) setState(() => _pending.remove(source.id));
    }
  }

  /// 批量检测进行中标记；再次点按批量按钮请求停止。
  bool _checkAllRunning = false;
  bool _checkAllStopRequested = false;

  /// 一键检测全部：逐个对启用中的站源跑「仅检测目录」，顺序执行避免
  /// 任务互相挤占；每个源等检测收尾（或超时）再轮到下一个。再次点按
  /// 批量按钮可中途停止，已出的检测结果保留。
  Future<void> _checkAll() async {
    if (_checkAllRunning) {
      _checkAllStopRequested = true;
      return;
    }
    final epoch = widget.store.profileEpoch;
    setState(() {
      _checkAllRunning = true;
      _checkAllStopRequested = false;
    });
    try {
      final targets = visibleSources()
          .where((source) => widget.store.sourceEnabled(source.id))
          .toList();
      for (var i = 0; i < targets.length; i++) {
        if (!mounted ||
            _checkAllStopRequested ||
            epoch != widget.store.profileEpoch) {
          return;
        }
        final source = targets[i];
        try {
          await widget.repository.startSourceJob(source.id, 'checkCatalog');
        } catch (_) {
          continue; // 单源触发失败不阻断批量，结果里会显示该源旧状态。
        }
        // 等待当前源检测收尾：轮询状态，单源上限 90 秒防卡死队列。
        final deadline = DateTime.now().add(const Duration(seconds: 90));
        while (mounted &&
            !_checkAllStopRequested &&
            epoch == widget.store.profileEpoch) {
          await Future<void>.delayed(const Duration(seconds: 2));
          try {
            final status = await widget.repository.sourceStatus(source.id);
            if (mounted && epoch == widget.store.profileEpoch) {
              setState(() => _statuses[source.id] = status);
            }
            if (status.running != true || DateTime.now().isAfter(deadline)) {
              break;
            }
          } catch (_) {
            break;
          }
        }
      }
    } finally {
      if (mounted) {
        setState(() => _checkAllRunning = false);
      } else {
        _checkAllRunning = false;
      }
    }
  }

  /// 弹出一次管理员密码验证。ok 为 false 表示用户取消，error 非空表示验证失败。
  Future<({bool ok, String? error})> _askAdminPin(String title) async {
    final pinController = TextEditingController();
    final confirmed = await showFloatingDialog<bool>(
      context: context,
      barrierLabel: title,
      title: Text(title),
      content: TextField(
        controller: pinController,
        obscureText: true,
        autofocus: true,
        decoration: const InputDecoration(labelText: '管理员密码'),
        onSubmitted: (_) => Navigator.pop(context, true),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context, false),
          child: const Text('取消'),
        ),
        TextButton(
          onPressed: () => Navigator.pop(context, true),
          child: const Text('确认'),
        ),
      ],
    );
    if (confirmed != true || !mounted) {
      pinController.dispose();
      return (ok: false, error: null);
    }
    final error = await widget.store.verifyAdminPin(pinController.text);
    pinController.dispose();
    if (!mounted) return (ok: false, error: null);
    return (ok: true, error: error);
  }

  void _showMessage(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(
      context,
    ).showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _toggle(SourceSite source, bool enabled) async {
    setState(() => _errors.remove(source.id));
    if (enabled && SourceSite.isRestricted(source.id)) {
      final result = await _askAdminPin('开启 ${source.name} 需要密码');
      if (!result.ok) return;
      if (result.error != null) {
        setState(() => _errors[source.id] = result.error!);
        return;
      }
    }
    try {
      await widget.store.setSourceEnabled(source.id, enabled);
      if (enabled) unawaited(_refresh());
    } catch (error) {
      if (mounted) setState(() => _errors[source.id] = error.toString());
    }
  }

  /// 一键开启/关闭当前用户可见的全部站源：一次验证密码、一次提交。
  Future<void> _setAll(bool enabled) async {
    if (_bulk) return;
    final sources = visibleSources();
    if (sources.isEmpty) return;
    setState(() {
      _bulk = true;
      _errors.clear();
    });
    try {
      if (enabled &&
          sources.any((source) => SourceSite.isRestricted(source.id))) {
        final result = await _askAdminPin('开启全部站源需要密码');
        if (!result.ok || !mounted) return;
        if (result.error != null) {
          _showMessage(result.error!);
          return;
        }
      }
      await widget.store.setSourceSwitches({
        for (final source in sources) source.id: enabled,
      });
      if (enabled) unawaited(_refresh());
    } catch (error) {
      _showMessage(error.toString());
    } finally {
      if (mounted) setState(() => _bulk = false);
    }
  }

  /// 统一添加入口：TVBox 配置批量导入，单个 CMS 站点 / 直播订阅智能识别。
  /// 导入前批量预检站点活性，失联源默认不导入并在摘要里列出。
  Future<void> _importTvbox() async {
    final plan = await showTvboxImportDialog(context);
    if (plan == null || !mounted) return;
    final outcome = await applyTvboxImport(
      store: widget.store,
      publish: (sources) => widget.repository.setCustomSources(sources),
      plan: plan,
      probe: probeTvboxSites,
    );
    if (outcome.sitesAdded > 0) unawaited(_refresh());
    if (!mounted) return;
    final detail = [
      ...outcome.unreachableSites.take(5),
      ...outcome.errors.take(3),
    ];
    _showMessage(
      detail.isEmpty
          ? outcome.summary
          : '${outcome.summary}\n${detail.join('\n')}',
    );
  }

  /// 修改自定义站源归类：弹四类选择（短剧类/视频类/黄果类/成人类，
  /// 本地类不开放手选）；黄果类只是界面分区，底层内容类型不变。
  /// 改完本地落盘 + 全量下发 Go 核心，与删除同模式。
  Future<void> _changeCustomCategory(SourceSite source) async {
    // 三枚举内容类型 + 黄果类分区覆盖；当前项按 classKey（分区口径）标记。
    final options = <String>[...CustomSourceSpec.categories, 'huangguo'];
    final selected = await showDialog<String>(
      context: context,
      builder: (context) => SimpleDialog(
        title: Text('「${source.name}」归到哪类？'),
        children: [
          for (final classKey in options)
            SimpleDialogOption(
              key: ValueKey('recategorize-${source.id}-$classKey'),
              onPressed: () => Navigator.pop(context, classKey),
              child: Text(
                SourceSite.classLabel(classKey) +
                    (source.classKey == classKey ? '（当前）' : ''),
              ),
            ),
        ],
      ),
    );
    if (selected == null || !mounted) return;
    // 选黄果类只改界面分区，底层内容类型保持原值（本地包源取 spec 的
    // 真实 category，避免 SourceSite 侧的 local 档混入）；选三枚举则清掉
    // 分区覆盖，按所选内容类型归类。
    final spec = widget.store.customSources.firstWhere(
      (item) => item.id == source.id,
    );
    final category = selected == 'huangguo' ? spec.category : selected;
    try {
      await widget.store.updateCustomSourceClassification(
        source.id,
        category: category,
        section: selected == 'huangguo' ? 'huangguo' : '',
      );
    } catch (error) {
      _showMessage(friendlyError(error));
      return;
    }
    try {
      await widget.repository.setCustomSources(widget.store.customSources);
    } catch (error) {
      // 本地已改但核心同步失败：明确告知，等下次全量同步才会一致。
      if (mounted) {
        _showMessage('本地已修改，但同步到播放核心失败：${friendlyError(error)}');
      }
      return;
    }
    if (mounted) {
      _showMessage('已归到${SourceSite.classLabel(selected)}');
    }
  }

  /// 删除自定义站源：本地落盘 + 全量下发 Go 核心 + 清理本页轮询状态。
  Future<void> _removeCustom(SourceSite source) async {
    try {
      await widget.store.removeCustomSource(source.id);
    } catch (error) {
      _showMessage(friendlyError(error));
      return;
    }
    try {
      await widget.repository.setCustomSources(widget.store.customSources);
    } catch (error) {
      // 本地已删但核心同步失败：明确告知，别让未捕获异常静默丢在后台，
      // 核心残留的源要等下次全量同步才会消失。
      if (mounted) {
        _showMessage('本地已删除，但同步到播放核心失败：${friendlyError(error)}');
      }
    }
    if (mounted) {
      setState(() {
        _statuses.remove(source.id);
        _errors.remove(source.id);
        _revisions.remove(source.id);
      });
    }
    _showMessage('已删除自定义站源');
  }

  Future<void> _copy(SourceSite source, SourceStatus status) async {
    final text = StringBuffer('${source.name}\n');
    text.writeln(
      '缓存 ${status.count} 部，更新 ${sourceTimestamp(status.updatedAt)}',
    );
    final health = status.health;
    if (health != null) {
      text.writeln('${health.label} · ${sourceTimestamp(health.checkedAt)}');
      if (health.sample.isNotEmpty) text.writeln('检测剧集：${health.sample}');
      for (final step in health.steps) {
        text.writeln('${step.name}：${step.message}');
        // 密钥步骤命中缓存时不会发请求，host 为空、状态 0：这行不是失败，
        // 只是噪音，不写进诊断。
        if (step.host.isNotEmpty) {
          text.writeln(
            '${step.host} HTTP ${step.httpStatus} · ${step.elapsedMs} ms',
          );
        }
        if (step.cfRay.isNotEmpty) text.writeln('CF Ray: ${step.cfRay}');
      }
    }
    if (status.error.isNotEmpty) {
      // 这一行来自最近一次播放/解析失败，与健康检查不是同一次操作；
      // 带上时间戳，避免用户把「检查全通过」和「取流失败」误读成自相矛盾。
      final at = status.finishedAt == null
          ? ''
          : ' · ${sourceTimestamp(status.finishedAt)}';
      text.writeln('最近一次播放/解析失败$at：${status.error}');
    }
    if (status.storageError.isNotEmpty) text.writeln(status.storageError);
    await Clipboard.setData(ClipboardData(text: text.toString()));
    if (mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('诊断信息已复制')));
    }
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: widget.store,
    builder: (context, _) {
      final sources = visibleSources()
        ..sort((a, b) {
          final aFirst = a.id == widget.initialSource ? 0 : 1;
          final bFirst = b.id == widget.initialSource ? 0 : 1;
          if (aFirst != bFirst) return aFirst.compareTo(bFirst);
          // 失联站源沉底显示：不隐藏不删除，站点可能复活；其余保持原序。
          // 管理员手动排序（sourceOrder 非空）优先于失联沉底——强制沉底
          // 会和拖动后的顺序打架，此时失联只显角标不再挪位置。
          if (widget.store.sourceOrder.isNotEmpty) return 0;
          final aStale = _statuses[a.id]?.stale == true ? 1 : 0;
          final bStale = _statuses[b.id]?.stale == true ? 1 : 0;
          return aStale.compareTo(bStale);
        });
      final viewPaddingBottom = MediaQuery.viewPaddingOf(context).bottom;
      final paddingBottom = MediaQuery.paddingOf(context).bottom;
      final bottomInset = viewPaddingBottom > paddingBottom
          ? viewPaddingBottom
          : paddingBottom;
      return Scaffold(
        appBar: AppBar(
          flexibleSpace: const TopFog(),
          title: Text(switch (widget.mode) {
            SourcesScreenMode.custom => '自定义站源',
            SourcesScreenMode.all => '站源管理',
            SourcesScreenMode.builtin => '直播与导入',
          }),
          actions: [
            // 统一添加入口：TVBox 配置、CMS 站点、直播订阅都在同一个对话框识别。
            if (widget.store.profile.admin)
              IconButton(
                key: const ValueKey('sources-import-tvbox'),
                tooltip: '添加站源 / 直播订阅',
                onPressed: _importTvbox,
                icon: AppIcon(AppIcons.add),
              ),
            if ((_allMode || _customMode) &&
                widget.store.profile.admin &&
                sources.isNotEmpty) ...[
              IconButton(
                key: const ValueKey('sources-check-all'),
                tooltip: _checkAllRunning ? '批量检测中，点按停止' : '一键检测全部（仅目录）',
                onPressed: _bulk ? null : () => _checkAll(),
                icon: AppIcon(_checkAllRunning ? AppIcons.close : AppIcons.networkCheck),
              ),
              IconButton(
                key: const ValueKey('sources-enable-all'),
                tooltip: '一键开启全部（受限站源需要管理员密码）',
                onPressed: _bulk ? null : () => _setAll(true),
                icon: AppIcon(AppIcons.doneAll),
              ),
              IconButton(
                key: const ValueKey('sources-disable-all'),
                tooltip: '一键关闭全部',
                onPressed: _bulk ? null : () => _setAll(false),
                icon: AppIcon(AppIcons.removeDone),
              ),
            ],
          ],
        ),
        body: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 960),
            child: FogRefresh(
              onRefresh: () => _refresh(),
              refreshFailed: () => _errors.isNotEmpty,
              // 胶囊停在视口顶 6px（视口顶已在顶栏之下）。
              displacement: 6,
              child: ListView(
                padding: EdgeInsets.fromLTRB(16, 16, 16, 16 + bottomInset),
                children: [
                  Padding(
                    padding: const EdgeInsets.only(bottom: 16),
                    child: Text(
                      _liveOnly
                          ? '这里管理自填直播源与站源添加；内置直播频道在首页「电视直播」查看。'
                          : '模块源与自定义站源的开关、更新、检测，以及站源与直播订阅的添加都在这里。',
                    ),
                  ),
                  if (_liveOnly && widget.store.profile.admin)
                    ListTile(
                      key: const ValueKey('sources-import-tvbox-tile'),
                      contentPadding: EdgeInsets.zero,
                      leading: const Icon(Icons.playlist_add),
                      title: const Text('添加站源 / 直播订阅'),
                      subtitle: const Text(
                        '粘贴 TVBox 配置、CMS 站点或直播订阅链接，或导入本地配置包',
                      ),
                      trailing: const Icon(Icons.chevron_right),
                      onTap: _importTvbox,
                    ),
                  if (!_liveOnly) ...[
                    if (sources.isEmpty) _emptyState(_customMode),
                    ..._categorizedSources(sources),
                    const Divider(height: 24),
                  ],
                  _liveSourcesSection(theme: Theme.of(context)),
                ],
              ),
            ),
          ),
        ),
      );
    },
  );

  /// 空态：自定义站源页给图标 + 引导按钮（原来只有孤零零一行文字）。
  Widget _emptyState(bool customMode) {
    final theme = Theme.of(context);
    final canAdd = customMode && widget.store.profile.admin;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 40, horizontal: 24),
      child: Column(
        children: [
          Icon(
            customMode ? Icons.playlist_add : Icons.dns_outlined,
            size: 48,
            color: theme.colorScheme.onSurfaceVariant,
          ),
          const SizedBox(height: 16),
          Text(
            customMode ? '还没有添加自定义站源' : '当前用户没有可用内置源',
            textAlign: TextAlign.center,
            style: theme.textTheme.titleMedium,
          ),
          const SizedBox(height: 8),
          Text(
            customMode
                ? '粘贴 TVBox 配置、CMS 站点地址或直播订阅链接即可添加。'
                : '请联系管理员为当前用户开放内置站源。',
            textAlign: TextAlign.center,
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
          if (canAdd) ...[
            const SizedBox(height: 20),
            FilledButton.icon(
              key: const ValueKey('custom-source-empty-add'),
              onPressed: _importTvbox,
              icon: const Icon(Icons.add),
              label: const Text('添加站源 / 直播订阅'),
            ),
          ],
        ],
      ),
    );
  }

  /// 站源归属的分类 id（与 _categorizedSources 的分区一致）。
  /// 按 classKey 判定：改分类覆盖（自定义源/模块源移类）后与实际分区对齐。
  String _categoryIdOf(SourceSite site) => switch (site.classKey) {
    'huangguo' => 'huangguo',
    'adult' => 'adult',
    'local' => 'local',
    'shortDrama' => 'short',
    _ => 'video',
  };

  /// 自定义直播源分区：与独立「直播源管理」页共用同一份面板逻辑，
  /// 让「内置站源」页一处管全（TVBox 站源 + 自填直播源）。
  Widget _liveSourcesSection({required ThemeData theme}) {
    const sectionId = 'live-sources';
    final expanded = _liveExpanded;
    final count = widget.store.liveSourceEntries.length;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        InkWell(
          key: const ValueKey('category-toggle-$sectionId'),
          onTap: () => setState(() => _liveExpanded = !_liveExpanded),
          borderRadius: BorderRadius.circular(8),
          child: _categoryHeader(
            '自定义直播源',
            count,
            const Icon(Icons.live_tv, size: 20),
            '自填 m3u/txt 订阅 · 与内置直播合并',
            expanded: expanded,
          ),
        ),
        if (expanded)
          LiveSourcesPane(
            store: widget.store,
            repository: widget.repository,
            compact: true,
          ),
      ],
    );
  }

  List<Widget> _categorizedSources(List<SourceSite> sources) {
    // 四分类：短剧类 / 视频类 / 黄果类 / 成人类。每组默认收起，点区头展开，
    // 避免几十个源卡把页面拉得过长；黄果类成员（黄果系入口 + 黄豆/野果/剧果）
    // 抽出独立成区；成人类源默认关闭、开启需管理员密码。
    // 黄果类与成人类整组隐藏，仅在「关于」浮卡连点 5 次解锁后显示
    // （调用方已按 restrictedUnlocked 过滤入参）。
    // 分区统一按 classKey 判定（含改分类覆盖）：改分类弹窗标「当前」用的
    // 就是 classKey，这里若仍按官方黄果名单/内容类型分桶，改完分类分区
    // 不动，界面与弹窗口径就对不上了。
    final huangguo = sources
        .where((site) => site.classKey == 'huangguo')
        .toList();
    final rest = sources
        .where((site) => site.classKey != 'huangguo')
        .toList();
    final shortDrama = rest
        .where((site) => site.classKey == 'shortDrama')
        .toList();
    // 视频类恒以真果·鉴打头；管理员手动排序（sourceOrder 非空）时让位——
    // values 已按手动序输出，再硬置顶会把拖动后的顺序顶回去。
    final video = widget.store.sourceOrder.isEmpty
        ? SourceSite.orderVideoGroup(
            rest.where((site) => site.classKey == 'video'),
          )
        : rest.where((site) => site.classKey == 'video').toList();
    final local = rest.where((site) => site.classKey == 'local').toList();
    final adult = rest.where((site) => site.classKey == 'adult').toList();
    return [
      if (shortDrama.isNotEmpty)
        _categorySection(
          id: 'short',
          title: '短剧类',
          count: shortDrama.length,
          icon: AppIcon(AppIcons.smartDisplay, size: 20),
          subtitle: '竖屏短剧',
          sources: shortDrama,
        ),
      if (video.isNotEmpty)
        _categorySection(
          id: 'video',
          title: '视频类',
          count: video.length,
          icon: AppIcon(AppIcons.movie, size: 20),
          subtitle: '横版播放 · 多线路与清晰度',
          sources: video,
        ),
      if (local.isNotEmpty)
        _categorySection(
          id: 'local',
          title: '本地类',
          count: local.length,
          icon: AppIcon(AppIcons.folder, size: 20),
          subtitle: '本地配置包导入 · 独立分区',
          sources: local,
        ),
      if (huangguo.isNotEmpty)
        _categorySection(
          id: 'huangguo',
          title: '黄果类',
          count: huangguo.length,
          icon: AppIcon(AppIcons.hub, size: 20),
          subtitle: '黄果系入口 · 精选与热门短剧',
          sources: huangguo,
        ),
      if (adult.isNotEmpty)
        _categorySection(
          id: 'adult',
          title: '成人类',
          count: adult.length,
          icon: AppIcon(AppIcons.lock, size: 20),
          subtitle: '默认关闭 · 开启需管理员密码',
          sources: adult,
        ),
    ];
  }

  Widget _categorySection({
    required String id,
    required String title,
    required int count,
    required Widget icon,
    required String subtitle,
    required List<SourceSite> sources,
  }) {
    final expanded = _expandedCategories.contains(id);
    // 拖动排序（对齐上游 guoapp #186）：仅管理员、未锁定、区内源数 > 1
    // 时启用；长按卡片进入拖动，松手即落盘为全局手动序。
    final canReorder =
        widget.store.profile.admin &&
        !widget.store.locked &&
        sources.length > 1;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        InkWell(
          key: ValueKey('category-toggle-$id'),
          onTap: () => setState(() {
            if (expanded) {
              _expandedCategories.remove(id);
            } else {
              _expandedCategories.add(id);
            }
          }),
          borderRadius: BorderRadius.circular(8),
          child: _categoryHeader(
            title,
            count,
            icon,
            subtitle,
            expanded: expanded,
          ),
        ),
        if (expanded)
          canReorder
              // 分区内拖动：shrinkWrap 嵌进外层滚动列表，不自带滚动手势；
              // 拖动只重排本区 id，其他分区的相对位置不动（见 _reorderSection）。
              ? ReorderableListView(
                  shrinkWrap: true,
                  physics: const NeverScrollableScrollPhysics(),
                  buildDefaultDragHandles: false,
                  padding: EdgeInsets.zero,
                  // onReorderItem 已代为修正「往尾部插时 newIndex 减一」，
                  // 回调里直接按收到的下标重排。
                  onReorderItem: (oldIndex, newIndex) =>
                      _reorderSection(sources, oldIndex, newIndex),
                  // 拖动中的卡片轻微放大，给出「已抓起」的视觉反馈。
                  proxyDecorator: (child, index, animation) =>
                      ScaleTransition(
                        scale: Tween<double>(
                          begin: 1,
                          end: 1.03,
                        ).animate(animation),
                        child: child,
                      ),
                  children: [
                    for (final (i, source) in sources.indexed)
                      // 长按 500ms 左右才进入拖动，不与点按/开关冲突。
                      ReorderableDelayedDragStartListener(
                        key: ValueKey('reorder-${source.id}'),
                        index: i,
                        child: _sourceCard(source),
                      ),
                  ],
                )
              : Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: _sourceGroupsOf(sources),
                ),
      ],
    );
  }

  /// 分区内拖动落盘：把区内新序按「全局序中该区 id 占位替换」合并回
  /// 全局手动序——其他分区的 id 位置不动，跨区相对顺序保持不变。
  void _reorderSection(
    List<SourceSite> sources,
    int oldIndex,
    int newIndex,
  ) {
    final sectionIds = [for (final site in sources) site.id];
    if (oldIndex < 0 ||
        oldIndex >= sectionIds.length ||
        newIndex < 0 ||
        newIndex >= sectionIds.length) {
      return;
    }
    final moved = sectionIds.removeAt(oldIndex);
    sectionIds.insert(newIndex, moved);
    // 基准序：已有手动序沿用；首次拖动以 values（定义序）为基准。
    final base = widget.store.sourceOrder.isEmpty
        ? [for (final site in SourceSite.values) site.id]
        : widget.store.sourceOrder.toList();
    final sectionSet = sectionIds.toSet();
    final merged = <String>[];
    var cursor = 0;
    for (final id in base) {
      if (sectionSet.contains(id)) {
        // 该区占位：按区内新序逐个填回。
        if (cursor < sectionIds.length) merged.add(sectionIds[cursor]);
        cursor++;
      } else {
        merged.add(id);
      }
    }
    // 区内 id 在基准序中缺失时（新装模块还没进手动序），追加到末尾。
    for (var i = cursor; i < sectionIds.length; i++) {
      merged.add(sectionIds[i]);
    }
    widget.store.setSourceOrder(merged);
  }

  Widget _categoryHeader(
    String title,
    int count,
    Widget icon,
    String subtitle, {
    required bool expanded,
  }) => Padding(
    padding: const EdgeInsets.only(top: 4, bottom: 12),
    child: Row(
      children: [
        icon,
        const SizedBox(width: 8),
        Text(title, style: Theme.of(context).textTheme.titleMedium),
        const SizedBox(width: 8),
        Text('$count 个'),
        const SizedBox(width: 8),
        Expanded(
          child: Text(
            subtitle,
            style: Theme.of(context).textTheme.bodySmall,
            overflow: TextOverflow.ellipsis,
          ),
        ),
        const SizedBox(width: 8),
        expanded ? AppIcon(AppIcons.expandLess) : AppIcon(AppIcons.expandMore),
      ],
    ),
  );

  List<Widget> _sourceGroupsOf(List<SourceSite> sources) {
    // 黄果系各入口（AI/旧版等）与其它类一致：groupId 已按源拆分，
    // 全部平铺成独立卡片，仅靠黄果类区头归拢。
    return [
      for (final group in SourceGroup.fromSources(sources))
        for (final source in group.sources) _sourceCard(source),
    ];
  }

  Widget _sourceCard(SourceSite source) {
    final status = _statuses[source.id];
    final pending = _pending.contains(source.id);
    final busy = pending || status?.running == true;
    final seconds = status?.retrySeconds ?? 0;
    final enabled =
        !busy && seconds == 0 && widget.repository.supportsSourceManagement;
    final error = _errors[source.id] ?? status?.error ?? '';
    final health = status?.health;
    final healthExpanded = _expandedHealth.contains(source.id);
    final colors = Theme.of(context).colorScheme;
    final switchedOn = widget.store.sourceEnabled(source.id);
    final admin = widget.store.profile.admin;
    final header = Row(
      children: [
        AppIcon(AppIcons.dns),
        const SizedBox(width: 12),
        Expanded(
          child: Text(
            source.name,
            style: Theme.of(context).textTheme.titleLarge,
          ),
        ),
        if (switchedOn) ...[
          // 失联角标：连续多次目录失败被惰性降权的站源，提示但不隐藏。
          if (status?.stale == true)
            Padding(
              padding: const EdgeInsets.only(right: 8),
              child: Text(
                '失联',
                style: TextStyle(color: colors.error),
              ),
            ),
          Text('${status?.count ?? 0} 部'),
        ],
        // 自定义站源专属：改分类 + 删除入口（设备级配置，管理员即可）。
        // 改分类是自动识别（名称/字段归一）兜底不了时的手动纠正口。
        if (admin && source.id.startsWith('custom-')) ...[
          IconButton(
            key: ValueKey('recategorize-${source.id}'),
            tooltip: '修改分类',
            onPressed: () => _changeCustomCategory(source),
            icon: AppIcon(AppIcons.edit),
          ),
          IconButton(
            key: ValueKey('delete-${source.id}'),
            tooltip: '删除自定义站源',
            onPressed: () => _removeCustom(source),
            icon: AppIcon(AppIcons.delete),
          ),
        ],
        const SizedBox(width: 8),
        Switch(
          key: ValueKey('switch-${source.id}'),
          value: switchedOn,
          onChanged: admin ? (value) => _toggle(source, value) : null,
        ),
      ],
    );
    if (!switchedOn) {
      final closedError = _errors[source.id] ?? '';
      return Card(
        key: ValueKey('source-${source.id}'),
        margin: const EdgeInsets.only(bottom: 16),
        elevation: 0,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: BorderSide(color: colors.outlineVariant.withValues(alpha: 0.5)),
        ),
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              header,
              const SizedBox(height: 8),
              Text(
                source.loginRequired
                    ? '站点已要求登录才能播放（App 内无法使用），默认关闭；站点恢复匿名可播后可再开启'
                    : admin
                    ? '已关闭，开启后在首页、搜索和记录中显示'
                    : '已关闭，仅管理员可以开启',
              ),
              if (closedError.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(top: 8),
                  child: Text(
                    closedError,
                    style: TextStyle(color: colors.error),
                  ),
                ),
            ],
          ),
        ),
      );
    }
    return Card(
      key: ValueKey('source-${source.id}'),
      margin: const EdgeInsets.only(bottom: 16),
      elevation: 0,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(16),
        side: BorderSide(color: colors.outlineVariant.withValues(alpha: 0.5)),
      ),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            header,
            const SizedBox(height: 8),
            Text('最近更新：${sourceTimestamp(status?.updatedAt)}'),
            if (source.loginRequired)
              Padding(
                padding: const EdgeInsets.only(top: 4),
                child: Text(
                  '站点要求登录后才能播放：目录可浏览，播放会失败',
                  style: TextStyle(color: colors.error),
                ),
              ),
            if (status != null && status.count > 0)
              Text(
                '已加载至第 ${status.page} 页${status.hasMore ? ' · 可继续加载' : ' · 当前分页已加载完'}',
              ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 10,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                FilledButton.icon(
                  key: ValueKey('update-${source.id}'),
                  onPressed: enabled ? () => _run(source, 'update') : null,
                  icon: AppIcon(AppIcons.sync),
                  label: const Text('更新'),
                ),
                OutlinedButton.icon(
                  key: ValueKey('check-${source.id}'),
                  onPressed: enabled ? () => _run(source, 'check') : null,
                  icon: AppIcon(AppIcons.networkCheck),
                  label: const Text('检测连接与播放'),
                ),
                if (status?.running == true)
                  TextButton(
                    onPressed: pending ? null : () => _run(source, 'cancel'),
                    child: const Text('停止'),
                  ),
                PopupMenuButton<String>(
                  tooltip: '${source.name}更多操作',
                  enabled: enabled,
                  onSelected: (operation) => _run(source, operation),
                  itemBuilder: (_) => [
                    PopupMenuItem(
                      value: 'more',
                      enabled: status?.hasMore ?? true,
                      child: const Text('继续加载一页'),
                    ),
                    const PopupMenuItem(value: 'metadata', child: Text('补齐资料')),
                    if (source.id == 'huangdou')
                      PopupMenuItem(
                        value: 'vipMetadata',
                        enabled: (status?.unknownVip ?? 0) > 0,
                        child: Text('补齐 VIP 资料（${status?.unknownVip ?? 0} 部）'),
                      ),
                    const PopupMenuItem(
                      value: 'checkCatalog',
                      child: Text('仅检测目录'),
                    ),
                    // 清空模块共享缓存（登录会话等）：排查会话类故障用。
                    // 黄果旧版清空后下次使用会重新注册设备，可能触发限频。
                    const PopupMenuItem(
                      value: 'clearCache',
                      child: Text('清空站源缓存'),
                    ),
                  ],
                ),
              ],
            ),
            if (busy) ...[
              const SizedBox(height: 12),
              LinearProgressIndicator(
                value: status != null && status.total > 0
                    ? (status.completed / status.total).clamp(0, 1)
                    : null,
              ),
              const SizedBox(height: 8),
              Text(
                '${status?.stage ?? '准备中'}${(status?.total ?? 0) > 0 ? ' · ${status!.completed}/${status.total}' : ''}',
              ),
            ] else if (status != null && status.stage.isNotEmpty) ...[
              const SizedBox(height: 12),
              Text(
                '${status.stage}${status.added > 0 ? ' · 新增 ${status.added} 部' : ''}',
              ),
            ],
            if (seconds > 0)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Text(
                  '请在 $seconds 秒后重试',
                  style: TextStyle(color: colors.error),
                ),
              ),
            if (error.isNotEmpty)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: SelectableText(
                  error,
                  style: TextStyle(color: colors.error),
                ),
              ),
            if (status != null && status.storageError.isNotEmpty)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      status.storageError,
                      style: TextStyle(color: colors.error),
                    ),
                    TextButton.icon(
                      key: ValueKey('save-${source.id}'),
                      onPressed:
                          !busy && widget.repository.supportsSourceManagement
                          ? () => _run(source, 'retrySave')
                          : null,
                      icon: AppIcon(AppIcons.save),
                      label: const Text('重试保存'),
                    ),
                  ],
                ),
              ),
            if (health != null) ...[
              const Divider(height: 28),
              Row(
                children: [
                  Expanded(
                    child: Semantics(
                      expanded: healthExpanded,
                      child: Tooltip(
                        message: healthExpanded ? '收起检测详情' : '展开检测详情',
                        child: TextButton(
                          key: ValueKey('health-toggle-${source.id}'),
                          onPressed: () => setState(() {
                            if (healthExpanded) {
                              _expandedHealth.remove(source.id);
                            } else {
                              _expandedHealth.add(source.id);
                            }
                          }),
                          style: TextButton.styleFrom(
                            foregroundColor: colors.onSurface,
                            padding: const EdgeInsets.symmetric(
                              horizontal: 4,
                              vertical: 8,
                            ),
                          ),
                          child: Row(
                            children: [
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    Text(health.label),
                                    Text(
                                      sourceTimestamp(health.checkedAt),
                                      style: Theme.of(
                                        context,
                                      ).textTheme.bodySmall,
                                    ),
                                  ],
                                ),
                              ),
                              const SizedBox(width: 8),
                              healthExpanded
                                  ? AppIcon(AppIcons.expandLess)
                                  : AppIcon(AppIcons.expandMore),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: '复制诊断信息',
                    onPressed: () => _copy(source, status!),
                    icon: AppIcon(AppIcons.copy),
                  ),
                ],
              ),
              if (healthExpanded) ...[
                if (health.sample.isNotEmpty) Text('检测剧集：${health.sample}'),
                for (final step in health.steps)
                  Padding(
                    padding: const EdgeInsets.only(top: 10),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        step.state == 'ok'
                            ? AppIcon(
                                AppIcons.checkCircle,
                                size: 20,
                                color: colors.primary,
                              )
                            : AppIcon(
                                AppIcons.error,
                                size: 20,
                                color: colors.error,
                              ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text('${step.name}：${step.message}'),
                              if (step.host.isNotEmpty || step.httpStatus > 0)
                                Text(
                                  '${step.host}${step.httpStatus > 0 ? ' · HTTP ${step.httpStatus}' : ''} · ${step.elapsedMs} ms',
                                  style: Theme.of(context).textTheme.bodySmall,
                                ),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
              ],
            ] else ...[
              const SizedBox(height: 12),
              const Text('尚未检测连接'),
            ],
          ],
        ),
      ),
    );
  }
}

class SourceDiagnosticsButton extends StatelessWidget {
  const SourceDiagnosticsButton({
    super.key,
    required this.repository,
    required this.store,
    required this.drama,
  });
  final AppRepository repository;
  final LocalStore store;
  final Drama drama;

  @override
  Widget build(BuildContext context) => TextButton.icon(
    onPressed: () => Navigator.push<void>(
      context,
      MaterialPageRoute(
        builder: (_) => SourcesScreen(
          repository: repository,
          store: store,
          // 播放失败后的「站源诊断」要看的是站点卡片与检测按钮；SourcesScreen
          // 默认 builtin 只管直播/TVBox、不列站源，漏传 mode 会点开空白页。
          mode: SourcesScreenMode.all,
          initialSource: drama.source,
          drama: drama,
        ),
      ),
    ),
    icon: AppIcon(AppIcons.networkCheck),
    label: const Text('站源诊断'),
  );
}
