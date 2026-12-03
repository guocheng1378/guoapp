import 'models.dart';

/// 站源账号能力（对齐上游 #280 的 SourceAccount 体系）：
/// 模块导出 `account(command, payload)` 函数（或清单声明 account 能力）即
/// 视为支持账号。核心只做透明管道，账号协议由模块自己实现。

/// 报告某站源是否支持账号登录：模块登记时把支持账号的源 id 记进
/// [SourceSite.accountIds]（见 js_module_screen.dart 的 applySourceModules）。
bool sourceAccountAvailable(String source) => SourceSite.isAccountSource(source);

/// 校验注册链接：仅接受 http(s) 绝对地址，交给系统浏览器打开。
bool validAccountRegisterUrl(String raw) {
  final uri = Uri.tryParse(raw.trim());
  return uri != null &&
      (uri.scheme == 'http' || uri.scheme == 'https') &&
      uri.host.isNotEmpty;
}

/// 账号表单的一个输入项。模块在 account('info') 里返回 fields；没给时
/// [SourceAccount.effectiveFields] 回落「用户名 + 密码」两栏默认表单。
class SourceAccountField {
  const SourceAccountField({
    required this.key,
    required this.label,
    this.type = 'text',
    this.required = true,
    this.hint = '',
    this.maxLength,
  });

  factory SourceAccountField.fromJson(Map<String, dynamic> json) {
    final key = (json['key'] as String? ?? json['name'] as String? ?? '')
        .trim();
    final label = (json['label'] as String? ?? '').trim();
    final rawType = (json['type'] as String? ?? 'text').trim().toLowerCase();
    // 类型白名单：认不出的按单行文本处理，避免模块乱标类型炸掉表单。
    // 'smscode'：短信验证码输入框，带「发送验证码」按钮（点按调
    // account('smscode', {number})，number 取表单里 key 为 number 的字段）。
    final type = switch (rawType) {
      'password' || 'url' || 'multiline' || 'smscode' => rawType,
      _ => 'text',
    };
    final maxLength = json['maxLength'];
    return SourceAccountField(
      key: key,
      label: label.isEmpty ? key : label,
      type: type,
      required: json['required'] != false,
      hint: (json['hint'] as String? ?? '').trim(),
      maxLength: maxLength is int && maxLength > 0 ? maxLength : null,
    );
  }

  /// 模块没声明表单时的默认两栏：用户名（identifier）+ 密码（password）。
  /// 键名与游客注册的载荷一致（identifier/password）。
  static List<SourceAccountField> defaults() => const [
    SourceAccountField(key: 'identifier', label: '用户名或邮箱'),
    SourceAccountField(key: 'password', label: '密码', type: 'password'),
  ];

  final String key;
  final String label;
  final String type;
  final bool required;
  final String hint;
  final int? maxLength;

  bool get obscure => type == 'password';
  bool get url => type == 'url';
  bool get multiline => type == 'multiline';
  bool get isSmsCode => type == 'smscode';
  int get effectiveMaxLength => maxLength ?? (multiline ? 4096 : 128);
}

/// 站源账号快照：account('info') 的返回。loggedIn/guest 驱动登录按钮与
/// 游客注册；captcha='slider' 表示登录要过滑块验证码；registerUrl 是
/// 没有账号时跳浏览器注册的入口。
class SourceAccount {
  const SourceAccount({
    this.loggedIn = false,
    this.name = '',
    this.hint = '',
    this.registerUrl = '',
    this.captcha = '',
    this.guest = false,
    this.qrLogin = false,
    this.features = const [],
    this.fields = const [],
  });

  factory SourceAccount.fromJson(Map<String, dynamic> json) {
    final parsedFields = <SourceAccountField>[];
    final rawFields = json['fields'];
    if (rawFields is List) {
      for (final item in rawFields) {
        if (item is Map) {
          final field = SourceAccountField.fromJson(
            Map<String, dynamic>.from(item),
          );
          if (field.key.isNotEmpty) parsedFields.add(field);
        }
      }
    }
    final parsedFeatures = <String>[];
    final rawFeatures = json['features'];
    if (rawFeatures is List) {
      for (final item in rawFeatures) {
        final name = '$item'.trim().toLowerCase();
        if (name.isNotEmpty) parsedFeatures.add(name);
      }
    }
    return SourceAccount(
      loggedIn: json['loggedIn'] == true,
      name: (json['name'] as String? ?? '').trim(),
      hint: (json['hint'] as String? ?? '').trim(),
      registerUrl: (json['registerUrl'] as String? ?? '').trim(),
      captcha: (json['captcha'] as String? ?? '').trim().toLowerCase(),
      guest: json['guest'] == true,
      qrLogin: json['qrLogin'] == true,
      features: List.unmodifiable(parsedFeatures),
      fields: List.unmodifiable(parsedFields),
    );
  }

  final bool loggedIn;
  final String name;
  final String hint;
  final String registerUrl;
  final String captcha;
  final bool guest;
  final List<SourceAccountField> fields;

  /// 模块支持扫码登录（info 返回 qrLogin=true）：登录浮卡提供「扫码登录」
  /// 入口，展示二维码并轮询确认结果。旧版模块缺省该字段按不支持处理。
  final bool qrLogin;

  /// 模块声明的账号数据能力（info 返回 features）：'cloudShelf' 表示登录后
  /// 可看云端追剧列表。旧版模块缺省按无能力处理。
  final List<String> features;

  /// 模块支持云端追剧（登录后可拉官方追剧书架）。
  bool get supportsCloudShelf => features.contains('cloudshelf');

  /// 模块没给表单时回落默认两栏（用户名 + 密码）。
  List<SourceAccountField> get effectiveFields =>
      fields.isEmpty ? SourceAccountField.defaults() : fields;

  /// 登录是否要过滑块验证码（captcha == 'slider'）。
  bool get usesSliderCaptcha => captcha == 'slider';
}
