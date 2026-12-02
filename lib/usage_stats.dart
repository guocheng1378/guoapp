import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'activation/device_id.dart';
import 'activation/license.dart';
import 'activation/online_activation.dart';
import 'app_layout.dart' show appVersion;
import 'core_bridge.dart';

/// 匿名使用统计（2026-11-27）：按天汇总各站源模块的使用次数，连同设备码
/// 上报到果酱站。服务端用途有二：一是看哪些模块真正有人用、指导维护排序；
/// 二是防盗——同一授权码被多少台设备在用、有多少从未激活的设备在跑，一查便知。
///
/// 设计边界：
/// - 只记「哪个模块被用了多少次」，不记看了什么剧、搜了什么词；
/// - 设备码与授权码在激活链路本就上报过，这里复用同一标识，不新增敏感面；
/// - 设置里可随时关闭（默认开启）；关闭后既不上报也不计数；
/// - 上报失败静默，待报计数落盘，下次启动合并补报；网络异常不影响使用。
class UsageStats {
  UsageStats._();

  /// 站源使用计数（进程内累计，上报时取走）。
  static final Map<String, int> _counts = <String, int>{};

  /// 开关镜像：设置页改动后同步到这里，桥接层计数前先看它。
  static bool enabled = true;

  /// 上报节流：两次上报至少间隔该时长，避免每次重启都打一次服务端。
  /// 有积压待报时退避放宽为 1 小时：积压说明上次没报成（如请求体被服务端
  /// 拒绝），别等满 12 小时才重试。
  static const _throttle = Duration(hours: 12);
  static const _retryThrottle = Duration(hours: 1);

  /// 单次上报的网络超时。
  static const _timeout = Duration(seconds: 6);

  static const _enabledKey = 'usage.stats.enabled.v1';
  static const _lastReportKey = 'usage.stats.lastReportAt.v1';
  static const _pendingKey = 'usage.stats.pending.v1';

  /// 最近一次上报尝试的诊断记录（无论成败都写）：时间、完整 URL、
  /// 返回码或异常文本。手机上没有控制台，排障时读这个键即可定位
  /// 断点在「没发出 / 发出被拒 / 网络异常」哪一环（2026-11-29 排障）。
  static const _lastAttemptKey = 'usage.stats.lastAttempt.v1';

  static Future<void> _writeAttempt(
    SharedPreferences prefs, {
    required String url,
    bool? ok,
    int? status,
    String? error,
    int? pendingCount,
    bool? deviceOk,
  }) async {
    try {
      await prefs.setString(
        _lastAttemptKey,
        jsonEncode(<String, Object>{
          'ts': DateTime.now().millisecondsSinceEpoch,
          'ok': ?ok,
          'status': ?status,
          'error': ?error,
          // 本次尝试时 pending 里的模块数：区分「没数据不发」与「有数据
          // 发不出去」。
          'pending_count': ?pendingCount,
          // deviceCode 是否取到：空码时服务端必拒，直接暴露取码环节问题。
          'device_ok': ?deviceOk,
          'url': url,
        }),
      );
    } on Object {
      // 诊断写失败不影响主流程。
    }
  }

  /// 桥接层在站源请求时调用：记一次模块使用。关闭时不计数。
  static void recordSource(String? source) {
    if (!enabled || source == null || source.isEmpty) return;
    _counts.update(source, (count) => count + 1, ifAbsent: () => 1);
  }

  /// 取走当前计数（清零）。
  static Map<String, int> takeCounts() {
    final taken = Map<String, int>.from(_counts);
    _counts.clear();
    return taken;
  }

  /// 启动后调用（不阻塞）：到期且开关开启时上报一次。
  static Future<void> maybeReport(AppRepository repository) async {
    try {
      final prefs = await SharedPreferences.getInstance();
      enabled = prefs.getBool(_enabledKey) ?? true;
      if (!enabled) return;
      final pending = _decodePending(prefs.getString(_pendingKey));
      final lastMs = prefs.getInt(_lastReportKey) ?? 0;
      final now = DateTime.now();
      // 节流按积压情况选档：有积压说明上次没报成，用短退避尽快重试。
      final throttle = pending.isEmpty ? _throttle : _retryThrottle;
      final due = lastMs == 0 ||
          now.millisecondsSinceEpoch - lastMs >= throttle.inMilliseconds;
      if (!due) return;
      final counts = takeCounts();
      final merged = _merge(pending, counts);
      // 首次上报（从未成功上报过）即使没有模块计数也放行一次，
      // 让服务端能统计到「装了但没点开任何站源」的设备，否则装机量会明显偏低。
      // 之后仍按「有计数才报」执行，避免每 12 小时灌一条空记录。
      final firstReport = lastMs == 0;
      if (merged.isEmpty && !firstReport) return;
      final payload = await _buildPayload(prefs, merged, now);
      if (await _post(payload, pendingCount: merged.length)) {
        await prefs.setInt(_lastReportKey, now.millisecondsSinceEpoch);
        await prefs.remove(_pendingKey);
      } else {
        // 失败留待下次：待报计数落盘，避免进程被杀丢数据。
        await prefs.setString(_pendingKey, jsonEncode(merged));
      }
    } on Object {
      // 统计失败不影响使用。
    }
  }

  /// 切后台/退出前冲一次：把本次会话累计的模块计数并入待报队列落盘。
  /// 到期就顺带上报；未到期或失败仅落盘，等下次启动/后台合并补报。
  /// 没有这一步，进程内计数会随进程死亡丢失——启动瞬间计数必为空，
  /// 只靠启动上报永远凑不齐数据（2343 统计不上传的根因之一）。
  static Future<void> flushOnBackground() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      // 直接读偏好而非内存镜像：冷启动直接切后台时 maybeReport 可能还没跑过。
      if (!(prefs.getBool(_enabledKey) ?? true)) {
        _counts.clear();
        await prefs.remove(_pendingKey);
        return;
      }
      final counts = takeCounts();
      final pending = _decodePending(prefs.getString(_pendingKey));
      // 本次会话无计数但盘上有积压时也要尝试补报：积压说明上次没报成，
      // 只等下次启动会拖到节流到期，切后台是更近的重试时机。
      if (counts.isEmpty && pending.isEmpty) return;
      final merged = _merge(pending, counts);
      final lastMs = prefs.getInt(_lastReportKey) ?? 0;
      final now = DateTime.now();
      // 节流按积压情况选档，与 maybeReport 同规则。
      final throttle = pending.isEmpty ? _throttle : _retryThrottle;
      final due = lastMs == 0 ||
          now.millisecondsSinceEpoch - lastMs >= throttle.inMilliseconds;
      if (due &&
          await _post(
            await _buildPayload(prefs, merged, now),
            pendingCount: merged.length,
          )) {
        await prefs.setInt(_lastReportKey, now.millisecondsSinceEpoch);
        await prefs.remove(_pendingKey);
        return;
      }
      // 未到期或上报失败：落盘待报，下次启动/后台继续补报。
      await prefs.setString(_pendingKey, jsonEncode(merged));
    } on Object {
      // 统计失败不影响使用。
    }
  }

  /// 设置页开关：同步内存镜像并落盘。关闭后立即停止计数与上报。
  static Future<void> setEnabled(bool value) async {
    enabled = value;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setBool(_enabledKey, value);
  }

  static Map<String, int> _decodePending(String? raw) {
    if (raw == null || raw.isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! Map) return const {};
      return {
        for (final entry in decoded.entries)
          if (entry.value is int) entry.key as String: entry.value as int,
      };
    } on Object {
      return const {};
    }
  }

  static Map<String, int> _merge(
    Map<String, int> pending,
    Map<String, int> counts,
  ) {
    final merged = Map<String, int>.from(pending);
    counts.forEach((key, value) {
      merged.update(key, (count) => count + value, ifAbsent: () => value);
    });
    return merged;
  }

  static Future<Map<String, Object>> _buildPayload(
    SharedPreferences prefs,
    Map<String, int> modules,
    DateTime now,
  ) async {
    // 设备码用当前算法；激活记录里的授权码一并带上，服务端存 reports.code
    // 用于按码聚合防盗（服务端不校验该字段，缺省即省略）。
    // deviceCode 加 3 秒超时：平台通道异常挂起时降级空串，让请求照发、
    // 由服务端/诊断记录暴露问题，而不是整条上报链路无声卡死。
    String device = '';
    try {
      device = await DeviceIdentity.instance
          .deviceCode()
          .timeout(const Duration(seconds: 3));
    } on Object {
      device = '';
    }
    final record = ActivationStore(prefs).load();
    final code = record?.code;
    return <String, Object>{
      'device': device,
      'code': ?code,
      'version': appVersion,
      'platform': Platform.operatingSystem,
      'modules': modules,
      'ts': now.millisecondsSinceEpoch,
    };
  }

  /// 测试辅助：注入自定义上报函数（默认真实 HTTP）。flutter_test 会劫持
  /// HttpClient（一律回 400），单测经此注入本地桩，绕开网络劫持。
  @visibleForTesting
  static Future<bool> Function(Map<String, Object> payload)? debugPost;

  static Future<bool> _post(
    Map<String, Object> payload, {
    required int pendingCount,
  }) async {
    final poster = debugPost;
    if (poster != null) return poster(payload);
    final prefs = await SharedPreferences.getInstance();
    final url = '$debugApiBase/api/stats/report';
    // device_ok：本次尝试是否取到设备码。空码时服务端会拒（device 非空
    // 硬性要求），诊断里能直接区分「没数据不发」和「有数据发不出去」。
    final deviceOk = (payload['device'] as String?)?.isNotEmpty ?? false;
    try {
      final client = HttpClient()..connectionTimeout = _timeout;
      final request = await client
          .postUrl(Uri.parse(url))
          .timeout(_timeout);
      request.headers
        ..set('Content-Type', 'application/json')
        ..set('Accept', 'application/json');
      request.write(jsonEncode(payload));
      final response = await request.close().timeout(_timeout);
      await response.drain<void>();
      client.close();
      final ok = response.statusCode == 200;
      await _writeAttempt(
        prefs,
        url: url,
        ok: ok,
        status: response.statusCode,
        pendingCount: pendingCount,
        deviceOk: deviceOk,
      );
      return ok;
    } on Object catch (failure) {
      // 连接超时 / DNS 失败 / TLS 异常等：诊断落盘，待报计数由调用方保留。
      await _writeAttempt(
        prefs,
        url: url,
        error: failure.toString(),
        pendingCount: pendingCount,
        deviceOk: deviceOk,
      );
      return false;
    }
  }
}
