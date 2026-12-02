import 'package:duanju_app/playback_preferences.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('解码方式包含直通档且标签正确', () {
    expect(playbackDecodeModes, contains(playbackDecodeDirect));
    expect(playbackDecodeLabel(playbackDecodeDirect), '硬解 · 直通');
  });

  test('直通档在 Android 走 mediacodec 原生解码 + 零拷贝直出', () {
    expect(playbackDecodeHwdec(playbackDecodeDirect, android: true),
        'mediacodec');
    expect(playbackDecodeVo(playbackDecodeDirect, android: true),
        'mediacodec_embed');
  });

  test('直通档在非 Android 平台回落兼容档、无直出输出', () {
    expect(playbackDecodeHwdec(playbackDecodeDirect, android: false),
        'auto-safe');
    expect(playbackDecodeVo(playbackDecodeDirect, android: false), isNull);
  });

  test('其余档位映射不受直通档影响', () {
    expect(playbackDecodeHwdec(playbackDecodeAuto, android: true), isNull);
    expect(playbackDecodeHwdec(playbackDecodeHardware, android: true),
        'auto-safe');
    expect(playbackDecodeHwdec(playbackDecodeSoftware, android: true), 'no');
    expect(playbackDecodeVo(playbackDecodeAuto, android: true), isNull);
    expect(playbackDecodeVo(playbackDecodeHardware, android: true), isNull);
  });

  test('直通档偏好可序列化往返', () {
    final preferences = PlaybackPreferences(decode: playbackDecodeDirect);
    final restored = PlaybackPreferences.fromJson(preferences.toJson());
    expect(restored.decode, playbackDecodeDirect);
  });
}
