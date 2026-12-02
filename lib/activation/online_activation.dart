import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../core_bridge.dart';
import 'license.dart';
import 'license_codec.dart';

/// 在线激活上报（2026-11-28 对接新版服务端激活记账）：
/// 本地 Ed25519 验签仍是唯一权威；服务端做「授权码账本 + 在线吊销」，
/// 并在激活成功响应里签发：
/// - device_token（64 位 hex，同设备幂等恒定）：模块请求带
///   X-Device-Token + X-Device-Id 头，服务端按 device 回查账本放行；
/// - enc_key（base64 32 字节）：设备派生密钥，模块按设备加密用，master
///   只在服务端；
/// - token（旧格式，兼容保留）：受限类 X-Gate-Key 门禁继续用。
///
/// 设计边界：
/// - 上报内容只有设备码 + 授权码 SHA-256 摘要 + 天数 + 签发日期，
///   授权码明文不出设备；
/// - 服务端按设备码幂等，重复上报只刷新 last_seen（凭证幂等重发）；
/// - 所有网络失败静默，不影响 offline 激活链路；
/// - 在线吊销检查走 /api/activation/remote（见 remote_activation.dart），
///   status=revoked 时清本地激活记录与全部凭证。

/// 激活服务地址：guocheng1378 被 Cloudflare 整域拦截后，改走 Pages 原生域
/// （guoapp.pages.dev，不经 Cloudflare 代理，不受整域封禁影响）。
const String _apiBase = 'https://guoapp.pages.dev';
const String _tokenPrefsKey = 'activation.gate_token.v1';
const String _devicePrefsKey = 'activation.gate_device.v1';
const String _encKeyPrefsKey = 'activation.device_enc_key.v1';
const String _deviceTokenPrefsKey = 'activation.device_token.v1';
const String _deviceIdPrefsKey = 'activation.device_id.v1';
const Duration _timeout = Duration(seconds: 6);

/// 激活成功后调用：把授权码摘要登记到服务端账本（异步、尽力而为）。
/// [record] 来自本地已验签通过的激活记录；设备码用 10 位原始码
/// （与服务端账本主键一致，不再转 ZGJ- 展示格式）。
/// 返回 true 表示服务端确认入账；网络失败/被吊销返回 false，不影响本地激活。
Future<bool> registerOnlineActivation(ActivationRecord record) async {
  try {
    // 服务端按授权码原文验签入账（线上 2026-11-28 版接口要求 code 字段，
    // 只发摘要会被 code_required 拒绝，设备永远入不了账）。原文经 HTTPS
    // 传输，服务端持同一套公钥本地验签；上报 normalize 后规范形，与本地
    // 验签口径一致。
    // V2 码带签发日期（UTC 零点），转 YYYYMMDD 上报；V1 老码没有，省略该字段。
    final issueDate = await _issueDateOf(record.code);
    final uri = Uri.parse('$debugApiBase/api/activation/activate');
    final client = HttpClient()..connectionTimeout = _timeout;
    final request = await client.postUrl(uri).timeout(_timeout);
    request.headers
      ..set('Content-Type', 'application/json')
      ..set('Accept', 'application/json');
    request.write(
      jsonEncode(<String, Object?>{
        'device': record.device,
        'code': LicenseCodec.normalizeCode(record.code),
        'days': record.durationDays,
        'issue_date': ?issueDate,
      }),
    );
    final response = await request.close().timeout(_timeout);
    final body = await utf8.decoder.bind(response).join();
    client.close();
    if (response.statusCode != 200) return false;
    final data = jsonDecode(body);
    if (data is! Map || data['ok'] != true) return false;
    // 激活成功：服务端随响应签发设备凭证、设备派生密钥与旧门禁 token
    // （字段缺失 = 服务端尚未升级到该版本，保持无凭证状态，模块走全局
    // 密钥路径）。
    // - device_token：新版模块鉴权（X-Device-Token + X-Device-Id 头），
    //   同设备幂等恒定，重复激活值不变；
    // - enc_key：设备派生密钥（base64 32 字节），模块按设备加密用；
    // - token：旧门禁格式，兼容保留（受限类 X-Gate-Key 继续用）。
    final deviceToken = data['device_token'];
    if (deviceToken is String && deviceToken.isNotEmpty) {
      await _storeDeviceToken(deviceToken, record.device);
    }
    final token = data['token'];
    if (token is String && token.isNotEmpty) {
      await storeGateToken(token);
    }
    final encKey = data['enc_key'];
    if (encKey is String && encKey.isNotEmpty) {
      await _storeDeviceEncKey(encKey);
    }
    return true;
  } on Object {
    return false;
  }
}

/// 从授权码取签发日期（YYYYMMDD）：重新验签解析载荷，V2 码取 issuedAtMs
/// （UTC 零点）转日期；V1 老码或验签失败返回 null（省略字段）。
/// 验签失败不影响上报——账本只记账，不参与本地授权判定。
Future<String?> _issueDateOf(String code) async {
  try {
    final payload = await (debugVerifier ?? LicenseVerifier()).verify(code);
    final issuedAtMs = payload?.issuedAtMs;
    if (issuedAtMs == null) return null;
    final day = DateTime.fromMillisecondsSinceEpoch(issuedAtMs, isUtc: true);
    return '${day.year.toString().padLeft(4, '0')}'
        '${day.month.toString().padLeft(2, '0')}'
        '${day.day.toString().padLeft(2, '0')}';
  } on Object {
    return null;
  }
}

/// 启动凭证恢复结果：区分「本地无凭证」「有凭证但注入失败」「注入成功」，
/// 诊断启动期竞态用（注入失败时调用方仍走补登记兜底，行为不变）。
class GateRestoreResult {
  const GateRestoreResult({
    required this.injected,
    required this.hasDeviceCredential,
    required this.hasAnyCredential,
  });

  /// 凭证是否全部注入核心成功。
  final bool injected;

  /// 本地是否存有设备凭证（device_token + device_id 成对）。
  final bool hasDeviceCredential;

  /// 本地是否存有任一凭证（含旧门禁 token / 设备密钥）。
  final bool hasAnyCredential;
}

/// App 启动时同步恢复本地凭证（快速路径，无网络）：读 prefs 并注入核心。
/// 返回恢复结果——injected 且 hasDeviceCredential 表示「无需补登记」：老用户
/// 可能只有旧门禁 token，服务端账本里没有该设备，必须补跑一次上报把设备
/// 入账：服务端新版按设备账本放行模块请求，设备不入账照样被当未授权（拿
/// 伪装件）。
///
/// 模块加载前必须先等它完成：模块首请求就带鉴权头，注入与加载赛跑会让
/// 第一批请求 cred=missing，被服务端按未授权处理（正版用户拿到伪装索引）。
/// 注入只读本地 prefs + 平台通道（几十毫秒），阻塞启动的代价可接受。
Future<GateRestoreResult> restoreOnlineGateCredentials() async {
  try {
    final prefs = await SharedPreferences.getInstance();
    final token = prefs.getString(_tokenPrefsKey);
    final encKey = prefs.getString(_encKeyPrefsKey);
    final deviceToken = prefs.getString(_deviceTokenPrefsKey);
    final deviceId = prefs.getString(_deviceIdPrefsKey);
    final hasToken = token != null && token.isNotEmpty;
    final hasEncKey = encKey != null && encKey.isNotEmpty;
    final hasDeviceToken =
        deviceToken != null &&
        deviceId != null &&
        deviceId.isNotEmpty &&
        deviceToken.isNotEmpty;
    if (!hasToken && !hasEncKey && !hasDeviceToken) {
      return GateRestoreResult(
        injected: false,
        hasDeviceCredential: false,
        hasAnyCredential: false,
      );
    }
    // 注入后核实结果：applyNativeModule* 返回核心是否确认 ok==true。
    // 启动高峰期 _NativeCallPool 排队可能超时静默失败——prefs 里有 token
    // 也没用，模块请求照样 cred=missing 被当未授权（拿伪装件）。
    // 任一项失败等 800ms 重试一次，仍失败返回未注入，走补登记兜底。
    Future<bool> injectAll() async {
      var ok = true;
      if (hasDeviceToken) {
        ok = await applyNativeModuleDeviceToken(deviceToken, deviceId) && ok;
      }
      if (hasEncKey) {
        ok = await applyNativeModuleEncKey(encKey) && ok;
      }
      if (hasToken) {
        ok = await applyNativeModuleGateToken(token) && ok;
      }
      return ok;
    }

    if (await injectAll()) {
      return GateRestoreResult(
        injected: true,
        hasDeviceCredential: hasDeviceToken,
        hasAnyCredential: true,
      );
    }
    await Future<void>.delayed(const Duration(milliseconds: 800));
    if (await injectAll()) {
      return GateRestoreResult(
        injected: true,
        hasDeviceCredential: hasDeviceToken,
        hasAnyCredential: true,
      );
    }
    // 两次注入都失败（多为启动高峰核心调用排队超时）：如实返回未注入，
    // 调用方走补登记兜底（幂等重发并重新注入）。
    return GateRestoreResult(
      injected: false,
      hasDeviceCredential: hasDeviceToken,
      hasAnyCredential: true,
    );
  } on Object {
    // 恢复失败不影响离线使用。
    return GateRestoreResult(
      injected: false,
      hasDeviceCredential: false,
      hasAnyCredential: false,
    );
  }
}

/// 老用户补登记：读本地已验签记录，走同一条上报链路（网络，最长 6 秒
/// 超时）。本地缺设备凭证时需要——成功后设备入账、凭证落盘并即时注入
/// 核心，本次会话的模块请求即带新凭证；失败下次启动再试（幂等）。
/// 上报只影响服务端账本，晚一点不影响首页和播放，调用方不必等待。
/// 返回是否登记成功（服务端确认入账并签发凭证），调用方据此决定是否
/// 重载模块索引。
Future<bool> registerPendingActivation() async {
  try {
    final prefs = await SharedPreferences.getInstance();
    final record = ActivationStore(prefs).load();
    if (record == null) return false;
    return await registerOnlineActivation(record);
  } on Object {
    // 上报失败不影响离线使用。
    return false;
  }
}

/// 诊断快照用：只回报各类凭证是否在本地存在，不返回值本身。
Future<Map<String, bool>> onlineCredentialPresence() async {
  final prefs = await SharedPreferences.getInstance();
  bool has(String key) => prefs.getString(key)?.isNotEmpty == true;
  return <String, bool>{
    'gateToken': has(_tokenPrefsKey),
    'encKey': has(_encKeyPrefsKey),
    'deviceToken': has(_deviceTokenPrefsKey) && has(_deviceIdPrefsKey),
  };
}

/// 清本地门禁凭证（退出登录/解绑时调用；换机时服务端记录由管理端吊销）。
Future<void> clearOnlineGateToken() async {
  try {
    final prefs = await SharedPreferences.getInstance();
    await applyNativeModuleGateToken('');
    await applyNativeModuleEncKey('');
    await applyNativeModuleDeviceToken('', '');
    await prefs.remove(_tokenPrefsKey);
    await prefs.remove(_devicePrefsKey);
    await prefs.remove(_encKeyPrefsKey);
    await prefs.remove(_deviceTokenPrefsKey);
    await prefs.remove(_deviceIdPrefsKey);
  } on Object {
    // 静默。
  }
}

/// 门禁 token 落盘/清除（历史远程激活链路复用同一存储键，启动恢复逻辑不变）。
/// 传 null 或空串 = 清除；同时注入/清空 Go 侧当前 token，并连带清除设备
/// 派生密钥与设备凭证（三者成对生效，吊销后不留半截凭证）。
Future<void> storeGateToken(String? token) async {
  final prefs = await SharedPreferences.getInstance();
  if (token == null || token.isEmpty) {
    await prefs.remove(_tokenPrefsKey);
    await applyNativeModuleGateToken('');
    await _clearDeviceEncKey(prefs);
    await _clearDeviceToken(prefs);
  } else {
    await prefs.setString(_tokenPrefsKey, token);
    await applyNativeModuleGateToken(token);
  }
}

/// 设备派生密钥落盘并注入核心（base64 原样存储，核心侧解码校验长度）。
Future<void> _storeDeviceEncKey(String encKey) async {
  final prefs = await SharedPreferences.getInstance();
  await prefs.setString(_encKeyPrefsKey, encKey);
  await applyNativeModuleEncKey(encKey);
}

/// 清除设备派生密钥（落盘 + 核心注入一并清）。
Future<void> _clearDeviceEncKey(SharedPreferences prefs) async {
  await prefs.remove(_encKeyPrefsKey);
  await applyNativeModuleEncKey('');
}

/// 设备凭证落盘并注入核心（device_token 与设备码成对存储）。
Future<void> _storeDeviceToken(String deviceToken, String deviceId) async {
  final prefs = await SharedPreferences.getInstance();
  await prefs.setString(_deviceTokenPrefsKey, deviceToken);
  await prefs.setString(_deviceIdPrefsKey, deviceId);
  await applyNativeModuleDeviceToken(deviceToken, deviceId);
}

/// 清除设备凭证（落盘 + 核心注入一并清）。
Future<void> _clearDeviceToken(SharedPreferences prefs) async {
  await prefs.remove(_deviceTokenPrefsKey);
  await prefs.remove(_deviceIdPrefsKey);
  await applyNativeModuleDeviceToken('', '');
}

/// 测试辅助：注入自定义 API 基址（默认走 dpdns 生产）。
@visibleForTesting
String debugApiBase = _apiBase;

/// 测试辅助：注入验签器（默认用内置公钥；测试签的码用它才能取到签发日期）。
@visibleForTesting
LicenseVerifier? debugVerifier;
