import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'license_codec.dart';

/// 设备标识：Android 取 ANDROID_ID（同签名重装不变），Windows 取 MachineGuid。
/// 无平台标识时降级为本地随机码（首次生成后固定）。
class DeviceIdentity {
  const DeviceIdentity._(this._rawIdProvider);

  static const DeviceIdentity instance = DeviceIdentity._(null);

  factory DeviceIdentity({Future<String?> Function()? rawIdProvider}) =>
      DeviceIdentity._(rawIdProvider);

  static const _channel = MethodChannel('duanju/device');
  static const _fallbackKey = 'activation.device.fallback.v1';

  final Future<String?> Function()? _rawIdProvider;

  /// 平台原始设备标识；不可得返回 null。
  Future<String?> rawId() async {
    if (_rawIdProvider != null) {
      try {
        return await _rawIdProvider();
      } on Object {
        return null;
      }
    }
    try {
      if (Platform.isAndroid) {
        return await _channel.invokeMethod<String>('androidId');
      }
      if (Platform.isWindows) {
        final result = await Process.run('reg', [
          'query',
          r'HKLM\SOFTWARE\Microsoft\Cryptography',
          '/v',
          'MachineGuid',
        ]);
        if (result.exitCode == 0) {
          final match = RegExp(
            r'REG_SZ\s+(\S+)',
          ).firstMatch(result.stdout.toString());
          if (match != null) return match.group(1);
        }
      }
    } on Object {
      // 平台能力缺失时走随机兜底
    }
    return null;
  }

  /// 旧设备码算法（2026-11-24 之前签发的卡使用）：仅 ANDROID_ID/MachineGuid。
  /// 保留用于兼容老卡——老卡 payload.device 是旧码，必须仍可比对通过。
  Future<String> legacyDeviceCode() async {
    var raw = await rawId();
    if (raw == null || raw.isEmpty) raw = await _fallbackId();
    final digest = sha256.convert(utf8.encode('ZGJ-DEVICE-v1|$raw'));
    final encoded = LicenseCodec.base32Encode(digest.bytes.sublist(0, 6));
    return encoded.substring(0, LicenseCodec.deviceCodeLength);
  }

  /// 设备码（当前算法）：sha256('ZGJ-DEVICE-v2|' + 强化指纹) 前 6 字节 → base32 10 位。
  ///
  /// v2 指纹 = ANDROID_ID + SERIAL + MODEL + BRAND（原生层拼接），
  /// 解决 v1 仅用 ANDROID_ID 导致的模拟器/克隆机/固定 ID 撞码问题。
  /// 取不到强化指纹时降级回 v1（保证 Windows/测试环境行为不变）。
  Future<String> deviceCode() async {
    var fingerprint = await _deviceFingerprint();
    if (fingerprint != null && fingerprint.isNotEmpty) {
      final digest = sha256.convert(utf8.encode('ZGJ-DEVICE-v2|$fingerprint'));
      final encoded = LicenseCodec.base32Encode(digest.bytes.sublist(0, 6));
      return encoded.substring(0, LicenseCodec.deviceCodeLength);
    }
    return legacyDeviceCode();
  }

  /// 该设备所有可接受的码：[新码, 旧码]（去重）。
  /// 验签时用候选集比对，老卡（绑旧码）和新卡（绑新码）都能通过。
  Future<List<String>> deviceCodes() async {
    final next = await deviceCode();
    final old = await legacyDeviceCode();
    return next == old ? [next] : [next, old];
  }

  Future<String?> _deviceFingerprint() async {
    if (_rawIdProvider != null) return null; // 测试注入只走 v1
    try {
      if (Platform.isAndroid) {
        return await _channel.invokeMethod<String>('deviceFingerprint');
      }
    } on Object {
      // 平台能力缺失时降级 v1
    }
    return null;
  }

  Future<String> _fallbackId() async {
    final prefs = await SharedPreferences.getInstance();
    final existing = prefs.getString(_fallbackKey);
    if (existing != null) return existing;
    final random = List<int>.generate(16, (_) => Random.secure().nextInt(256));
    final id = LicenseCodec.base32Encode(random).substring(0, 20);
    await prefs.setString(_fallbackKey, id);
    return id;
  }
}
