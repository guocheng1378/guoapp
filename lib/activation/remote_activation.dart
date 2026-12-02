import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:shared_preferences/shared_preferences.dart';

import 'license.dart';
import 'online_activation.dart' show debugApiBase, storeGateToken;

/// 远程状态核对（2026-11-28 对接新版激活账本）：服务端不再按白名单
/// 签发 token 放行，本模块只负责「启动问一次」的在线吊销检查，以及
/// 历史远程授权数据（RemoteGrantStore）的清理。
///
/// 设计边界：
/// - 本地 Ed25519 验签仍是唯一权威，账本状态不参与门禁放行判定；
/// - status=revoked 时清远程授权与本地记录，双端一起失效；
/// - 网络失败静默，保持现状，下次启动重试。

/// 远程授权存取：与本地授权记录分开存，门禁在本地记录无效时兜底看这里。
class RemoteGrantStore {
  RemoteGrantStore(this._prefs);

  static const _key = 'activation.remote.grant.v1';

  final SharedPreferences _prefs;

  ActivationRecord? load() {
    try {
      final raw = _prefs.getString(_key);
      if (raw == null) return null;
      return ActivationRecord.fromJson(jsonDecode(raw));
    } on Object {
      return null;
    }
  }

  Future<void> save(ActivationRecord record) =>
      _prefs.setString(_key, jsonEncode(record.toJson()));

  Future<void> clear() => _prefs.remove(_key);
}

/// 远程状态查询结果。
enum RemoteActivationStatus {
  /// 服务端账本中有该设备且状态正常。仅代表上报过激活，
  /// 不等于授权放行——本地验签仍是唯一权威。
  active,

  /// 服务端已吊销该设备。
  revoked,

  /// 服务端无该设备的账本记录（从未上报过）。
  none,

  /// 网络失败/响应异常，保持现状。
  unreachable,
}

/// 启动/门禁评估时调用：问一次服务端本设备的账本状态（在线吊销检查）。
/// [device] 为 10 位原始设备码（与服务端账本主键一致）。
Future<RemoteActivationStatus> checkRemoteActivation(String device) async {
  try {
    final uri = Uri.parse(
        '$debugApiBase/api/activation/remote?device=${Uri.encodeQueryComponent(device)}');
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 6);
    final request = await client.getUrl(uri);
    final response = await request.close().timeout(const Duration(seconds: 6));
    final body = await utf8.decoder.bind(response).join();
    client.close();
    // 无记录走 404（ok:false + status:not_found），单独识别成 none；
    // 其余非 200 一律视为不可达。
    if (response.statusCode != 200) {
      if (response.statusCode == 404 &&
          _statusOf(body) == 'not_found') {
        return RemoteActivationStatus.none;
      }
      return RemoteActivationStatus.unreachable;
    }
    switch (_statusOf(body)) {
      case 'active':
        return RemoteActivationStatus.active;
      case 'revoked':
        return RemoteActivationStatus.revoked;
      case 'not_found':
        return RemoteActivationStatus.none;
      default:
        return RemoteActivationStatus.unreachable;
    }
  } on Object {
    return RemoteActivationStatus.unreachable;
  }
}

/// 从响应体取 status 字段；解析失败返回空串（按不可达处理）。
String _statusOf(String body) {
  try {
    final data = jsonDecode(body);
    if (data is Map && data['status'] is String) {
      return data['status'] as String;
    }
  } on Object {
    // 落到下面的空串返回。
  }
  return '';
}

/// 远程吊销落地：清远程授权与门禁 token；[alsoClearLocal] 时连本地
/// 授权记录一起清（服务端已把该设备/授权码拉黑，本地留着只会显示过期态）。
Future<void> applyRemoteRevocation({bool alsoClearLocal = true}) async {
  try {
    final prefs = await SharedPreferences.getInstance();
    await RemoteGrantStore(prefs).clear();
    await storeGateToken(null);
    if (alsoClearLocal) {
      await ActivationStore(prefs).clear();
    }
  } on Object {
    // 静默。
  }
}

/// 远程条目移除（白名单撤销但未拉黑）：只清远程授权，本地记录不动。
Future<void> clearRemoteGrant() async {
  try {
    final prefs = await SharedPreferences.getInstance();
    await RemoteGrantStore(prefs).clear();
  } on Object {
    // 静默。
  }
}
