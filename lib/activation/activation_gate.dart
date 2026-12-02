import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'activation_screen.dart';
import 'device_id.dart';
import 'license.dart';
import 'license_codec.dart';
import 'remote_activation.dart';

/// 激活门禁：授权有效渲染 [child]；否则渲染激活页。
class ActivationGate extends StatefulWidget {
  const ActivationGate({
    super.key,
    required this.child,
    this.debugDeviceCode,
    this.debugVerifier,
    this.debugStore,
  });

  final Widget child;

  /// —— 以下仅测试注入用，生产代码不传 ——
  final String? debugDeviceCode;
  final LicenseVerifier? debugVerifier;
  final Future<SharedPreferences>? debugStore;

  @override
  State<ActivationGate> createState() => _ActivationGateState();
}

enum _GatePhase { loading, locked, unlocked }

class _ActivationGateState extends State<ActivationGate> {
  _GatePhase _phase = _GatePhase.loading;
  String _deviceCode = '';
  List<String> _acceptedDevices = const <String>[];

  @override
  void initState() {
    super.initState();
    _evaluate();
  }

  Future<SharedPreferences> _resolvePrefs() =>
      widget.debugStore ?? SharedPreferences.getInstance();

  Future<String> _resolveDeviceCode() async =>
      widget.debugDeviceCode ?? DeviceIdentity.instance.deviceCode();

  Future<LicensePayload?> _verify(String code) async =>
      (widget.debugVerifier ?? LicenseVerifier()).verify(code);

  Future<void> _evaluate() async {
    // 测试环境直通：全量 App 的既有套件直接 pump 首页，而设备码解析
    // （Windows 走 Process.run）在 fake-async 测试区永不完成，门禁会卡在
    // loading 使 pumpAndSettle 超时。显式注入 debug 参数的激活测试不受影响，
    // 生产行为不变。
    // kDebugMode 守卫：环境变量在 release 二进制里同样可被外部设置，
    // 只靠 containsKey('FLUTTER_TEST') 等于给发布包留了后门。
    if (kDebugMode &&
        widget.debugDeviceCode == null &&
        widget.debugVerifier == null &&
        widget.debugStore == null &&
        Platform.environment.containsKey('FLUTTER_TEST')) {
      if (!mounted) return;
      setState(() => _phase = _GatePhase.unlocked);
      return;
    }
    setState(() => _phase = _GatePhase.loading);
    try {
      final deviceCode = await _resolveDeviceCode();
      final accepted = widget.debugDeviceCode != null
          ? <String>[deviceCode]
          : await DeviceIdentity.instance.deviceCodes();
      final prefs = await _resolvePrefs();
      final store = ActivationStore(prefs);
      final record = store.load();
      final payload = await _verify(record?.code ?? '');
      var status = evaluateActivation(
        record: record,
        verified: payload,
        currentDevice: deviceCode,
        acceptedDevices: accepted,
        now: DateTime.now(),
      );
      if (status != ActivationStatus.active) {
        if (record != null) await store.clear();
        // 远程放行兜底：本地记录无效时看远程授权（设备码白名单）。
        final grant = RemoteGrantStore(prefs).load();
        if (grant != null &&
            accepted.contains(grant.device) &&
            (grant.isPermanent ||
                (grant.expiresAtMs > 0 &&
                    DateTime.now().millisecondsSinceEpoch <=
                        grant.expiresAtMs))) {
          status = ActivationStatus.active;
        }
      }
      if (!mounted) return;
      setState(() {
        _deviceCode = deviceCode;
        _acceptedDevices = accepted;
        _phase =
            status == ActivationStatus.active ? _GatePhase.unlocked : _GatePhase.locked;
      });
      // 启动后问一次服务端：白名单新增即时解锁、被拉黑即时落锁。
      // 测试注入模式跳过，避免假异步区挂网络。
      if (widget.debugDeviceCode == null &&
          widget.debugVerifier == null &&
          widget.debugStore == null) {
        unawaited(_checkRemote(deviceCode, accepted));
      }
    } on Object {
      if (!mounted) return;
      setState(() {
        _deviceCode = widget.debugDeviceCode ?? '';
        _phase = _GatePhase.locked;
      });
    }
  }

  /// 远程状态核对：吊销/移除同步到本地门禁状态；active 仅代表上报过
  /// 激活，不改变门禁判定（本地验签仍是唯一权威）。
  Future<void> _checkRemote(
    String deviceCode,
    List<String> accepted,
  ) async {
    final result = await checkRemoteActivation(deviceCode);
    if (!mounted) return;
    switch (result) {
      case RemoteActivationStatus.unreachable:
        // 网络失败保持现状，下次启动重试。
        return;
      case RemoteActivationStatus.active:
        // 账本有记录且未吊销：仅记账状态，门禁维持本地判定。
        return;
      case RemoteActivationStatus.revoked:
        // 服务端已拉黑：清远程授权与本地记录，门禁落锁。
        await applyRemoteRevocation();
        if (!mounted) return;
        setState(() => _phase = _GatePhase.locked);
        return;
      case RemoteActivationStatus.none:
        // 账本无记录：清历史远程授权（新版服务端已无白名单放行）；
        // 若当前靠它解锁而本地记录无效，退回锁定。
        final prefs = await _resolvePrefs();
        await RemoteGrantStore(prefs).clear();
        if (_phase != _GatePhase.unlocked) return;
        final record = ActivationStore(prefs).load();
        final payload = await _verify(record?.code ?? '');
        final status = evaluateActivation(
          record: record,
          verified: payload,
          currentDevice: deviceCode,
          acceptedDevices: accepted,
          now: DateTime.now(),
        );
        if (!mounted) return;
        setState(() => _phase =
            status == ActivationStatus.active ? _GatePhase.unlocked : _GatePhase.locked);
        return;
    }
  }

  Future<void> _onActivated(ActivationRecord record) async {
    final prefs = await _resolvePrefs();
    await ActivationStore(prefs).save(record);
    if (!mounted) return;
    setState(() => _phase = _GatePhase.unlocked);
  }

  @override
  Widget build(BuildContext context) {
    switch (_phase) {
      case _GatePhase.loading:
        return const Scaffold(body: Center(child: CircularProgressIndicator()));
      case _GatePhase.locked:
        return ActivationScreen(
          deviceCode: _deviceCode,
          acceptedDeviceCodes: _acceptedDevices,
          onActivated: _onActivated,
          verifier: widget.debugVerifier,
        );
      case _GatePhase.unlocked:
        return widget.child;
    }
  }
}
