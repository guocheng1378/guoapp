import 'package:duanju_app/core_bridge.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/slider_captcha_solver.dart';
import 'package:duanju_app/source_account.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  test(
    'generic source account defaults to identifier and password without captcha',
    () {
      final account = SourceAccount.fromJson({'loggedIn': false, 'name': ''});
      expect(account.loggedIn, isFalse);
      expect(account.usesSliderCaptcha, isFalse);
      expect(account.registerUrl, isEmpty);
      expect(account.fields, isEmpty);
      final fields = account.effectiveFields;
      expect(fields.map((f) => f.key), ['identifier', 'password']);
      expect(fields[0].obscure, isFalse);
      expect(fields[1].obscure, isTrue);
      expect(fields.every((f) => f.required), isTrue);
    },
  );

  test('parses custom fields, hint, registerUrl and slider captcha', () {
    final account = SourceAccount.fromJson({
      'loggedIn': true,
      'name': 'alice',
      'hint': '请输入站点地址和凭证',
      'registerUrl': 'https://example.com/register',
      'captcha': 'slider',
      'fields': [
        {
          'key': 'server',
          'label': '服务器地址',
          'type': 'url',
          'hint': 'https://example.com',
        },
        {
          'name': 'token',
          'label': '访问令牌',
          'type': 'multiline',
          'required': false,
          'maxLength': 2048,
        },
        {'key': '   ', 'label': 'ignored'},
      ],
    });
    expect(account.loggedIn, isTrue);
    expect(account.name, 'alice');
    expect(account.hint, '请输入站点地址和凭证');
    expect(account.registerUrl, 'https://example.com/register');
    expect(validAccountRegisterUrl(account.registerUrl), isTrue);
    expect(account.usesSliderCaptcha, isTrue);
    expect(account.effectiveFields, hasLength(2));
    expect(account.effectiveFields[0].key, 'server');
    expect(account.effectiveFields[0].url, isTrue);
    expect(account.effectiveFields[0].effectiveMaxLength, 128);
    expect(account.effectiveFields[1].key, 'token');
    expect(account.effectiveFields[1].multiline, isTrue);
    expect(account.effectiveFields[1].required, isFalse);
    expect(account.effectiveFields[1].effectiveMaxLength, 2048);
  });

  test(
    'validAccountRegisterUrl accepts only http and https urls with host',
    () {
      expect(validAccountRegisterUrl('https://example.com/signup'), isTrue);
      expect(validAccountRegisterUrl('http://127.0.0.1:8080/reg'), isTrue);
      expect(validAccountRegisterUrl('javascript:alert(1)'), isFalse);
      expect(validAccountRegisterUrl('file:///etc/passwd'), isFalse);
      expect(validAccountRegisterUrl('https://'), isFalse);
      expect(validAccountRegisterUrl(''), isFalse);
    },
  );

  test('slider captcha decodes data-uri images and keeps dimensions', () {
    // 1x1 红色 PNG（base64 内联，对齐模块返回的 data URI 形状）。
    const png =
        'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
    final captcha = SliderCaptcha.fromJson({
      'id': 'captcha-1',
      'backgroundImage': png,
      'templateImage': png,
      'backgroundWidth': 320,
      'backgroundHeight': 160,
      'templateWidth': 60,
      'templateHeight': 160,
    });
    expect(captcha.id, 'captcha-1');
    expect(captcha.background, isNotEmpty);
    expect(captcha.background.first, 0x89); // PNG 魔数开头
    expect(captcha.backgroundWidth, 320);
    expect(captcha.templateHeight, 160);
    // 轨迹键名对齐上游滑块服务端协议。
    final track = SliderCaptchaTrack(
      backgroundWidth: 320,
      backgroundHeight: 160,
      templateWidth: 60,
      templateHeight: 160,
      startTime: 1,
      stopTime: 2,
      points: const [SliderCaptchaPoint(3, 0, 'down', 0)],
    );
    expect(track.toJson(), {
      'bgImageWidth': 320,
      'bgImageHeight': 160,
      'templateImageWidth': 60,
      'templateImageHeight': 160,
      'startTime': 1,
      'stopTime': 2,
      'trackList': [
        {'x': 3, 'y': 0, 'type': 'down', 't': 0},
      ],
    });
  });

  test('account-capable modules register and unregister with module list', () {
    // 模拟 applySourceModules 的登记口径：capabilities 带 account 的模块
    // 记入 SourceSite，重装列表后按最新清单重建。
    SourceSite.registerAccountSources(['member-source']);
    expect(SourceSite.isAccountSource('member-source'), isTrue);
    expect(SourceSite.isAccountSource('hongguo'), isFalse);
    SourceSite.registerAccountSources([]);
    expect(SourceSite.isAccountSource('member-source'), isFalse);
  });

  // 用普通 test 而非 testWidgets：LocalStore 的真实异步在 testWidgets 的
  // FakeAsync 区里永远不会完成，会导致整测超时。
  test('non-admin or locked users cannot touch source accounts', () async {
    SharedPreferences.setMockInitialValues({});
    final store = LocalStore(await SharedPreferences.getInstance());
    await store.saveProfile(
      id: 'default',
      name: '管理员',
      sources: [],
      download: true,
      pin: 'abcdef12',
    );
    await store.saveProfile(name: '访客', sources: ['hongguo'], download: false);
    final visitor = store.profiles.firstWhere((p) => !p.admin);
    await store.switchProfile(visitor.id);
    final repository = NativeRepository()..access = store;
    for (final request in [
      () => repository.sourceAccountCaptcha('hongguo'),
      () => repository.sourceAccountLogin('hongguo', {'identifier': 'u'}),
      () => repository.sourceAccountLogout('hongguo'),
      () => repository.ensureGuestSourceAccount('hongguo'),
    ]) {
      await expectLater(
        request(),
        throwsA(
          isA<AppFailure>().having(
            (failure) => failure.message,
            'message',
            '仅管理员可登录或退出站源账号',
          ),
        ),
      );
    }
    store.dispose();
  });
}
