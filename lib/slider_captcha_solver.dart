// 滑块验证码自动求解器（移植自上游 slider_captcha_solver.dart）。
//
// 纯算法能力，当前仓库暂无调用方：等站源账号体系接入后，登录/游客注册
// 直接用它自动过滑块。算法与上游逐行对齐，便于日后对照升级。
//
// 原理：从拼图块的透明像素提取形状 → 3x3 腐蚀取边缘环 → 背景灰度 + 梯度
// （水平/垂直差分绝对值之和）→ 按环像素平均梯度得分滑窗找最佳偏移 →
// 按显示宽度缩放 → 生成拟人轨迹（先快后慢、纵向抖动、时间戳抖动）。
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

/// 滑块验证码数据（对齐上游 SourceAccount 体系里的 SliderCaptcha 契约）。
class SliderCaptcha {
  const SliderCaptcha({
    required this.id,
    required this.background,
    required this.template,
    required this.backgroundWidth,
    required this.backgroundHeight,
    required this.templateWidth,
    required this.templateHeight,
  });

  /// 模块返回的验证码载荷：图片是 data URI（base64 内联），尺寸是原图像素。
  factory SliderCaptcha.fromJson(Map<String, dynamic> json) => SliderCaptcha(
    id: json['id'] as String,
    background: UriData.parse(json['backgroundImage'] as String).contentAsBytes(),
    template: UriData.parse(json['templateImage'] as String).contentAsBytes(),
    backgroundWidth: json['backgroundWidth'] as int,
    backgroundHeight: json['backgroundHeight'] as int,
    templateWidth: json['templateWidth'] as int,
    templateHeight: json['templateHeight'] as int,
  );

  final String id;
  final Uint8List background;
  final Uint8List template;
  final int backgroundWidth;
  final int backgroundHeight;
  final int templateWidth;
  final int templateHeight;
}

/// 轨迹点：type 为 down/move/up，t 为相对 startTime 的毫秒数。
class SliderCaptchaPoint {
  const SliderCaptchaPoint(this.x, this.y, this.type, this.t);
  final int x;
  final int y;
  final String type;
  final int t;
}

/// 完整滑动轨迹，toJson 键名对齐上游滑块服务端协议。
class SliderCaptchaTrack {
  const SliderCaptchaTrack({
    required this.backgroundWidth,
    required this.backgroundHeight,
    required this.templateWidth,
    required this.templateHeight,
    required this.startTime,
    required this.stopTime,
    required this.points,
  });
  final int backgroundWidth;
  final int backgroundHeight;
  final int templateWidth;
  final int templateHeight;
  final int startTime;
  final int stopTime;
  final List<SliderCaptchaPoint> points;

  Map<String, Object?> toJson() => {
        'bgImageWidth': backgroundWidth,
        'bgImageHeight': backgroundHeight,
        'templateImageWidth': templateWidth,
        'templateImageHeight': templateHeight,
        'startTime': startTime,
        'stopTime': stopTime,
        'trackList': [
          for (final point in points)
            {'x': point.x, 'y': point.y, 'type': point.type, 't': point.t},
        ],
      };
}

typedef SliderCaptchaSolverInput = (
  Uint8List background,
  int backgroundWidth,
  int backgroundHeight,
  Uint8List template,
  int templateWidth,
  int templateHeight,
);

/// 把解码图坐标下的偏移换算到验证码显示宽度坐标系。
int scaleSliderOffset(
  int offset, {
  required int decodedWidth,
  required int targetWidth,
}) {
  if (decodedWidth <= 0 || targetWidth <= 0 || decodedWidth == targetWidth) {
    return offset;
  }
  return (offset * targetWidth / decodedWidth).round();
}

/// 解码验证码图片、求缺口偏移并生成拟人轨迹。
Future<SliderCaptchaTrack> solveSliderCaptcha(SliderCaptcha captcha) async {
  final background = await _decode(captcha.background);
  final template = await _decode(captcha.template);
  final offset = await compute<SliderCaptchaSolverInput, int>(findSliderOffset, (
    background.pixels,
    background.width,
    background.height,
    template.pixels,
    template.width,
    template.height,
  ));
  final scaledOffset = scaleSliderOffset(
    offset,
    decodedWidth: background.width,
    targetWidth: captcha.backgroundWidth,
  );
  return sliderCaptchaTrack(
    captcha,
    scaledOffset,
    decodedBackgroundWidth: background.width,
    decodedBackgroundHeight: background.height,
    decodedTemplateWidth: template.width,
    decodedTemplateHeight: template.height,
  );
}

/// 从背景图中找出拼图缺口的横向偏移；输入非法时返回 0。
int findSliderOffset(SliderCaptchaSolverInput input) {
  final background = input.$1;
  final backgroundWidth = input.$2;
  final backgroundHeight = input.$3;
  final template = input.$4;
  final templateWidth = input.$5;
  final templateHeight = input.$6;
  if (backgroundWidth <= 0 ||
      backgroundHeight <= 0 ||
      templateWidth <= 0 ||
      templateHeight <= 0 ||
      templateHeight > backgroundHeight ||
      background.length < backgroundWidth * backgroundHeight * 4 ||
      template.length < templateWidth * templateHeight * 4) {
    return 0;
  }
  // 1) 从 alpha 通道提取拼图形状。
  final shape = Uint8List(templateWidth * templateHeight);
  var maxX = 0;
  for (var y = 0; y < templateHeight; y++) {
    for (var x = 0; x < templateWidth; x++) {
      if (template[(y * templateWidth + x) * 4 + 3] > 128) {
        shape[y * templateWidth + x] = 1;
        if (x > maxX) maxX = x;
      }
    }
  }
  // 2) 3x3 腐蚀：内部实心区被剥掉，剩下的就是边缘环。
  final eroded = Uint8List(templateWidth * templateHeight);
  for (var y = 1; y < templateHeight - 1; y++) {
    for (var x = 1; x < templateWidth - 1; x++) {
      final index = y * templateWidth + x;
      if (shape[index] == 0) {
        continue;
      }
      var solid = true;
      for (var dy = -1; dy <= 1 && solid; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
          if (shape[(y + dy) * templateWidth + (x + dx)] == 0) {
            solid = false;
            break;
          }
        }
      }
      if (solid) {
        eroded[index] = 1;
      }
    }
  }
  final ringX = <int>[];
  final ringY = <int>[];
  for (var y = 0; y < templateHeight; y++) {
    for (var x = 0; x < templateWidth; x++) {
      final index = y * templateWidth + x;
      if (shape[index] != 0 && eroded[index] == 0) {
        ringX.add(x);
        ringY.add(y);
      }
    }
  }
  if (ringX.isEmpty || backgroundWidth <= maxX) {
    return 0;
  }
  // 3) 背景灰度与梯度（边缘缺口处梯度最大）。
  final gray = Float32List(backgroundWidth * backgroundHeight);
  for (var i = 0; i < gray.length; i++) {
    final offset = i * 4;
    gray[i] = background[offset] * 0.299 +
        background[offset + 1] * 0.587 +
        background[offset + 2] * 0.114;
  }
  final gradient = Float32List(backgroundWidth * backgroundHeight);
  for (var y = 0; y < backgroundHeight; y++) {
    final above = y > 0 ? y - 1 : 0;
    final below = y < backgroundHeight - 1 ? y + 1 : backgroundHeight - 1;
    for (var x = 0; x < backgroundWidth; x++) {
      final left = x > 0 ? x - 1 : 0;
      final right = x < backgroundWidth - 1 ? x + 1 : backgroundWidth - 1;
      gradient[y * backgroundWidth + x] =
          (gray[y * backgroundWidth + right] - gray[y * backgroundWidth + left])
                  .abs() /
              2 +
          (gray[below * backgroundWidth + x] -
                      gray[above * backgroundWidth + x])
                  .abs() /
              2;
    }
  }
  // 4) 滑窗打分：环像素在候选偏移处的平均梯度最高者即缺口位置。
  var bestScore = -1.0;
  var bestX = 0;
  final limit = backgroundWidth - 1 - maxX;
  for (var candidate = 0; candidate <= limit; candidate++) {
    var sum = 0.0;
    for (var i = 0; i < ringX.length; i++) {
      sum += gradient[ringY[i] * backgroundWidth + ringX[i] + candidate];
    }
    final score = sum / ringX.length;
    if (score > bestScore) {
      bestScore = score;
      bestX = candidate;
    }
  }
  return bestX;
}

/// 按拟人节奏生成滑动轨迹：18~28 步、先快后慢（2.2 次幂缓动）、
/// 总时长 480~1160ms 随距离伸缩、纵向 ±3px、时间戳 ±7ms 抖动。
SliderCaptchaTrack sliderCaptchaTrack(
  SliderCaptcha captcha,
  int offset, {
  int? decodedBackgroundWidth,
  int? decodedBackgroundHeight,
  int? decodedTemplateWidth,
  int? decodedTemplateHeight,
  math.Random? random,
  DateTime? now,
}) {
  final rng = random ?? math.Random();
  final backgroundWidth = captcha.backgroundWidth > 0
      ? captcha.backgroundWidth
      : decodedBackgroundWidth ?? 0;
  final backgroundHeight = captcha.backgroundHeight > 0
      ? captcha.backgroundHeight
      : decodedBackgroundHeight ?? 0;
  final templateWidth = captcha.templateWidth > 0
      ? captcha.templateWidth
      : decodedTemplateWidth ?? 0;
  final templateHeight = captcha.templateHeight > 0
      ? captcha.templateHeight
      : decodedTemplateHeight ?? 0;
  final steps = 18 + rng.nextInt(11);
  final ratio = backgroundWidth > 0
      ? (offset.abs() / backgroundWidth).clamp(0.0, 1.0)
      : 0.5;
  final durationMs = (480 + ratio * 420 + rng.nextInt(260)).round();
  final stop = (now ?? DateTime.now()).millisecondsSinceEpoch;
  final start = stop - durationMs;
  final points = <SliderCaptchaPoint>[];
  var y = 0;
  var movedY = false;
  var previousT = 0;
  for (var i = 0; i <= steps; i++) {
    final progress = i / steps;
    final int x;
    final int t;
    if (i == 0) {
      x = 0;
      t = 0;
    } else if (i == steps) {
      x = offset;
      t = durationMs;
    } else {
      final eased = 1 - math.pow(1 - progress, 2.2);
      x = (offset * eased).round();
      final ideal = (durationMs * progress * (0.85 + 0.3 * progress)).round();
      final jitter = rng.nextInt(15) - 7;
      final minT = previousT + 1;
      final maxT = durationMs - (steps - i);
      t = (ideal + jitter).clamp(minT, math.max(minT, maxT));
      if (i % 2 == 1) {
        final delta = rng.nextInt(3) - 1;
        y = (y + delta).clamp(-3, 3);
        if (y != 0) movedY = true;
      }
      if (!movedY && i == steps ~/ 2) {
        y = rng.nextBool() ? 1 : -1;
        movedY = true;
      }
    }
    previousT = t;
    points.add(
      SliderCaptchaPoint(
        x,
        y,
        i == 0
            ? 'down'
            : i == steps
                ? 'up'
                : 'move',
        t,
      ),
    );
  }
  return SliderCaptchaTrack(
    backgroundWidth: backgroundWidth,
    backgroundHeight: backgroundHeight,
    templateWidth: templateWidth,
    templateHeight: templateHeight,
    startTime: start,
    stopTime: stop,
    points: points,
  );
}

Future<({int width, int height, Uint8List pixels})> _decode(
  Uint8List bytes,
) async {
  final codec = await ui.instantiateImageCodec(bytes);
  final frame = await codec.getNextFrame();
  codec.dispose();
  final image = frame.image;
  try {
    final data = await image.toByteData(
      format: ui.ImageByteFormat.rawStraightRgba,
    );
    if (data == null) {
      throw const FormatException('无法读取验证码图片');
    }
    return (
      width: image.width,
      height: image.height,
      pixels: Uint8List.view(
        data.buffer,
        data.offsetInBytes,
        data.lengthInBytes,
      ),
    );
  } finally {
    image.dispose();
  }
}
