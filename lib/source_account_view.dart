import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:qr_flutter/qr_flutter.dart';
import 'package:url_launcher/url_launcher.dart';

import 'app_layout.dart';
import 'core_bridge.dart';
import 'floating_card.dart';
import 'local_store.dart';
import 'models.dart';
import 'slider_captcha_solver.dart';
import 'source_account.dart';
import 'source_cloud_shelf.dart';

/// 站源账号登录/登出 UI（对齐上游 #280 的 source_account_view，按真果鉴
/// 结构改写：无 FocusRing/翻译层，弹窗走统一的玻璃浮卡）。

String _resolveSourceName(String source, String? sourceName) {
  final given = sourceName?.trim() ?? '';
  if (given.isNotEmpty) return given;
  final siteName = SourceSite.byId(source)?.name.trim() ?? '';
  return siteName.isNotEmpty ? siteName : source;
}

/// 官方 passport 业务错误码 → 可读提示（1203/1206 语义取自红果同族
/// 开源实现 hongguoTV 的实测记录：1203=错误次数过多或验证码过期，
/// 1206=发送太频繁，均需等限流解除；文案避开「验证码」「安全验证」
/// 触发词，避免被误判为滑块失败；未识别的码原样透出）。
String _describeAccountError(Object failure) {
  final message = '$failure';
  if (message.contains('ACCOUNT_BUSINESS_1105')) {
    return '平台要求滑块人机验证，暂时无法继续，请改用下方「用 App 扫码登录」';
  }
  if (message.contains('ACCOUNT_BUSINESS_1203')) {
    return '尝试次数过多或已过期，平台暂时限制了该号码，请过几小时再试，或改用下方「用 App 扫码登录」';
  }
  if (message.contains('ACCOUNT_BUSINESS_1206')) {
    return '发送太频繁，请稍等几分钟再试，或改用下方「用 App 扫码登录」';
  }
  return message;
}

/// 打开登录弹窗：成功返回登录后的账号快照（取消/失败返回 null）。
Future<SourceAccount?> showSourceAccountLogin(
  BuildContext context, {
  required AppRepository repository,
  required String source,
  String? sourceName,
}) => showFloatingDialog<SourceAccount>(
  context: context,
  barrierLabel: '登录站源账号',
  width: 352,
  title: Text('登录${_resolveSourceName(source, sourceName)}'),
  content: _SourceLoginForm(
    repository: repository,
    source: source,
    sourceName: _resolveSourceName(source, sourceName),
  ),
);

/// 模块卡片上的登录/退出按钮：自己拉账号快照，登录走弹窗，退出直接调接口。
/// 登录态且模块声明 cloudShelf 能力、调用方给了 store 时，点按弹菜单
/// （云端追剧/退出登录）；其余情况保持点按=登录/退出。
class SourceAccountButton extends StatefulWidget {
  const SourceAccountButton({
    super.key,
    required this.repository,
    required this.source,
    this.sourceName,
    this.revision = 0,
    this.store,
  });

  final AppRepository repository;
  final String source;
  final String? sourceName;

  /// 外部（模块页刷新）递增时强制重拉账号快照。
  final int revision;

  /// 云端追剧进详情页要用的本地存储；未传则不提供云端追剧入口。
  final LocalStore? store;

  @override
  State<SourceAccountButton> createState() => _SourceAccountButtonState();
}

class _SourceAccountButtonState extends State<SourceAccountButton> {
  SourceAccount? _account;
  var _busy = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) => _load());
  }

  @override
  void didUpdateWidget(SourceAccountButton oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.source != widget.source ||
        oldWidget.revision != widget.revision) {
      _account = null;
      _busy = false;
      _load();
    }
  }

  Future<void> _load() async {
    final source = widget.source;
    final account = await widget.repository
        .sourceAccount(source)
        .catchError((_) => const SourceAccount());
    if (mounted && widget.source == source) setState(() => _account = account);
  }

  Future<void> _login() async {
    final source = widget.source;
    final account = await showSourceAccountLogin(
      context,
      repository: widget.repository,
      source: source,
      sourceName: widget.sourceName,
    );
    if (account != null && mounted && widget.source == source) {
      setState(() => _account = account);
    }
  }

  Future<void> _logout() async {
    final source = widget.source;
    setState(() => _busy = true);
    try {
      final account = await widget.repository.sourceAccountLogout(source);
      if (mounted && widget.source == source) {
        setState(() => _account = account);
      }
    } catch (failure) {
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('$failure')));
      }
    } finally {
      if (mounted && widget.source == source) setState(() => _busy = false);
    }
  }

  void _toggle() {
    final account = _account;
    if (account == null || _busy) return;
    // 云端追剧入口：登录态 + 模块声明能力 + 有 store（进详情页要用）。
    if (account.loggedIn &&
        account.supportsCloudShelf &&
        widget.store != null) {
      _showMenu(account);
      return;
    }
    account.loggedIn ? _logout() : _login();
  }

  Future<void> _showMenu(SourceAccount account) async {
    final source = widget.source;
    final action = await showFloatingDialog<String>(
      context: context,
      barrierLabel: '站源账号操作',
      width: 280,
      title: Text('已登录${_resolveSourceName(source, widget.sourceName)}'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextButton(
            onPressed: () => Navigator.pop(context, 'cloudShelf'),
            child: const Text('云端追剧'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, 'history'),
            child: const Text('观看历史'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, 'logout'),
            child: const Text('退出登录'),
          ),
        ],
      ),
    );
    if (!mounted || action == null || widget.source != source) return;
    if (action == 'cloudShelf' || action == 'history') {
      await Navigator.push<void>(
        context,
        MaterialPageRoute(
          builder: (_) => SourceCloudShelfScreen(
            repository: widget.repository,
            store: widget.store!,
            source: source,
            sourceName: _resolveSourceName(source, widget.sourceName),
            mode: action == 'history'
                ? SourceCloudShelfMode.history
                : SourceCloudShelfMode.shelf,
          ),
        ),
      );
      // 从追剧页回来重拉快照（会话可能被模块端刷新）。
      if (mounted) _load();
      return;
    }
    if (action == 'logout') await _logout();
  }

  @override
  Widget build(BuildContext context) {
    final account = _account;
    final loggedIn = account?.loggedIn ?? false;
    // 登录态用带边框的文字按钮（昵称/「已登录」），与未登录的登录图标
    // 明显区分——此前两态都是图标，用户分不清是否已登录。
    if (loggedIn) {
      final name = (account?.name ?? '').trim();
      return Tooltip(
        message: '已登录，点按管理',
        child: OutlinedButton(
          key: ValueKey('source-account-${widget.source}'),
          onPressed: _account != null && !_busy ? _toggle : null,
          style: OutlinedButton.styleFrom(
            padding: const EdgeInsets.symmetric(horizontal: 12),
            minimumSize: const Size(0, 40),
          ),
          child: Text(
            name.isEmpty ? '已登录' : name,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
        ),
      );
    }
    return IconButton(
      key: ValueKey('source-account-${widget.source}'),
      tooltip: '登录',
      onPressed: _account != null && !_busy ? _toggle : null,
      icon: const Icon(Icons.login_rounded),
    );
  }
}

/// 登录弹窗内容：先拉账号配置（表单字段/验证码类型/注册链接），提交时
/// 滑块验证码自动求解（失败自动换码重试，最多 3 次），也支持手动拖动。
class _SourceLoginForm extends StatefulWidget {
  const _SourceLoginForm({
    required this.repository,
    required this.source,
    required this.sourceName,
  });

  final AppRepository repository;
  final String source;
  final String sourceName;

  @override
  State<_SourceLoginForm> createState() => _SourceLoginFormState();
}

class _SourceLoginFormState extends State<_SourceLoginForm> {
  static const _autoSolveAttempts = 3;

  SourceAccount? _config;
  String? _loadError;
  List<SourceAccountField> _fields = const [];
  final _controllers = <TextEditingController>[];
  final _focusNodes = <FocusNode>[];
  var _verifying = false;
  var _busy = false;
  var _reloading = false;
  var _captchaGeneration = 0;
  SliderCaptcha? _captcha;
  String? _error;
  // 短信验证码倒计时（秒）：发码成功后按模块回执的 retryAfter 起倒计时。
  var _smsCountdown = 0;
  var _smsSending = false;
  Timer? _smsTimer;
  // 扫码登录会话：qrUrl 渲染成二维码，2 秒轮询一次直到确认或过期。
  var _qrMode = false;
  var _qrLoading = false;
  var _qrWaiting = false;
  // 轮询防重入：上一轮请求未返回时跳过本轮定时触发，避免慢网络下重复打官方接口。
  var _qrPolling = false;
  String? _qrToken;
  String? _qrUrl;
  DateTime? _qrExpiresAt;
  Timer? _qrPollTimer;
  // 二维码有效期仅约 60 秒：过期后自动换新码，用户无感续扫；
  // 连续自动换码次数封顶，防止官方会话异常时空转刷接口。
  var _qrAutoRefreshes = 0;
  static const _qrAutoRefreshLimit = 5;
  // 自动换码后的中性提示（区别于错误红字）。
  String? _qrNotice;

  @override
  void initState() {
    super.initState();
    _loadConfig();
  }

  @override
  void dispose() {
    _smsTimer?.cancel();
    _qrPollTimer?.cancel();
    _clearFieldInputs();
    super.dispose();
  }

  void _clearFieldInputs() {
    for (final controller in _controllers) {
      controller.dispose();
    }
    for (final node in _focusNodes) {
      node.dispose();
    }
    _controllers.clear();
    _focusNodes.clear();
  }

  /// 按账号配置重建表单控件（配置可能随重试变化）。
  void _installFields(SourceAccount config) {
    _clearFieldInputs();
    final fields = config.effectiveFields;
    _fields = fields;
    for (var i = 0; i < fields.length; i++) {
      _controllers.add(TextEditingController());
      _focusNodes.add(FocusNode());
    }
    _config = config;
  }

  Future<void> _loadConfig() async {
    setState(() {
      _config = null;
      _loadError = null;
    });
    try {
      final config = await widget.repository.sourceAccount(widget.source);
      if (!mounted) return;
      setState(() => _installFields(config));
      // 模块支持扫码时默认进扫码视图：短信发码受平台限制（滑块拦截），
      // 扫码才是可靠主路径；短信表单收进扫码页底部的次要入口。
      if (config.qrLogin) _enterQrMode();
    } catch (failure) {
      if (mounted) setState(() => _loadError = '$failure');
    }
  }

  /// 收集表单载荷：必填项为空时标错并聚焦，返回 null 表示不提交。
  Map<String, Object?>? _collectPayload() {
    final payload = <String, Object?>{};
    for (var i = 0; i < _fields.length; i++) {
      final field = _fields[i];
      final raw = _controllers[i].text;
      final value = field.obscure ? raw : raw.trim();
      if (field.required && value.isEmpty) {
        setState(() => _error = '请输入${field.label}');
        _focusNodes[i].requestFocus();
        return null;
      }
      payload[field.key] = value;
    }
    return payload;
  }

  void _next() {
    final config = _config;
    if (config == null || _busy) return;
    final payload = _collectPayload();
    if (payload == null) return;
    if (config.usesSliderCaptcha) {
      // 滑块源先进「验证中」视图：自动求解成功直接关弹窗，失败落回手动拖动。
      setState(() {
        _verifying = true;
        _error = null;
        _captcha = null;
      });
      _autoSolve(payload, 1);
      return;
    }
    _submit(payload);
  }

  /// 自动过滑块：取码 → 求解轨迹 → 提交；验证码类失败自动换码重试。
  Future<void> _autoSolve(Map<String, Object?> payload, int attempt) async {
    if (!mounted) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final captcha = await widget.repository.sourceAccountCaptcha(
        widget.source,
      );
      if (!mounted) return;
      setState(() => _captcha = captcha);
      final track = await solveSliderCaptcha(captcha);
      if (!mounted) return;
      final body = Map<String, Object?>.from(payload);
      body['captchaId'] = captcha.id;
      body['track'] = track.toJson();
      final account = await widget.repository.sourceAccountLogin(
        widget.source,
        body,
      );
      if (mounted) Navigator.pop(context, account);
    } catch (failure) {
      if (!mounted) return;
      final message = '$failure';
      final retryable = message.contains('安全验证') || message.contains('验证码');
      if (retryable && attempt < _autoSolveAttempts) {
        await _autoSolve(payload, attempt + 1);
        return;
      }
      setState(() {
        _busy = false;
        _error = message;
        if (!retryable) _verifying = false;
      });
      if (retryable) await _reloadCaptcha();
    }
  }

  /// 换一张验证码：代际计数防止过期响应覆盖新状态。
  Future<void> _reloadCaptcha({bool clearError = false}) async {
    final generation = ++_captchaGeneration;
    setState(() {
      _reloading = true;
      _captcha = null;
      if (clearError) _error = null;
    });
    try {
      final captcha = await widget.repository.sourceAccountCaptcha(
        widget.source,
      );
      if (mounted && _verifying && generation == _captchaGeneration) {
        setState(() {
          _captcha = captcha;
          _reloading = false;
        });
      }
    } catch (failure) {
      if (mounted && _verifying && generation == _captchaGeneration) {
        setState(() {
          _reloading = false;
          _error = '$failure';
        });
      }
    }
  }

  /// 手动拖动完成：把轨迹并进表单载荷提交。
  Future<void> _submitSlider(SliderCaptchaTrack track) async {
    final captcha = _captcha;
    if (captcha == null || _busy) return;
    final payload = _collectPayload();
    if (payload == null) {
      setState(() => _verifying = false);
      return;
    }
    payload['captchaId'] = captcha.id;
    payload['track'] = track.toJson();
    await _submit(payload, fromCaptcha: true);
  }

  Future<void> _submit(
    Map<String, Object?> payload, {
    bool fromCaptcha = false,
  }) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final account = await widget.repository.sourceAccountLogin(
        widget.source,
        payload,
      );
      if (mounted) Navigator.pop(context, account);
    } catch (failure) {
      if (!mounted) return;
      final message = _describeAccountError(failure);
      final captchaFailure =
          message.contains('安全验证') || message.contains('验证码');
      setState(() {
        _busy = false;
        _error = message;
        if (fromCaptcha && !captchaFailure) _verifying = false;
      });
      if (_verifying) await _reloadCaptcha();
    }
  }

  /// 跳浏览器注册：打不开时把链接复制到剪贴板兜底。
  Future<void> _register(String url) async {
    final opened = await launchUrl(
      Uri.parse(url),
      mode: LaunchMode.externalApplication,
    ).catchError((_) => false);
    if (opened) return;
    await Clipboard.setData(ClipboardData(text: url));
    if (mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(const SnackBar(content: Text('无法打开浏览器，链接已复制')));
    }
  }

  /// 验证码输入框尾部的发送按钮：倒计时中显示剩余秒数并禁用。
  Widget _smsSendButton() {
    final counting = _smsCountdown > 0;
    return TextButton(
      onPressed:
          _busy || _smsSending || counting ? null : () => _sendSmsCode(),
      child: Text(
        _smsSending
            ? '发送中'
            : counting
            ? (_smsCountdown >= 60
                  ? '${(_smsCountdown / 60).ceil()} 分钟'
                  : '$_smsCountdown s')
            : '发送验证码',
        style: Theme.of(context).textTheme.labelSmall,
      ),
    );
  }

  /// 发送短信验证码：手机号取表单里 key 为 number 的字段，成功后按模块
  /// 回执的 retryAfter 起倒计时（缺省 60 秒）。
  Future<void> _sendSmsCode() async {
    if (_smsSending || _smsCountdown > 0 || _busy) return;
    var numberIndex = -1;
    for (var i = 0; i < _fields.length; i++) {
      if (_fields[i].key == 'number') {
        numberIndex = i;
        break;
      }
    }
    final number = numberIndex >= 0 ? _controllers[numberIndex].text.trim() : '';
    if (number.isEmpty) {
      setState(() => _error = '请先输入手机号');
      if (numberIndex >= 0) _focusNodes[numberIndex].requestFocus();
      return;
    }
    setState(() {
      _smsSending = true;
      _error = null;
    });
    try {
      final result = await widget.repository.sourceAccountSmsCode(
        widget.source,
        {'number': number},
      );
      if (!mounted) return;
      final retryAfter = result['retryAfter'];
      final seconds =
          retryAfter is num && retryAfter > 0 ? retryAfter.toInt() : 60;
      setState(() {
        _smsSending = false;
        _smsCountdown = seconds;
      });
      _smsTimer?.cancel();
      _smsTimer = Timer.periodic(const Duration(seconds: 1), (timer) {
        if (!mounted) {
          timer.cancel();
          return;
        }
        if (_smsCountdown <= 1) {
          timer.cancel();
          setState(() => _smsCountdown = 0);
        } else {
          setState(() => _smsCountdown--);
        }
      });
    } catch (failure) {
      if (!mounted) return;
      setState(() {
        _smsSending = false;
        _error = _describeAccountError(failure);
      });
    }
  }

  /// 进入扫码登录：申请会话、渲染二维码并起轮询（2 秒一次）。
  /// [auto] 为 true 表示过期自动续码：保留提示语，不重置连续换码计数。
  Future<void> _enterQrMode({bool auto = false}) async {
    if (_qrLoading) return;
    _qrPollTimer?.cancel();
    setState(() {
      _qrMode = true;
      _qrLoading = true;
      _qrWaiting = false;
      _qrPolling = false;
      _qrToken = null;
      _qrUrl = null;
      _qrExpiresAt = null;
      _error = null;
      _qrNotice = null;
      if (!auto) _qrAutoRefreshes = 0;
    });
    try {
      final result = await widget.repository.sourceAccountQr(widget.source);
      if (!mounted) return;
      final token = (result['token'] as String? ?? '').trim();
      final qrUrl = (result['qrUrl'] as String? ?? '').trim();
      if (token.isEmpty || qrUrl.isEmpty) {
        throw AppFailure('官方未返回扫码会话');
      }
      final expiresAt = result['expiresAt'];
      setState(() {
        _qrLoading = false;
        _qrToken = token;
        _qrUrl = qrUrl;
        _qrExpiresAt = expiresAt is num && expiresAt > 0
            ? DateTime.fromMillisecondsSinceEpoch(expiresAt.toInt() * 1000)
            : null;
        if (auto) _qrNotice = '二维码已更新，请重新扫码';
      });
      _qrPollTimer = Timer.periodic(const Duration(seconds: 2), (timer) {
        if (!mounted) {
          timer.cancel();
          return;
        }
        _pollQrOnce(timer);
      });
    } catch (failure) {
      if (!mounted) return;
      setState(() {
        _qrLoading = false;
        _error = '$failure';
      });
    }
  }

  /// 退出扫码视图：停轮询，回短信表单。
  void _exitQrMode() {
    _qrPollTimer?.cancel();
    setState(() {
      _qrMode = false;
      _qrWaiting = false;
      _qrToken = null;
      _qrUrl = null;
      _qrExpiresAt = null;
      _error = null;
    });
  }

  /// 轮询一次扫码结果：确认成功关弹窗回账号快照；单次失败静默等下一轮。
  Future<void> _pollQrOnce(Timer timer) async {
    final token = _qrToken;
    if (token == null || _qrLoading || _qrPolling) return;
    if (_qrExpiresAt != null && DateTime.now().isAfter(_qrExpiresAt!)) {
      timer.cancel();
      // 过期自动换新码：正常使用每分钟最多一次；连续换到上限仍失败，
      // 说明官方会话异常，转手动刷新并如实提示。
      if (_qrAutoRefreshes >= _qrAutoRefreshLimit) {
        setState(() => _error = '二维码已过期，请点「刷新二维码」重试');
        return;
      }
      _qrAutoRefreshes++;
      await _enterQrMode(auto: true);
      return;
    }
    _qrPolling = true;
    try {
      final result = await widget.repository.sourceAccountPoll(
        widget.source,
        {'token': token},
      );
      if (!mounted) {
        timer.cancel();
        return;
      }
      if (result is Map && result['loggedIn'] == true) {
        timer.cancel();
        if (mounted) {
          Navigator.pop(
            context,
            SourceAccount.fromJson(Map<String, dynamic>.from(result)),
          );
        }
        return;
      }
      final status = result is Map ? (result['status'] ?? '').toString() : '';
      setState(() {
        _qrWaiting = status == 'waiting';
        // 已确认但没拿到会话：模块端还在补取（跟跳转回执），如实提示，
        // 不再静默等下一轮——用户侧此前表现为「扫码后一直没反应」。
        if (status == 'confirmed') {
          _qrNotice = '已确认，正在获取登录会话…';
        }
      });
    } catch (_) {
      // 网络抖动不中断轮询，下一轮重试；过期由时间判断兜底。
    } finally {
      _qrPolling = false;
    }
  }

  Widget _loadingBody() {
    if (_loadError case final error?) {
      return Text(
        error,
        style: TextStyle(color: Theme.of(context).colorScheme.error),
      );
    }
    return const SizedBox(
      height: 120,
      child: Center(child: CircularProgressIndicator()),
    );
  }

  /// 扫码登录视图：二维码 + 状态提示；过期或失败可刷新。
  Widget _qrBody() {
    final colors = Theme.of(context).colorScheme;
    final qrUrl = _qrUrl;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_qrLoading)
          const SizedBox(
            height: 200,
            child: Center(child: CircularProgressIndicator()),
          )
        else if (qrUrl != null)
          Center(
            child: Container(
              padding: const EdgeInsets.all(8),
              decoration: BoxDecoration(
                color: Colors.white,
                borderRadius: BorderRadius.circular(8),
              ),
              child: QrImageView(
                data: qrUrl,
                version: QrVersions.auto,
                size: 184,
              ),
            ),
          ),
        const SizedBox(height: 12),
        Text(
          _qrWaiting ? '已扫码，请在手机上确认登录' : '打开番茄小说或红果 App 扫一扫',
          textAlign: TextAlign.center,
          style: Theme.of(
            context,
          ).textTheme.bodySmall?.copyWith(color: colors.onSurfaceVariant),
        ),
        if (_qrNotice case final notice?) ...[
          const SizedBox(height: 4),
          Text(
            notice,
            textAlign: TextAlign.center,
            style: Theme.of(
              context,
            ).textTheme.bodySmall?.copyWith(color: colors.onSurfaceVariant),
          ),
        ],
        if (_error case final error?) ...[
          const SizedBox(height: 8),
          Text(error, style: TextStyle(color: colors.error)),
        ],
        // 短信登录降级为次要入口：平台滑块拦截解除前发码不可用。
        Align(
          alignment: Alignment.centerLeft,
          child: TextButton(
            onPressed: _qrLoading ? null : _exitQrMode,
            child: const Text('用短信验证码登录'),
          ),
        ),
      ],
    );
  }

  Widget _form(SourceAccount config) {
    final colors = Theme.of(context).colorScheme;
    final registerUrl = validAccountRegisterUrl(config.registerUrl)
        ? config.registerUrl
        : '';
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (config.hint.isNotEmpty) ...[
          Text(
            config.hint,
            style: Theme.of(
              context,
            ).textTheme.bodySmall?.copyWith(color: colors.onSurfaceVariant),
          ),
          const SizedBox(height: 12),
        ],
        for (var i = 0; i < _fields.length; i++) ...[
          TextFormField(
            key: ValueKey('source-account-field-${_fields[i].key}'),
            controller: _controllers[i],
            focusNode: _focusNodes[i],
            autofocus: i == 0,
            enabled: !_busy,
            obscureText: _fields[i].obscure,
            keyboardType: _fields[i].multiline
                ? TextInputType.multiline
                : _fields[i].url
                ? TextInputType.url
                : _fields[i].isSmsCode
                ? TextInputType.number
                : null,
            enableSuggestions:
                !_fields[i].obscure && !_fields[i].url && !_fields[i].isSmsCode,
            autocorrect:
                !_fields[i].obscure && !_fields[i].url && !_fields[i].isSmsCode,
            maxLines: _fields[i].multiline ? 4 : 1,
            maxLength: _fields[i].effectiveMaxLength,
            onFieldSubmitted: _fields[i].multiline
                ? null
                : (_) {
                    if (i + 1 < _focusNodes.length) {
                      _focusNodes[i + 1].requestFocus();
                    } else {
                      _next();
                    }
                  },
            decoration: InputDecoration(
              labelText: _fields[i].label,
              hintText: _fields[i].hint.isEmpty ? null : _fields[i].hint,
              counterText: '',
              suffixIcon: _fields[i].isSmsCode ? _smsSendButton() : null,
            ),
          ),
          const SizedBox(height: 12),
        ],
        if (_error case final error?)
          Text(error, style: TextStyle(color: colors.error)),
        if (config.qrLogin)
          Align(
            alignment: Alignment.centerLeft,
            child: TextButton(
              onPressed: _busy ? null : () => _enterQrMode(),
              child: const Text('用 App 扫码登录'),
            ),
          ),
        if (registerUrl.isNotEmpty)
          Align(
            alignment: Alignment.centerLeft,
            child: TextButton(
              onPressed: _busy ? null : () => _register(registerUrl),
              child: const Text('没有账号？在浏览器中注册'),
            ),
          ),
      ],
    );
  }

  Widget _verification() {
    final captcha = _captcha;
    final error = _error;
    final television = AppLayout.isTelevision(context);
    if (_busy) {
      return Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Text('正在完成安全验证'),
          const SizedBox(height: 12),
          const SizedBox(
            height: 180,
            child: Center(child: CircularProgressIndicator()),
          ),
        ],
      );
    }
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          television
              ? '按左右方向键移动拼图块，对齐后按确定键'
              : '拖动下方滑块，让拼图块与缺口重合',
        ),
        const SizedBox(height: 12),
        if (_reloading || (captcha == null && error == null))
          const SizedBox(
            height: 180,
            child: Center(child: CircularProgressIndicator()),
          )
        else if (captcha != null)
          _SliderCaptcha(
            key: ValueKey(captcha.id),
            captcha: captcha,
            enabled: !_busy && !_reloading,
            onTrack: _submitSlider,
          ),
        if (error != null)
          Text(
            error,
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final config = _config;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          width: 352,
          child: SingleChildScrollView(
            child: config == null
                ? _loadingBody()
                : _verifying
                ? _verification()
                : _qrMode
                ? _qrBody()
                : _form(config),
          ),
        ),
        const SizedBox(height: 12),
        Row(
          mainAxisAlignment: MainAxisAlignment.end,
          children: [
            TextButton(
              onPressed: _busy
                  ? null
                  : _qrMode
                  ? _exitQrMode
                  : _verifying
                  ? () {
                      ++_captchaGeneration;
                      setState(() {
                        _verifying = false;
                        _reloading = false;
                        _error = null;
                      });
                    }
                  : () => Navigator.pop(context),
              child: Text(
                _qrMode ? '返回' : (_verifying ? '返回' : '取消'),
              ),
            ),
            if (config == null && _loadError != null)
              FilledButton(onPressed: _loadConfig, child: const Text('重试'))
            else if (_qrMode)
              TextButton(
                onPressed: _qrLoading ? null : () => _enterQrMode(),
                child: const Text('刷新二维码'),
              )
            else if (_verifying)
              TextButton(
                onPressed: _busy || _reloading
                    ? null
                    : () => _reloadCaptcha(clearError: true),
                child: const Text('换一张'),
              )
            else if (config != null)
              FilledButton(
                onPressed: _busy ? null : _next,
                child: Text(config.usesSliderCaptcha ? '下一步' : '登录'),
              ),
          ],
        ),
      ],
    );
  }
}

/// 手动滑块拼图：拖动下方滑块让拼图块对准缺口；TV 端用方向键移动、
/// 确认键提交。轨迹按 down/move/up 采样，键名对齐上游滑块服务端协议。
class _SliderCaptcha extends StatefulWidget {
  const _SliderCaptcha({
    super.key,
    required this.captcha,
    required this.enabled,
    required this.onTrack,
  });

  final SliderCaptcha captcha;
  final bool enabled;
  final ValueChanged<SliderCaptchaTrack> onTrack;

  @override
  State<_SliderCaptcha> createState() => _SliderCaptchaState();
}

class _SliderCaptchaState extends State<_SliderCaptcha> {
  static const _maxPoints = 4000;
  static const _keyStep = 4.0;
  final _points = <SliderCaptchaPoint>[];
  final _focus = FocusNode();
  Offset? _origin;
  DateTime? _started;
  double _offset = 0;
  bool _keyboard = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && AppLayout.isTelevision(context)) _focus.requestFocus();
    });
  }

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  /// 方向键移动：首次按键当作按下原点，之后按步进累积偏移。
  void _keyMove(double delta, double limit) {
    if (_origin == null) {
      _keyboard = true;
      _points.clear();
      _origin = Offset.zero;
      _started = DateTime.now();
      _record(Offset.zero, 'down', limit);
    } else if (!_keyboard) {
      return;
    }
    final x = (_offset + delta).clamp(0.0, limit);
    setState(() => _record(Offset(x, 0), 'move', limit));
  }

  KeyEventResult _keyEvent(
    KeyEvent event,
    Size background,
    Size template,
    double limit,
  ) {
    if (!widget.enabled || event is KeyUpEvent) {
      return KeyEventResult.ignored;
    }
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.arrowLeft ||
        key == LogicalKeyboardKey.arrowRight) {
      _keyMove(
        key == LogicalKeyboardKey.arrowRight ? _keyStep : -_keyStep,
        limit,
      );
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.enter ||
        key == LogicalKeyboardKey.numpadEnter ||
        key == LogicalKeyboardKey.select ||
        key == LogicalKeyboardKey.space ||
        key == LogicalKeyboardKey.gameButtonA) {
      if (_origin != null && _keyboard) {
        _up(Offset(_offset, 0), background, template, limit);
      }
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  /// 采样一个轨迹点；超过上限后只保留收尾的 up 点，避免轨迹无限膨胀。
  void _record(Offset position, String type, double limit) {
    final origin = _origin!;
    final delta = position - origin;
    final x = delta.dx.clamp(0.0, limit);
    _offset = x;
    if (_points.length < _maxPoints || type == 'up') {
      _points.add(
        SliderCaptchaPoint(
          x.round(),
          delta.dy.round(),
          type,
          DateTime.now().difference(_started!).inMilliseconds,
        ),
      );
    }
  }

  void _down(PointerDownEvent event, double limit) {
    if (!widget.enabled || _origin != null) return;
    _keyboard = false;
    _points.clear();
    _origin = event.position;
    _started = DateTime.now();
    setState(() => _record(event.position, 'down', limit));
  }

  void _move(PointerMoveEvent event, double limit) {
    if (_origin == null || _keyboard) return;
    setState(() => _record(event.position, 'move', limit));
  }

  void _pointerUp(
    PointerUpEvent event,
    Size background,
    Size template,
    double limit,
  ) {
    if (_keyboard) return;
    _up(event.position, background, template, limit);
  }

  void _pointerCancel() {
    if (_origin == null || _keyboard) return;
    setState(() {
      _origin = null;
      _offset = 0;
    });
  }

  /// 抬手提交：位移过小或采样不足视为误触，归零重拖。
  void _up(Offset position, Size background, Size template, double limit) {
    if (_origin == null) return;
    _record(position, 'up', limit);
    final started = _started!;
    _origin = null;
    if (_offset < 2 || _points.length < 2) {
      setState(() => _offset = 0);
      return;
    }
    setState(() {});
    widget.onTrack(
      SliderCaptchaTrack(
        backgroundWidth: background.width.round(),
        backgroundHeight: background.height.round(),
        templateWidth: template.width.round(),
        templateHeight: template.height.round(),
        startTime: started.millisecondsSinceEpoch,
        stopTime: DateTime.now().millisecondsSinceEpoch,
        points: List.of(_points),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final captcha = widget.captcha;
      final width = math.min(300.0, constraints.maxWidth).floorToDouble();
      final scale = width / captcha.backgroundWidth;
      final background = Size(width, captcha.backgroundHeight * scale);
      final template = Size(
        captcha.templateWidth * scale,
        captcha.templateHeight * scale,
      );
      final limit = width - template.width;
      final colors = Theme.of(context).colorScheme;
      return Focus(
        focusNode: _focus,
        onKeyEvent: (_, event) =>
            _keyEvent(event, background, template, limit),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            ClipRRect(
              borderRadius: BorderRadius.circular(8),
              child: SizedBox.fromSize(
                size: background,
                child: Stack(
                  children: [
                    Positioned.fill(
                      child: Image.memory(
                        captcha.background,
                        fit: BoxFit.fill,
                        gaplessPlayback: true,
                      ),
                    ),
                    Positioned(
                      left: _offset,
                      top: 0,
                      width: template.width,
                      height: template.height,
                      child: Image.memory(
                        captcha.template,
                        fit: BoxFit.fill,
                        gaplessPlayback: true,
                      ),
                    ),
                    if (!widget.enabled)
                      const Positioned.fill(
                        child: ColoredBox(
                          color: Color(0x66000000),
                          child: Center(child: CircularProgressIndicator()),
                        ),
                      ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: 12),
            SizedBox(
              width: width,
              height: 44,
              child: Stack(
                children: [
                  Positioned.fill(
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        color: colors.surfaceContainerHighest,
                        borderRadius: BorderRadius.circular(22),
                      ),
                    ),
                  ),
                  Positioned(
                    left: 0,
                    top: 0,
                    bottom: 0,
                    width: _offset + template.width,
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        color: colors.primaryContainer,
                        borderRadius: BorderRadius.circular(22),
                      ),
                    ),
                  ),
                  Positioned(
                    left: _offset,
                    top: 0,
                    bottom: 0,
                    width: template.width,
                    child: Listener(
                      behavior: HitTestBehavior.opaque,
                      onPointerDown: (event) => _down(event, limit),
                      onPointerMove: (event) => _move(event, limit),
                      onPointerUp: (event) =>
                          _pointerUp(event, background, template, limit),
                      onPointerCancel: (_) => _pointerCancel(),
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          color: widget.enabled
                              ? colors.primary
                              : colors.onSurface.withValues(alpha: 0.38),
                          borderRadius: BorderRadius.circular(22),
                        ),
                        child: Icon(
                          Icons.arrow_forward_rounded,
                          color: colors.onPrimary,
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      );
    },
  );
}
