import 'activation/online_activation.dart' show onlineCredentialPresence;

/// 播放问题诊断快照（2026-11-29）：启动期凭证注入与补登记都是静默尽力而
/// 为，出问题时用户拿不到日志；把这几条关键状态记在内存里，随反馈文本
/// 带出，远程即可定位是不是「启动期凭证竞态」。
/// 只记有无与结果，绝不记录任何凭证值本身。
class DiagSnapshot {
  static DateTime? _startupInjectAt;
  static bool? _startupInjected;
  static bool? _startupHasDeviceCredential;
  static DateTime? _registerAt;
  static bool? _registerOk;
  static DateTime? _indexFetchAt;
  static bool? _indexFetchOk;
  static int? _indexFetchCount;
  static String? _indexFetchReason;

  /// 启动凭证注入结果（restoreOnlineGateCredentials 返回后记一次）。
  static void recordStartupInject({
    required bool injected,
    required bool hasDeviceCredential,
  }) {
    _startupInjectAt = DateTime.now();
    _startupInjected = injected;
    _startupHasDeviceCredential = hasDeviceCredential;
  }

  /// 补登记结果（registerPendingActivation 返回后记一次）。
  static void recordRegister({required bool ok}) {
    _registerAt = DateTime.now();
    _registerOk = ok;
  }

  /// 模块仓库索引拉取结果（loadSourceModules 后台拉取后记一次）。
  /// [reason] 记录联网索引失败原因（核心 warning，不含任何敏感内容）。
  static void recordIndexFetch({
    required bool ok,
    int count = 0,
    String? reason,
  }) {
    _indexFetchAt = DateTime.now();
    _indexFetchOk = ok;
    _indexFetchCount = count;
    _indexFetchReason = ok ? null : (reason ?? _indexFetchReason);
  }

  static String _fmt(DateTime? t) {
    if (t == null) return '无记录';
    final l = t.toLocal();
    String two(int v) => v.toString().padLeft(2, '0');
    return '${l.year.toString().padLeft(4, '0')}-${two(l.month)}-${two(l.day)} '
        '${two(l.hour)}:${two(l.minute)}:${two(l.second)}';
  }

  static String _okLabel(bool? ok, {String none = '无记录'}) {
    if (ok == null) return none;
    return ok ? '成功' : '失败';
  }

  /// 汇总为反馈文本附带的诊断段；任何一步失败都降级为「不可用」，不抛错，
  /// 不影响反馈主流程。
  static Future<String> summary() async {
    try {
      final presence = await onlineCredentialPresence();
      return <String>[
        '----',
        '诊断（自动附带，不含任何凭证内容）：',
        '本地凭证：设备凭证${presence['deviceToken'] == true ? '有' : '无'}、'
            '门禁${presence['gateToken'] == true ? '有' : '无'}、'
            '设备密钥${presence['encKey'] == true ? '有' : '无'}',
        '启动注入：${_fmt(_startupInjectAt)}'
            '（${_okLabel(_startupInjected)}，'
            '设备凭证${_startupHasDeviceCredential == true ? '有' : '无'}）',
        '补登记：${_fmt(_registerAt)}（${_okLabel(_registerOk, none: '未触发')}）',
        '索引拉取：${_fmt(_indexFetchAt)}'
            '（${_okLabel(_indexFetchOk)}'
            '${_indexFetchOk == true ? ' ${_indexFetchCount ?? 0} 条' : ''}'
            '${_indexFetchReason == null ? '' : '：$_indexFetchReason'}）',
      ].join('\n');
    } on Object {
      return '----\n诊断：信息不可用';
    }
  }
}
