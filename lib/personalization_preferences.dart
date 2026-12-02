/// 个性化偏好：看剧习惯的全局默认 + 按站源分类覆盖。
///
/// 设计口径：全局设默认，四个站源分类（短剧类/视频类/黄果类/成人类）
/// 可按类覆盖；覆盖字段为 null 时跟随全局。所有取值宽容回退（未知枚举
/// 落回默认），坏字段不判废整份偏好——与 PlaybackPreferences 同一套约定。
library;

import 'playback_preferences.dart' show playbackSpeeds;

/// 宽容布尔解析：非 bool 一律视为未设置，别让坏类型废掉整份偏好。
bool? _tolerantBool(Object? value) => value is bool ? value : null;

/// 点海报行为：进详情页 / 直接播放。
const posterTapDetail = 'detail';
const posterTapPlay = 'play';

/// 播放方式：auto=竖屏剧自动进竖屏全屏信息流（现状）；
/// classic=竖屏剧保持内嵌播放页，手动点全屏才进信息流。
const playModeAuto = 'auto';
const playModeFeed = 'feed';
const playModeClassic = 'classic';

/// 播放页返回行为：detail=回详情页（现状）；exit=直接回首页。
const backBehaviorDetail = 'detail';
const backBehaviorExit = 'exit';

/// 省流模式封顶清晰度：流量网络下高于 720p 的请求按 720p 下发。
const dataSaverMaxQuality = 720;

/// 单个站源分类的覆盖项：null = 跟随全局默认。
class SourcePersonalization {
  const SourcePersonalization({
    this.posterTap,
    this.playMode,
    this.quality,
    this.preload,
    this.danmaku,
    this.speed,
  });

  /// 点海报行为覆盖（posterTapDetail / posterTapPlay）。
  final String? posterTap;

  /// 播放方式覆盖（playModeAuto / playModeFeed / playModeClassic）。
  final String? playMode;

  /// 默认清晰度覆盖：0=自动，其余为高度（720/1080/4320）。
  final int? quality;

  /// 预载下一集覆盖。
  final bool? preload;

  /// 弹幕覆盖。
  final bool? danmaku;

  /// 默认倍速覆盖（playbackSpeeds 中的值）。
  final double? speed;

  bool get isEmpty =>
      posterTap == null &&
      playMode == null &&
      quality == null &&
      preload == null &&
      danmaku == null &&
      speed == null;

  SourcePersonalization copyWith({
    String? posterTap,
    String? playMode,
    int? quality,
    bool? preload,
    bool? danmaku,
    double? speed,
  }) => SourcePersonalization(
    posterTap: posterTap ?? this.posterTap,
    playMode: playMode ?? this.playMode,
    quality: quality ?? this.quality,
    preload: preload ?? this.preload,
    danmaku: danmaku ?? this.danmaku,
    speed: speed ?? this.speed,
  );

  /// 清除某一项（传 null 语义）：用于「跟随全局」选项。
  SourcePersonalization clear({
    bool posterTap = false,
    bool playMode = false,
    bool quality = false,
    bool preload = false,
    bool danmaku = false,
    bool speed = false,
  }) => SourcePersonalization(
    posterTap: this.posterTap == null || posterTap ? null : this.posterTap,
    playMode: this.playMode == null || playMode ? null : this.playMode,
    quality: this.quality == null || quality ? null : this.quality,
    preload: this.preload == null || preload ? null : this.preload,
    danmaku: this.danmaku == null || danmaku ? null : this.danmaku,
    speed: this.speed == null || speed ? null : this.speed,
  );

  Map<String, dynamic> toJson() => {
    if (posterTap != null) 'posterTap': posterTap,
    if (playMode != null) 'playMode': playMode,
    if (quality != null) 'quality': quality,
    if (preload != null) 'preload': preload,
    if (danmaku != null) 'danmaku': danmaku,
    if (speed != null) 'speed': speed,
  };

  factory SourcePersonalization.fromJson(Map<String, dynamic> value) {
    // 枚举字段宽容解析：类型不对视为未设置，走各自的回退逻辑。
    var posterTap = value['posterTap'] is String
        ? value['posterTap'] as String
        : null;
    if (posterTap != null && posterTap != posterTapPlay) {
      posterTap = posterTap == posterTapDetail ? posterTap : null;
      if (posterTap != posterTapDetail) posterTap = null;
    }
    var playMode = value['playMode'] is String
        ? value['playMode'] as String
        : null;
    if (playMode != null &&
        playMode != playModeFeed &&
        playMode != playModeClassic) {
      playMode = null;
    }
    // 清晰度/倍速同样宽容：类型不对视为未设置，不抛类型异常。
    final quality = value['quality'] is int ? value['quality'] as int : null;
    final preload = _tolerantBool(value['preload']);
    final danmaku = _tolerantBool(value['danmaku']);
    final speed = value['speed'] is num
        ? (value['speed'] as num).toDouble()
        : null;
    return SourcePersonalization(
      posterTap: posterTap,
      playMode: playMode,
      // 清晰度宽容回退：越界值视为未设置，别让一个坏数字废掉整份覆盖。
      quality: quality != null && quality >= 0 && quality <= 4320
          ? quality
          : null,
      preload: preload,
      danmaku: danmaku,
      speed: speed != null && playbackSpeeds.contains(speed) ? speed : null,
    );
  }
}

class PersonalizationPreferences {
  const PersonalizationPreferences({
    this.posterTap = posterTapDetail,
    this.playMode = playModeAuto,
    this.launchResume = false,
    this.detailAutoPlay = false,
    this.backBehavior = backBehaviorDetail,
    this.autoSkip = true,
    this.dataSaver = false,
    this.doubleTapSeek = true,
    this.longPressSpeed = true,
    this.swipeLock = true,
    this.perClass = const {},
  });

  /// 点海报行为（全局默认）。
  final String posterTap;

  /// 播放方式（全局默认）。
  final String playMode;

  /// 启动直达：打开 App 直接进「继续观看」那部剧的详情页。
  final bool launchResume;

  /// 详情页自动起播：进详情自动播「继续观看」集。
  final bool detailAutoPlay;

  /// 播放页返回行为。
  final String backBehavior;

  /// 自动跳片头片尾（站源有标记时）。
  final bool autoSkip;

  /// 省流模式：清晰度请求高于 720p 时按 720p 下发。
  final bool dataSaver;

  /// 手势单独开关：双击快进/快退、长按倍速、上滑锁定。
  final bool doubleTapSeek;
  final bool longPressSpeed;
  final bool swipeLock;

  /// 按分类覆盖：站源分类（SourceSite.classKey）-> 覆盖项。
  final Map<String, SourcePersonalization> perClass;

  /// 生效值解析：分类覆盖优先，缺省跟随全局。
  String posterTapFor(String classKey) =>
      perClass[classKey]?.posterTap ?? posterTap;
  String playModeFor(String classKey) =>
      perClass[classKey]?.playMode ?? playMode;

  /// 分类覆盖项（可空）：null = 跟随播放偏好里的全局值。
  /// 全局值存在 PlaybackPreferences（弹幕/预载/倍速/清晰度），
  /// 这里不硬编码默认，由调用方组合。
  bool? preloadOverrideFor(String classKey) => perClass[classKey]?.preload;
  bool? danmakuOverrideFor(String classKey) => perClass[classKey]?.danmaku;
  double? speedOverrideFor(String classKey) => perClass[classKey]?.speed;
  int? qualityOverrideFor(String classKey) => perClass[classKey]?.quality;

  /// 省流封顶后的清晰度：分类覆盖优先，dataSaver 开启时高于 720p 的
  /// 请求压到 720p；0（自动）与更低值不动。
  int effectiveQuality(String classKey, int globalQuality) {
    var quality = qualityOverrideFor(classKey) ?? globalQuality;
    if (dataSaver && quality > dataSaverMaxQuality) {
      quality = dataSaverMaxQuality;
    }
    return quality;
  }

  PersonalizationPreferences copyWith({
    String? posterTap,
    String? playMode,
    bool? launchResume,
    bool? detailAutoPlay,
    String? backBehavior,
    bool? autoSkip,
    bool? dataSaver,
    bool? doubleTapSeek,
    bool? longPressSpeed,
    bool? swipeLock,
    Map<String, SourcePersonalization>? perClass,
  }) => PersonalizationPreferences(
    posterTap: posterTap ?? this.posterTap,
    playMode: playMode ?? this.playMode,
    launchResume: launchResume ?? this.launchResume,
    detailAutoPlay: detailAutoPlay ?? this.detailAutoPlay,
    backBehavior: backBehavior ?? this.backBehavior,
    autoSkip: autoSkip ?? this.autoSkip,
    dataSaver: dataSaver ?? this.dataSaver,
    doubleTapSeek: doubleTapSeek ?? this.doubleTapSeek,
    longPressSpeed: longPressSpeed ?? this.longPressSpeed,
    swipeLock: swipeLock ?? this.swipeLock,
    perClass: perClass ?? this.perClass,
  );

  Map<String, dynamic> toJson() => {
    'posterTap': posterTap,
    'playMode': playMode,
    'launchResume': launchResume,
    'detailAutoPlay': detailAutoPlay,
    'backBehavior': backBehavior,
    'autoSkip': autoSkip,
    'dataSaver': dataSaver,
    'doubleTapSeek': doubleTapSeek,
    'longPressSpeed': longPressSpeed,
    'swipeLock': swipeLock,
    'perClass': {
      for (final entry in perClass.entries)
        entry.key: entry.value.toJson(),
    },
  };

  factory PersonalizationPreferences.fromJson(Map<String, dynamic> value) {
    final posterTap = value['posterTap'] is String
        ? value['posterTap'] as String
        : null;
    final playMode = value['playMode'] is String
        ? value['playMode'] as String
        : null;
    final backBehavior = value['backBehavior'] is String
        ? value['backBehavior'] as String
        : null;
    final perClassRaw = value['perClass'];
    return PersonalizationPreferences(
      posterTap: posterTap == posterTapPlay ? posterTapPlay : posterTapDetail,
      playMode:
          playMode == playModeFeed || playMode == playModeClassic
          ? playMode! // 命中合法枚举时必然非空，收窄后返回
          : playModeAuto,
      launchResume: _tolerantBool(value['launchResume']) ?? false,
      detailAutoPlay: _tolerantBool(value['detailAutoPlay']) ?? false,
      backBehavior: backBehavior == backBehaviorExit
          ? backBehaviorExit
          : backBehaviorDetail,
      autoSkip: _tolerantBool(value['autoSkip']) ?? true,
      dataSaver: _tolerantBool(value['dataSaver']) ?? false,
      doubleTapSeek: _tolerantBool(value['doubleTapSeek']) ?? true,
      longPressSpeed: _tolerantBool(value['longPressSpeed']) ?? true,
      swipeLock: _tolerantBool(value['swipeLock']) ?? true,
      perClass: perClassRaw is Map
          ? perClassRaw.map(
              (key, item) => MapEntry(
                key.toString(),
                SourcePersonalization.fromJson(
                  item is Map ? Map<String, dynamic>.from(item) : const {},
                ),
              ),
            )
          : const {},
    );
  }
}
