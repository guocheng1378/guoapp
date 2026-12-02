import 'package:flutter/material.dart';
import 'package:media_kit/media_kit.dart';

import 'app_icons.dart';

/// 片头/片尾标记（单位：秒，**按整部剧保存**，同剧所有集共享）。
///
/// 一部剧的片头通常每集都一样，所以只需要用户在某一集上标定一次：
/// 之后每一集都会在同样的时间点自动跳过片头、到达片尾时自动接下一集。
/// 0 表示该段未设置。
class EpisodeSkipMarks {
  const EpisodeSkipMarks({this.introEnd = 0, this.outroStart = 0});

  /// 片头结束位置：这个点之后才是正片。从更早的位置进入时直接跳到这里。
  final double introEnd;

  /// 片尾开始位置：走到这里就当作这一集播完了（有下一集时自动接上）。
  final double outroStart;

  bool get hasIntro => introEnd > 0;
  bool get hasOutro => outroStart > 0;
  bool get isEmpty => !hasIntro && !hasOutro;

  EpisodeSkipMarks copyWith({double? introEnd, double? outroStart}) =>
      EpisodeSkipMarks(
        introEnd: introEnd == null
            ? this.introEnd
            : introEnd.clamp(0, double.infinity).toDouble(),
        outroStart: outroStart == null
            ? this.outroStart
            : outroStart.clamp(0, double.infinity).toDouble(),
      );

  factory EpisodeSkipMarks.fromJson(Map<String, dynamic> json) {
    double read(String key) {
      final value = json[key];
      if (value is num) return value.toDouble();
      if (value is String) return double.tryParse(value) ?? 0;
      return 0;
    }

    return EpisodeSkipMarks(
      introEnd: read('introEnd'),
      outroStart: read('outroStart'),
    );
  }

  Map<String, dynamic> toJson() => {
        'introEnd': introEnd,
        'outroStart': outroStart,
      };

  @override
  bool operator ==(Object other) =>
      other is EpisodeSkipMarks &&
      other.introEnd == introEnd &&
      other.outroStart == outroStart;

  @override
  int get hashCode => Object.hash(introEnd, outroStart);

  @override
  String toString() =>
      'EpisodeSkipMarks(introEnd: $introEnd, outroStart: $outroStart)';
}

/// 播到某个位置时应该对这一集做什么。
enum SkipMarkAction {
  /// 什么都不做。
  none,

  /// 跳到片头结束位置。
  skipIntro,

  /// 走到片尾了，接下一集。
  skipOutro,
}

/// 自动跳过前的可取消倒计时窗口（秒）：进片区先给 3 秒反悔时间，
/// 100ms 一 tick，期间可立即跳过或取消（取消后本段本次播放不再触发）。
const double kSkipCountdownSeconds = 3.0;

/// 片长保护：跳过区间之外还得留有 30 秒以上正片才允许自动跳——
/// 几十秒的短视频被标记/预设盖满时，一跳就没了，宁可不跳。
const double kSkipMinContentSeconds = 30.0;

/// 判定当前位置该触发哪个跳过动作（纯函数，便于单测覆盖边界）。
///
/// - [duration] 未知（还没拿到片长）时一律不跳，避免 seek 到不合理的点。
/// - [introApplied]/[outroApplied] 是「这一集已经跳过」的自家标记，用来保证
///   一次播放里每段只生效一次：用户手动拖回片头/片尾重看时不会被再次拽走。
/// - 片长保护：片头要求片长 > 片头区间 + 30s（正片剩不足 30 秒不跳），
///   片尾要求标记点晚于 30s（片尾区间盖满大半集时不跳）。
SkipMarkAction resolveSkipAction({
  required double position,
  required double duration,
  required EpisodeSkipMarks marks,
  required bool introApplied,
  required bool outroApplied,
  required bool hasNextEpisode,
}) {
  if (duration <= 0 || position < 0 || marks.isEmpty) {
    return SkipMarkAction.none;
  }
  // 换源/换线路导致片长变短，标记点落在片长之外就作废这一段：
  // 宁可不跳，也不能把用户带到莫名其妙的位置。
  final introValid = marks.introEnd > 0 && marks.introEnd < duration - 1;
  final outroValid = marks.outroStart > 0 && marks.outroStart < duration - 1;
  // 片长保护：跳过区间之外还剩不足 30 秒正片时整段作废（防短视频误触发）。
  final introGuarded =
      introValid && duration > marks.introEnd + kSkipMinContentSeconds;
  final outroGuarded =
      outroValid && marks.outroStart > kSkipMinContentSeconds;
  // 两个标记打架（片尾起点不晚于片头终点）时只保留片头。
  final conflicting =
      introGuarded && outroGuarded && marks.outroStart <= marks.introEnd + 1;

  if (!introApplied && introGuarded && position < marks.introEnd - 1) {
    return SkipMarkAction.skipIntro;
  }
  if (!outroApplied &&
      outroGuarded &&
      !conflicting &&
      position >= marks.outroStart) {
    return hasNextEpisode ? SkipMarkAction.skipOutro : SkipMarkAction.none;
  }
  return SkipMarkAction.none;
}

/// 合并「用户手动标定」与「站源社区预设」，并给预设片尾加安全下界。
///
/// 预设的片尾是「距结尾 N 秒」。短剧片长只有几十秒、或 mpv 起播时
/// duration 只报到已缓冲长度、或 HLS 广告分片被剔除后片长变短时，
/// `duration - N` 会落在片头附近：开播十几秒就被判成片尾，接着自动
/// 切下一集且下一集从 0 起播——真机观感就是「去广告有时重新播放、
/// 一直过不去」。因此只有阈值晚于「片长一半」且晚于「片头结束 + 5 秒」
/// 时才启用片尾跳过，越界整段作废（宁可不跳，不能把用户带走）。
EpisodeSkipMarks effectiveSkipMarks({
  required EpisodeSkipMarks manual,
  required double introPreset,
  required double outroFromEnd,
  required double duration,
}) {
  // 手动标定的片头终点也要按片长钳制：在较短的一集上标过之后，换源/片长
  // 变短会让它落到片长之外，进而让 introValid 失效——表现是「跳过一次后
  // 整部剧都不跳」。越界就回退到预设。
  final manualIntro =
      manual.hasIntro &&
      manual.introEnd > 0 &&
      (duration <= 0 || manual.introEnd < duration - 1);
  final introEnd = manualIntro ? manual.introEnd : introPreset;
  var outroStart = manual.outroStart;
  if (!manual.hasOutro && duration > 0 && outroFromEnd > 0) {
    final floor =
        duration * 0.5 > introEnd + 5 ? duration * 0.5 : introEnd + 5;
    final threshold = duration - outroFromEnd;
    if (threshold > floor && threshold < duration - 1) {
      outroStart = threshold;
    }
  }
  return EpisodeSkipMarks(introEnd: introEnd, outroStart: outroStart);
}

/// 秒 -> mm:ss（超过一小时走 h:mm:ss，长视频也够用）。
String skipMarkClock(double seconds) {
  final total = seconds <= 0 ? 0 : seconds.round();
  final hours = total ~/ 3600;
  final minutes = (total % 3600) ~/ 60;
  final secondsPart = total % 60;
  final mm = hours > 0 ? minutes.toString().padLeft(2, '0') : '$minutes';
  final body = '$mm:${secondsPart.toString().padLeft(2, '0')}';
  return hours > 0 ? '$hours:$body' : body;
}

/// 片头/片尾标定面板：放在播放页右侧滑出面板里用。
///
/// 边播边标定是最省事的方式——播放到片头结束那一刻点「设为片头结束」，
/// 面板里的标记立刻生效（落盘由外层处理）。
class SkipMarksPanel extends StatefulWidget {
  const SkipMarksPanel({
    super.key,
    required this.player,
    required this.marks,
    required this.onSaved,
    this.scrollable = true,
    this.padding = const EdgeInsets.fromLTRB(18, 16, 18, 20),
  });

  final Player player;
  final EpisodeSkipMarks marks;

  /// 变更回调（清除时传出空的 [EpisodeSkipMarks]）。
  final ValueChanged<EpisodeSkipMarks> onSaved;

  /// 自己滚动（独占一个面板）还是长成一段静态内容（嵌进别的滚动列表里）。
  final bool scrollable;
  final EdgeInsets padding;

  @override
  State<SkipMarksPanel> createState() => _SkipMarksPanelState();
}

class _SkipMarksPanelState extends State<SkipMarksPanel> {
  late EpisodeSkipMarks _marks = widget.marks;

  @override
  void didUpdateWidget(covariant SkipMarksPanel oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.marks != widget.marks) _marks = widget.marks;
  }

  void _save(EpisodeSkipMarks next) {
    setState(() => _marks = next);
    widget.onSaved(next);
  }

  @override
  Widget build(BuildContext context) {
    final primary = Theme.of(context).colorScheme.primary;
    return StreamBuilder<Duration>(
      stream: widget.player.stream.position,
      initialData: widget.player.state.position,
      builder: (context, snapshot) {
        final position = snapshot.data ?? Duration.zero;
        final seconds = position.inMilliseconds / 1000;
        final duration = widget.player.state.duration;
        // 面板底色跟随主题 surface（浅色主题为白），说明文字写死白色系会
        // 白底白字隐形，统一改走 onSurface 系。
        final colors = Theme.of(context).colorScheme;
        final children = <Widget>[
            Text(
              '对一部剧标定一次，之后每集自动跳过。'
              '边播边设最准：播到片头刚结束的位置点右侧按钮即可。',
              style: TextStyle(
                fontSize: 12,
                height: 1.6,
                color: colors.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 16),
            Row(
              children: [
                AppIcon(
                  AppIcons.fastForward,
                  size: 18,
                  color: colors.onSurfaceVariant,
                ),
                const SizedBox(width: 8),
                Text(
                  '当前位置',
                  style: TextStyle(fontSize: 13, color: colors.onSurface),
                ),
                const SizedBox(width: 8),
                Text(
                  skipMarkClock(seconds),
                  key: const ValueKey('skip-marks-position'),
                  style: TextStyle(
                    fontSize: 15,
                    fontWeight: FontWeight.w600,
                    color: primary,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
                const SizedBox(width: 6),
                Text(
                  '/ ${skipMarkClock(duration.inMilliseconds / 1000)}',
                  style: TextStyle(
                    fontSize: 12,
                    color: colors.onSurfaceVariant,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            _markTile(
              keyPrefix: 'intro',
              title: '片头结束',
              value: _marks.introEnd,
              onSet: duration <= Duration.zero
                  ? null
                  : () => _save(_marks.copyWith(introEnd: seconds)),
              onClear: _marks.hasIntro
                  ? () => _save(_marks.copyWith(introEnd: 0))
                  : null,
            ),
            const SizedBox(height: 10),
            _markTile(
              keyPrefix: 'outro',
              title: '片尾开始',
              value: _marks.outroStart,
              onSet: duration <= Duration.zero
                  ? null
                  : () => _save(_marks.copyWith(outroStart: seconds)),
              onClear: _marks.hasOutro
                  ? () => _save(_marks.copyWith(outroStart: 0))
                  : null,
            ),
            const SizedBox(height: 18),
            Text(
              '片头：起播或从更早位置进入时直接跳到标记点。\n'
              '片尾：走到标记点自动播下一集（最后一集不生效）。\n'
              '每段一次播放只生效一次，手动拖回不会被拽走。',
              style: TextStyle(
                fontSize: 12,
                height: 1.6,
                color: colors.onSurfaceVariant,
              ),
            ),
        ];
        if (!widget.scrollable) {
          return Padding(
            padding: widget.padding,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: children,
            ),
          );
        }
        return ListView(padding: widget.padding, children: children);
      },
    );
  }

  Widget _markTile({
    required String keyPrefix,
    required String title,
    required double value,
    required VoidCallback? onSet,
    required VoidCallback? onClear,
  }) {
    final set = value > 0;
    // 底色用 onSurface 低透明度：深色主题下仍是微亮块，浅色主题白面板上
    // 变成浅灰块，标题与数值都清晰可见（写死白色系会白底白字隐形）。
    final colors = Theme.of(context).colorScheme;
    final primary = colors.primary;
    return Container(
      padding: const EdgeInsets.fromLTRB(14, 12, 12, 12),
      decoration: BoxDecoration(
        color: colors.onSurface.withValues(alpha: .06),
        borderRadius: BorderRadius.circular(10),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  title,
                  style: TextStyle(fontSize: 14, color: colors.onSurface),
                ),
              ),
              Text(
                set ? skipMarkClock(value) : '未设置',
                key: ValueKey('skip-$keyPrefix-value'),
                style: TextStyle(
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                  color: set ? primary : colors.onSurfaceVariant,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: [
              TextButton(
                key: ValueKey('skip-$keyPrefix-set'),
                onPressed: onSet,
                child: Text(set ? '设为当前位置' : '标定'),
              ),
              const SizedBox(width: 4),
              TextButton(
                key: ValueKey('skip-$keyPrefix-clear'),
                onPressed: onClear,
                child: const Text('清除'),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// 跳过倒计时胶囊：进片头/片尾区间后先给 3 秒反悔窗口——
/// 点主胶囊立即跳过，点右侧 ✕ 取消（本段本次播放不再自动触发），
/// 倒计时走完由外层自动执行。剩余秒数由外层 100ms 一 tick 推进来，
/// 本组件只负责渲染与点击。
class SkipCountdownChip extends StatelessWidget {
  const SkipCountdownChip({
    super.key,
    required this.action,
    required this.remaining,
    required this.onSkip,
    required this.onCancel,
  });

  /// 待执行的跳过动作（决定文案）。
  final SkipMarkAction action;

  /// 剩余秒数（含一位小数，外层 100ms 一 tick）。
  final double remaining;

  /// 立即跳过。
  final VoidCallback onSkip;

  /// 取消本次自动跳过。
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final label = switch (action) {
      SkipMarkAction.skipIntro => '跳过片头',
      _ => '跳过片尾',
    };
    return Align(
      alignment: Alignment.bottomRight,
      child: SafeArea(
        bottom: false,
        child: Padding(
          // 右下角悬浮，避开进度条与控制栏热区。
          padding: const EdgeInsets.only(right: 16, bottom: 64),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              // 主胶囊：点击立即跳过。
              Material(
                color: Colors.black.withValues(alpha: .55),
                borderRadius: BorderRadius.circular(20),
                child: InkWell(
                  key: ValueKey('skip-countdown-skip-${action.name}'),
                  borderRadius: BorderRadius.circular(20),
                  onTap: onSkip,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 8,
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        AppIcon(
                          AppIcons.fastForward,
                          size: 16,
                          color: Colors.white,
                        ),
                        const SizedBox(width: 6),
                        Text(
                          '$label ${remaining.toStringAsFixed(1)}s',
                          key: const ValueKey('skip-countdown-label'),
                          style: const TextStyle(
                            color: Colors.white,
                            fontSize: 13,
                            fontWeight: FontWeight.w600,
                            fontFeatures: [FontFeature.tabularFigures()],
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              // 取消钮：本段本次播放不再自动触发。
              Material(
                color: Colors.black.withValues(alpha: .38),
                borderRadius: BorderRadius.circular(20),
                child: InkWell(
                  key: const ValueKey('skip-countdown-cancel'),
                  borderRadius: BorderRadius.circular(20),
                  onTap: onCancel,
                  child: Padding(
                    padding: const EdgeInsets.all(8),
                    child: AppIcon(
                      AppIcons.close,
                      size: 16,
                      color: Colors.white.withValues(alpha: .85),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
