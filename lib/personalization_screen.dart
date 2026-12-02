/// 个性化设置页：看剧习惯 / 播放器 / 分源定制 / 外观 四组。
///
/// 原「设置」页的外观与播放显示项合并至此（用户 2026-12-01 拍板）；
/// 设置页保留账号、备份、下载、网络、站源模块等功能配置类条目。
library;

import 'dart:async';

import 'package:flutter/material.dart';

import 'app_icons.dart';
import 'app_layout.dart';
import 'app_theme.dart';
import 'floating_card.dart';
import 'glass.dart';
import 'glass_preferences.dart';
import 'local_store.dart';
import 'models.dart';
import 'motion_performance.dart';
import 'personalization_preferences.dart';
import 'playback_preferences.dart' show playbackSpeeds;
import 'pure_black_preferences.dart';
import 'remote_widgets.dart';
import 'ui_scale.dart';
import 'widgets.dart';

/// 分源定制提供的覆盖分类（用户 2026-12-02 拍板只分四类）：
/// 标签复用 [SourceSite.classLabel]，与首页站源菜单口径一致。
const _personalizationClassKeys = <String>[
  'shortDrama',
  'video',
  'huangguo',
  'adult',
];

class PersonalizationScreen extends StatefulWidget {
  const PersonalizationScreen({super.key, required this.store});
  final LocalStore store;
  @override
  State<PersonalizationScreen> createState() => _PersonalizationScreenState();
}

class _PersonalizationScreenState extends State<PersonalizationScreen> {
  @override
  void initState() {
    super.initState();
    // 电视端进入时把焦点交给列表第一项，遥控可直接上下浏览。
    ensureTelevisionFocus(context);
  }

  PersonalizationPreferences get _prefs => widget.store.personalization;

  Future<void> _save(PersonalizationPreferences prefs) async {
    await saveUserChange(context, () => widget.store.setPersonalization(prefs));
    if (mounted) setState(() {});
  }

  /// 单选对话框：触屏走玻璃浮层，电视端走焦点对话框（带当前对勾）。
  Future<String?> _choose(
    String title,
    List<({String value, String label, String? subtitle})> options,
    String current,
  ) async {
    if (AppLayout.isTelevision(context)) {
      return showDialog<String>(
        context: context,
        builder: (_) => TelevisionActionDialog(
          title: title,
          options: [
            for (final option in options)
              TelevisionAction(
                value: option.value,
                label: option.label,
                description: option.subtitle,
                icon: const AppIcon(AppIcons.tune),
                checked: option.value == current,
              ),
          ],
        ),
      );
    }
    return showFloatingDialog<String>(
      context: context,
      barrierLabel: title,
      title: Text(title),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final option in options)
            FloatingOptionRow(
              label: option.label,
              subtitle: option.subtitle,
              selected: option.value == current,
              onTap: () => Navigator.pop(context, option.value),
            ),
        ],
      ),
    );
  }

  Widget _sectionHeader(String title) => Padding(
    padding: const EdgeInsets.fromLTRB(16, 24, 16, 4),
    child: Text(
      title,
      style: Theme.of(context).textTheme.titleSmall?.copyWith(
        color: Theme.of(context).colorScheme.primary,
      ),
    ),
  );

  String get _posterTapLabel => _prefs.posterTap == posterTapPlay
      ? '直接播放 · 自动接续上次集数'
      : '进详情页';

  String _playModeLabel(String mode) => switch (mode) {
    playModeClassic => '竖屏剧保持内嵌经典播放页',
    playModeFeed => '竖屏剧固定进竖屏全屏信息流',
    _ => '竖屏剧自动进竖屏全屏信息流（现状）',
  };

  String get _backBehaviorLabel => _prefs.backBehavior == backBehaviorExit
      ? '直接回首页'
      : '回详情页';

  /// 外观主题：与原设置页同一套选项（light/dark/system）。
  Future<void> _chooseTheme() async {
    final picked = await _choose(
      '外观主题',
      [
        (value: 'light', label: AppTheme.label('light'), subtitle: null),
        (value: 'dark', label: AppTheme.label('dark'), subtitle: null),
        (
          value: 'system',
          label: AppTheme.label('system'),
          subtitle: '随设备的深色模式自动切换',
        ),
      ],
      widget.store.themeMode,
    );
    if (picked != null && picked != widget.store.themeMode && mounted) {
      await saveUserChange(context, () => widget.store.setThemeMode(picked));
      if (mounted) setState(() {});
    }
  }

  /// 界面缩放：拖动滑块即时预览（内存态），松手才落盘。
  Widget _buildUiScale() => ValueListenableBuilder<double>(
    valueListenable: UiScale.current,
    builder: (context, scale, _) => Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ListTile(
          key: const ValueKey('ui-scale-setting'),
          leading: const AppIcon(AppIcons.tune),
          title: const Text('界面缩放'),
          subtitle: Text(
            '${UiScale.label(scale)} · 文字与随文字变化的控件按比例缩放',
          ),
          trailing: (scale - 1).abs() < 0.001
              ? null
              : TextButton(
                  key: const ValueKey('ui-scale-reset'),
                  onPressed: () {
                    UiScale.preview(1);
                    unawaited(
                      saveUserChange(
                        context,
                        () => widget.store.setUiScale(1),
                      ),
                    );
                  },
                  child: const Text('重置'),
                ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 4),
          child: Row(
            children: [
              Text('小', style: Theme.of(context).textTheme.bodySmall),
              Expanded(
                child: Slider(
                  key: const ValueKey('ui-scale-slider'),
                  value: scale,
                  min: UiScale.min,
                  max: UiScale.max,
                  divisions:
                      ((UiScale.max - UiScale.min) / UiScale.step).round(),
                  label: UiScale.label(scale),
                  onChanged: UiScale.preview,
                  onChangeEnd: (value) => unawaited(
                    saveUserChange(
                      context,
                      () => widget.store.setUiScale(value),
                    ),
                  ),
                ),
              ),
              Text('大', style: Theme.of(context).textTheme.bodySmall),
            ],
          ),
        ),
      ],
    ),
  );

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: widget.store,
    builder: (context, _) => Scaffold(
      appBar: AppBar(title: const Text('个性化'), flexibleSpace: const TopFog()),
      body: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 720),
          child: ListView(
            padding: const EdgeInsets.all(16),
            children: [
              _sectionHeader('看剧习惯'),
              ListTile(
                key: const ValueKey('poster-tap-setting'),
                leading: const AppIcon(AppIcons.playCircle),
                title: const Text('点海报行为'),
                subtitle: Text(_posterTapLabel),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _choose(
                    '点海报行为',
                    [
                      (
                        value: posterTapDetail,
                        label: '进详情页',
                        subtitle: '先看简介和选集，再点播放',
                      ),
                      (
                        value: posterTapPlay,
                        label: '直接播放',
                        subtitle: '跳过详情页，自动接续上次看到的一集',
                      ),
                    ],
                    _prefs.posterTap,
                  );
                  if (picked != null && picked != _prefs.posterTap) {
                    await _save(_prefs.copyWith(posterTap: picked));
                  }
                },
              ),
              ListTile(
                key: const ValueKey('play-mode-setting'),
                leading: const AppIcon(AppIcons.smartDisplay),
                title: const Text('播放方式'),
                subtitle: Text(_playModeLabel(_prefs.playMode)),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _choose(
                    '播放方式',
                    [
                      (
                        value: playModeAuto,
                        label: '自动（推荐）',
                        subtitle: '竖屏剧进竖屏全屏信息流，横版剧走经典播放页',
                      ),
                      (
                        value: playModeFeed,
                        label: '竖屏全屏信息流',
                        subtitle: '竖屏剧固定上下滑切集的沉浸形态',
                      ),
                      (
                        value: playModeClassic,
                        label: '内嵌经典播放页',
                        subtitle: '竖屏剧也保持内嵌形态，手动点全屏才进信息流',
                      ),
                    ],
                    _prefs.playMode,
                  );
                  if (picked != null && picked != _prefs.playMode) {
                    await _save(_prefs.copyWith(playMode: picked));
                  }
                },
              ),
              SwitchListTile(
                key: const ValueKey('launch-resume-setting'),
                value: _prefs.launchResume,
                title: const Text('启动直达继续观看'),
                subtitle: const Text('打开 App 直接进最近看的那部剧'),
                onChanged: (value) =>
                    _save(_prefs.copyWith(launchResume: value)),
              ),
              SwitchListTile(
                key: const ValueKey('detail-auto-play-setting'),
                value: _prefs.detailAutoPlay,
                title: const Text('详情页自动起播'),
                subtitle: const Text('进详情页后自动播放续看的那一集'),
                onChanged: (value) =>
                    _save(_prefs.copyWith(detailAutoPlay: value)),
              ),
              ListTile(
                key: const ValueKey('back-behavior-setting'),
                leading: const AppIcon(AppIcons.arrowBack),
                title: const Text('播放页返回'),
                subtitle: Text(_backBehaviorLabel),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _choose(
                    '播放页返回',
                    [
                      (
                        value: backBehaviorDetail,
                        label: '回详情页',
                        subtitle: '返回后停留在该剧的详情页（现状）',
                      ),
                      (
                        value: backBehaviorExit,
                        label: '直接回首页',
                        subtitle: '跳过详情页，一步回到首页',
                      ),
                    ],
                    _prefs.backBehavior,
                  );
                  if (picked != null && picked != _prefs.backBehavior) {
                    await _save(_prefs.copyWith(backBehavior: picked));
                  }
                },
              ),
              SwitchListTile(
                key: const ValueKey('auto-skip-setting'),
                value: _prefs.autoSkip,
                title: const Text('自动跳片头片尾'),
                subtitle: const Text('站源提供跳过标记时自动跳过（手动标记同样生效）'),
                onChanged: (value) => _save(_prefs.copyWith(autoSkip: value)),
              ),
              SwitchListTile(
                key: const ValueKey('data-saver-setting'),
                value: _prefs.dataSaver,
                title: const Text('省流模式'),
                subtitle: const Text('清晰度请求高于 720p 时一律按 720p 下发'),
                onChanged: (value) => _save(_prefs.copyWith(dataSaver: value)),
              ),
              _sectionHeader('播放器'),
              SwitchListTile(
                key: const ValueKey('double-tap-seek-setting'),
                value: _prefs.doubleTapSeek,
                title: const Text('双击快进快退'),
                subtitle: const Text('关闭后双击只切换播放/暂停'),
                onChanged: (value) =>
                    _save(_prefs.copyWith(doubleTapSeek: value)),
              ),
              SwitchListTile(
                key: const ValueKey('long-press-speed-setting'),
                value: _prefs.longPressSpeed,
                title: const Text('长按倍速'),
                subtitle: const Text('长按画面临时加速，松开恢复原速'),
                onChanged: (value) =>
                    _save(_prefs.copyWith(longPressSpeed: value)),
              ),
              SwitchListTile(
                key: const ValueKey('swipe-lock-setting'),
                value: _prefs.swipeLock,
                title: const Text('长按上滑锁定倍速'),
                subtitle: const Text('长按倍速时上滑到顶部区域锁定当前倍速'),
                onChanged: (value) => _save(_prefs.copyWith(swipeLock: value)),
              ),
              SwitchListTile(
                key: const ValueKey('show-network-speed-setting'),
                value: widget.store.showNetworkSpeed,
                title: const Text('播放页显示网速'),
                subtitle: const Text('播放页右上角显示实时网速'),
                onChanged: (value) => saveUserChange(
                  context,
                  () => widget.store.setShowNetworkSpeed(value),
                ),
              ),
              SwitchListTile(
                key: const ValueKey('show-clock-setting'),
                value: widget.store.showClock,
                title: const Text('播放页显示时间'),
                subtitle: const Text('播放页右上角显示当前时间'),
                onChanged: (value) => saveUserChange(
                  context,
                  () => widget.store.setShowClock(value),
                ),
              ),
              _sectionHeader('分源定制'),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 4),
                child: Text(
                  '按站源分类（短剧类 / 视频类 / 黄果类 / 成人类）覆盖点海报、'
                  '播放方式、清晰度、预载、弹幕与倍速；未设置的项跟随全局默认。',
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(
                    color: Theme.of(context).colorScheme.onSurfaceVariant,
                  ),
                ),
              ),
              // 只分四类（用户 2026-12-02 拍板）：本地类不提供覆盖入口，
              // 自然跟随全局；分类口径与首页站源菜单、站源管理页一致。
              for (final classKey in _personalizationClassKeys)
                ListTile(
                  key: ValueKey('per-source-$classKey'),
                  leading: const AppIcon(AppIcons.hub),
                  title: Text(SourceSite.classLabel(classKey)),
                  subtitle: Text(_classSummary(classKey)),
                  trailing: const AppIcon(AppIcons.chevronRight),
                  onTap: () => Navigator.push(
                    context,
                    MaterialPageRoute<void>(
                      builder: (_) => SourcePersonalizationPage(
                        store: widget.store,
                        classKey: classKey,
                      ),
                    ),
                  ),
                ),
              _sectionHeader('外观'),
              ListTile(
                key: const ValueKey('theme-setting'),
                leading: const AppIcon(AppIcons.palette),
                title: const Text('外观主题'),
                subtitle: Text(AppTheme.label(widget.store.themeMode)),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: _chooseTheme,
              ),
              _buildUiScale(),
              ValueListenableBuilder<bool>(
                valueListenable: GlassPreferences.enabled,
                builder: (context, glass, _) => SwitchListTile(
                  key: const ValueKey('glass-setting'),
                  value: glass,
                  title: const Text('玻璃效果'),
                  subtitle: Text(
                    glass
                        ? '已开启：瓷面浮层质感（顶栏渐变不受此开关影响）'
                        : '已关闭：不透明浮层（低端设备更流畅，顶栏渐变仍保留）',
                  ),
                  onChanged: (value) => saveUserChange(
                    context,
                    () => GlassPreferences.setEnabled(value),
                  ),
                ),
              ),
              ValueListenableBuilder<bool>(
                valueListenable: PureBlackPreferences.enabled,
                builder: (context, pureBlack, _) => SwitchListTile(
                  key: const ValueKey('pure-black-setting'),
                  value: pureBlack,
                  title: const Text('纯黑深色模式'),
                  subtitle: Text(
                    pureBlack
                        ? '已开启：深色界面底色为纯黑（适合 OLED 屏幕）'
                        : '已关闭：深色界面为深空灰',
                  ),
                  onChanged: (value) => saveUserChange(
                    context,
                    () => PureBlackPreferences.setEnabled(value),
                  ),
                ),
              ),
              ValueListenableBuilder<bool>(
                valueListenable: MotionPerformance.lowPower,
                builder: (context, lowPower, _) => SwitchListTile(
                  key: const ValueKey('motion-low-power-setting'),
                  value: lowPower,
                  title: const Text('轻量玻璃'),
                  subtitle: Text(
                    lowPower
                        ? '已开启：磨砂减半、去掉内阴影（模糊保留）'
                        : '已关闭：满档磨砂 + 柔光内阴影',
                  ),
                  onChanged: (value) => saveUserChange(
                    context,
                    () => MotionPerformance.setLowPower(value),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    ),
  );

  /// 分类条目摘要：列出该分类已覆盖的项，未覆盖显示「跟随全局」。
  String _classSummary(String classKey) {
    final override = _prefs.perClass[classKey];
    if (override == null || override.isEmpty) return '跟随全局默认';
    final parts = <String>[
      if (override.posterTap != null) '点海报',
      if (override.playMode != null) '播放方式',
      if (override.quality != null) '清晰度',
      if (override.preload != null) '预载',
      if (override.danmaku != null) '弹幕',
      if (override.speed != null) '倍速',
    ];
    return '已覆盖：${parts.join(' · ')}';
  }
}

/// 单个站源分类的覆盖编辑页：所有项都提供「跟随全局」档，清掉即回落。
class SourcePersonalizationPage extends StatefulWidget {
  const SourcePersonalizationPage({
    super.key,
    required this.store,
    required this.classKey,
  });
  final LocalStore store;

  /// 站源分类（SourceSite.classKey）：覆盖对该分类下所有站源生效。
  final String classKey;
  @override
  State<SourcePersonalizationPage> createState() =>
      _SourcePersonalizationPageState();
}

class _SourcePersonalizationPageState extends State<SourcePersonalizationPage> {
  @override
  void initState() {
    super.initState();
    ensureTelevisionFocus(context);
  }

  PersonalizationPreferences get _prefs => widget.store.personalization;
  SourcePersonalization get _override =>
      _prefs.perClass[widget.classKey] ?? const SourcePersonalization();

  Future<void> _save(SourcePersonalization override) async {
    final perClass = Map.of(_prefs.perClass);
    // 全部项都清空时把该分类从覆盖表里摘掉，别留空壳记录。
    if (override.isEmpty) {
      perClass.remove(widget.classKey);
    } else {
      perClass[widget.classKey] = override;
    }
    await saveUserChange(
      context,
      () => widget.store.setPersonalization(
        _prefs.copyWith(perClass: perClass),
      ),
    );
    if (mounted) setState(() {});
  }

  /// 单选对话框：触屏走玻璃浮层，电视端走焦点对话框（带当前对勾）。
  /// value 为空串表示「跟随全局」（清掉对应覆盖项）。
  Future<String?> _chooseDialog(
    String title,
    List<({String value, String label, String? subtitle})> options,
    String current,
  ) async {
    if (AppLayout.isTelevision(context)) {
      return showDialog<String>(
        context: context,
        builder: (_) => TelevisionActionDialog(
          title: title,
          options: [
            for (final option in options)
              TelevisionAction(
                value: option.value,
                label: option.label,
                description: option.subtitle,
                icon: const AppIcon(AppIcons.tune),
                checked: option.value == current,
              ),
          ],
        ),
      );
    }
    return showFloatingDialog<String>(
      context: context,
      barrierLabel: title,
      title: Text(title),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final option in options)
            FloatingOptionRow(
              label: option.label,
              subtitle: option.subtitle,
              selected: option.value == current,
              onTap: () => Navigator.pop(context, option.value),
            ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: widget.store,
    builder: (context, _) => Scaffold(
      appBar: AppBar(
        title: Text('个性化 · ${SourceSite.classLabel(widget.classKey)}'),
        flexibleSpace: const TopFog(),
      ),
      body: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 720),
          child: ListView(
            padding: const EdgeInsets.all(16),
            children: [
              ListTile(
                title: const Text('点海报行为'),
                subtitle: Text(
                  _override.posterTap == null
                      ? '跟随全局（${_prefs.posterTap == posterTapPlay ? '直接播放' : '进详情页'}）'
                      : (_override.posterTap == posterTapPlay ? '直接播放' : '进详情页'),
                ),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _chooseDialog(
                    '点海报行为',
                    [
                      (value: '', label: '跟随全局', subtitle: null),
                      (value: posterTapDetail, label: '进详情页', subtitle: null),
                      (value: posterTapPlay, label: '直接播放', subtitle: null),
                    ],
                    _override.posterTap ?? '',
                  );
                  if (picked == null || !mounted) return;
                  await _save(
                    picked == ''
                        ? _override.clear(posterTap: true)
                        : _override.copyWith(posterTap: picked),
                  );
                },
              ),
              ListTile(
                title: const Text('播放方式'),
                subtitle: Text(
                  _override.playMode == null
                      ? '跟随全局'
                      : switch (_override.playMode) {
                          playModeClassic => '内嵌经典播放页',
                          playModeFeed => '竖屏全屏信息流',
                          _ => '自动',
                        },
                ),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _chooseDialog(
                    '播放方式',
                    [
                      (value: '', label: '跟随全局', subtitle: null),
                      (value: playModeAuto, label: '自动', subtitle: null),
                      (
                        value: playModeFeed,
                        label: '竖屏全屏信息流',
                        subtitle: null,
                      ),
                      (
                        value: playModeClassic,
                        label: '内嵌经典播放页',
                        subtitle: null,
                      ),
                    ],
                    _override.playMode ?? '',
                  );
                  if (picked == null || !mounted) return;
                  await _save(
                    picked == ''
                        ? _override.clear(playMode: true)
                        : _override.copyWith(playMode: picked),
                  );
                },
              ),
              ListTile(
                title: const Text('默认清晰度'),
                subtitle: Text(
                  _override.quality == null
                      ? '跟随全局'
                      : (_override.quality == 0 ? '自动' : '${_override.quality}P'),
                ),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _chooseDialog(
                    '默认清晰度',
                    [
                      (value: '', label: '跟随全局', subtitle: null),
                      (value: '0', label: '自动 · 优先高清', subtitle: null),
                      (value: '720', label: '720P', subtitle: null),
                      (value: '1080', label: '1080P', subtitle: null),
                      (value: '2160', label: '4K', subtitle: null),
                      (value: '4320', label: '8K', subtitle: null),
                    ],
                    _override.quality?.toString() ?? '',
                  );
                  if (picked == null || !mounted) return;
                  await _save(
                    picked == ''
                        ? _override.clear(quality: true)
                        : _override.copyWith(quality: int.parse(picked)),
                  );
                },
              ),
              ListTile(
                title: const Text('预载下一集'),
                subtitle: Text(
                  _override.preload == null
                      ? '跟随全局'
                      : (_override.preload! ? '已开启（本分类覆盖）' : '已关闭（本分类覆盖）'),
                ),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _chooseDialog(
                    '预载下一集',
                    [
                      (value: '', label: '跟随全局', subtitle: null),
                      (value: 'on', label: '开启', subtitle: null),
                      (value: 'off', label: '关闭', subtitle: null),
                    ],
                    _override.preload == null
                        ? ''
                        : (_override.preload! ? 'on' : 'off'),
                  );
                  if (picked == null || !mounted) return;
                  await _save(
                    picked == ''
                        ? _override.clear(preload: true)
                        : _override.copyWith(preload: picked == 'on'),
                  );
                },
              ),
              ListTile(
                title: const Text('弹幕'),
                subtitle: Text(
                  _override.danmaku == null
                      ? '跟随全局'
                      : (_override.danmaku! ? '已开启（本分类覆盖）' : '已关闭（本分类覆盖）'),
                ),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _chooseDialog(
                    '弹幕',
                    [
                      (value: '', label: '跟随全局', subtitle: null),
                      (value: 'on', label: '开启', subtitle: null),
                      (value: 'off', label: '关闭', subtitle: null),
                    ],
                    _override.danmaku == null
                        ? ''
                        : (_override.danmaku! ? 'on' : 'off'),
                  );
                  if (picked == null || !mounted) return;
                  await _save(
                    picked == ''
                        ? _override.clear(danmaku: true)
                        : _override.copyWith(danmaku: picked == 'on'),
                  );
                },
              ),
              ListTile(
                title: const Text('默认倍速'),
                subtitle: Text(
                  _override.speed == null
                      ? '跟随全局'
                      : '${_override.speed}x',
                ),
                trailing: const AppIcon(AppIcons.chevronRight),
                onTap: () async {
                  final picked = await _chooseDialog(
                    '默认倍速',
                    [
                      (value: '', label: '跟随全局', subtitle: null),
                      for (final speed in playbackSpeeds)
                        (value: '$speed', label: '${speed}x', subtitle: null),
                    ],
                    _override.speed?.toString() ?? '',
                  );
                  if (picked == null || !mounted) return;
                  await _save(
                    picked == ''
                        ? _override.clear(speed: true)
                        : _override.copyWith(speed: double.parse(picked)),
                  );
                },
              ),
              const Padding(
                padding: EdgeInsets.all(16),
                child: Text('覆盖只影响该分类下的站源；清掉某项或全部清空后回落到全局默认。'),
              ),
            ],
          ),
        ),
      ),
    ),
  );
}
