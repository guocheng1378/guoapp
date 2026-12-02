import 'dart:convert';
import 'dart:io';

import 'package:cryptography/cryptography.dart';
import 'package:duanju_app/activation/license.dart';
import 'package:duanju_app/activation/license_codec.dart';
import 'package:duanju_app/activation/online_activation.dart';
import 'package:duanju_app/activation/remote_activation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

const _device = 'ABCDE23456';

Future<(Ed25519, SimpleKeyPair, String)> _testKey() async {
  final algo = Ed25519();
  final pair = await algo.newKeyPairFromSeed(List<int>.filled(32, 7));
  final pub = await pair.extractPublicKey();
  return (algo, pair, base64Encode(pub.bytes));
}

/// 用测试私钥签出 V2 授权码（末段为签发日期 YYYYMMDD）。
Future<String> _signCodeV2(
  Ed25519 algo,
  SimpleKeyPair pair,
  String device,
  int days,
  String issueDate,
) async {
  final payload = LicenseCodec.buildPayloadV2(device, days, issueDate);
  final sig = await algo.sign(payload, keyPair: pair);
  return LicenseCodec.base32Encode([...payload, ...sig.bytes]);
}

/// 起一个本地假服务端：按 [handler] 响应，返回基址供 debugApiBase 注入。
Future<(HttpServer, String)> _fakeServer(
  Future<void> Function(HttpRequest request) handler,
) async {
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  server.listen((request) async {
    await handler(request);
    await request.response.close();
  });
  return (server, 'http://127.0.0.1:${server.port}');
}

void main() {
  // 注意：不要初始化 TestWidgetsFlutterBinding——它会全局拦截 HttpClient
  // （所有请求一律 400）。本文件只测纯 Dart 的网络与 prefs 逻辑，
  // SharedPreferences.setMockInitialValues 走平台接口 mock，无需绑定。
  tearDown(() {
    // 注入是全局的，每个用例后还原，避免污染其他测试文件。
    debugApiBase = 'https://guocheng1378.dpdns.org';
    debugVerifier = null;
  });

  group('registerOnlineActivation（新版激活记账协议）', () {
    test('上报设备原始码 + code 原文 + days，成功返回 true', () async {
      SharedPreferences.setMockInitialValues({});
      Map<String, Object?>? body;
      final (server, base) = await _fakeServer((request) async {
        body =
            jsonDecode(await utf8.decoder.bind(request).join())
                as Map<String, Object?>;
        request.response.headers.contentType = ContentType.json;
        request.response.write(jsonEncode({'ok': true, 'created': true}));
      });
      debugApiBase = base;
      final record = ActivationRecord(
        code: 'ABCD-EFGH-JKLM',
        device: _device,
        durationDays: 30,
        activatedAtMs: 1000,
        expiresAtMs: 2000,
      );
      final ok = await registerOnlineActivation(record);
      expect(ok, isTrue);
      // 设备码用 10 位原始码（账本主键），不再转 ZGJ- 展示格式。
      expect(body?['device'], _device);
      // 线上服务端按授权码原文验签入账（纯摘要会被 code_required 拒绝）；
      // record.code 已是 normalize 后规范形，原文经 HTTPS 传输。
      expect(body?['code'], 'ABCDEFGHJKLM');
      expect(body?['days'], 30);
      await server.close();
    });

    test('V2 码带 issue_date（签发日期 YYYYMMDD），V1/验签失败省略', () async {
      SharedPreferences.setMockInitialValues({});
      final (algo, pair, pubB64) = await _testKey();
      final code = await _signCodeV2(algo, pair, _device, 30, '20261101');
      final bodies = <Map<String, Object?>?>[];
      final (server, base) = await _fakeServer((request) async {
        bodies.add(
          jsonDecode(await utf8.decoder.bind(request).join())
              as Map<String, Object?>,
        );
        request.response.headers.contentType = ContentType.json;
        request.response.write(jsonEncode({'ok': true}));
      });
      debugApiBase = base;

      // 注入测试验签器：能取到码内签发日期 → 上报 issue_date。
      debugVerifier = LicenseVerifier(publicKeyB64: pubB64);
      await registerOnlineActivation(
        ActivationRecord(
          code: code,
          device: _device,
          durationDays: 30,
          activatedAtMs: 1000,
          expiresAtMs: 2000,
        ),
      );
      expect(bodies.last?['issue_date'], '20261101');

      // 不注入（生产公钥验不了测试码）→ 省略 issue_date，上报照常成功。
      debugVerifier = null;
      await registerOnlineActivation(
        ActivationRecord(
          code: code,
          device: _device,
          durationDays: 30,
          activatedAtMs: 1000,
          expiresAtMs: 2000,
        ),
      );
      expect(bodies.last?.containsKey('issue_date'), isFalse);
      await server.close();
    });

    test('被吊销（403）/ 非 ok 响应返回 false，不影响本地激活', () async {
      SharedPreferences.setMockInitialValues({});
      final record = ActivationRecord(
        code: 'ABCDEFGHJKLM',
        device: _device,
        durationDays: 0,
        activatedAtMs: 1000,
        expiresAtMs: 0,
      );

      final (revokedServer, revokedBase) = await _fakeServer((request) async {
        request.response.statusCode = 403;
        request.response.headers.contentType = ContentType.json;
        request.response.write(jsonEncode({'ok': false, 'error': 'revoked'}));
      });
      debugApiBase = revokedBase;
      expect(await registerOnlineActivation(record), isFalse);
      await revokedServer.close();

      final (badServer, badBase) = await _fakeServer((request) async {
        request.response.headers.contentType = ContentType.json;
        request.response.write(jsonEncode({'ok': false}));
      });
      debugApiBase = badBase;
      expect(await registerOnlineActivation(record), isFalse);
      await badServer.close();

      // 服务端不可达：连接被拒，同样静默返回 false。
      debugApiBase = 'http://127.0.0.1:1';
      expect(await registerOnlineActivation(record), isFalse);
    });
  });

  group('checkRemoteActivation（在线吊销检查）', () {
    test('账本状态映射：active/revoked/not_found', () async {
      Future<(HttpServer, String)> serveStatus(
        int status,
        Object payload, {
        int code = 200,
      }) async {
        final (server, base) = await _fakeServer((request) async {
          request.response.statusCode = code;
          request.response.headers.contentType = ContentType.json;
          request.response.write(jsonEncode(payload));
        });
        return (server, base);
      }

      // active：仅记账状态，不等于授权放行。
      final (a, aBase) = await serveStatus(200, {
        'ok': true,
        'status': 'active',
      });
      debugApiBase = aBase;
      expect(
        await checkRemoteActivation(_device),
        RemoteActivationStatus.active,
      );
      await a.close();

      // revoked：服务端已吊销。
      final (r, rBase) = await serveStatus(200, {
        'ok': true,
        'status': 'revoked',
        'revoked_at': 1700000000.0,
        'revoke_note': '',
      });
      debugApiBase = rBase;
      expect(
        await checkRemoteActivation(_device),
        RemoteActivationStatus.revoked,
      );
      await r.close();

      // not_found 走 404：从未上报过 → none。
      final (n, nBase) = await serveStatus(404, {
        'ok': false,
        'status': 'not_found',
        'error': 'not_found',
      }, code: 404);
      debugApiBase = nBase;
      expect(await checkRemoteActivation(_device), RemoteActivationStatus.none);
      await n.close();

      // 非 200 且非 not_found → unreachable。
      final (u, uBase) = await serveStatus(503, {
        'ok': false,
        'error': 'ledger unavailable',
      }, code: 503);
      debugApiBase = uBase;
      expect(
        await checkRemoteActivation(_device),
        RemoteActivationStatus.unreachable,
      );
      await u.close();

      // 服务端不可达 → unreachable。
      debugApiBase = 'http://127.0.0.1:1';
      expect(
        await checkRemoteActivation(_device),
        RemoteActivationStatus.unreachable,
      );
    });
  });
  group('registerOnlineActivation（token + enc_key 签发）', () {
    test('响应带 token/enc_key 时落盘，缺失字段保持无凭证', () async {
      SharedPreferences.setMockInitialValues({});
      final (server, base) = await _fakeServer((request) async {
        request.response.headers.contentType = ContentType.json;
        request.response.write(
          jsonEncode({
            'ok': true,
            'device_token': 'dtok-abc',
            'token': 'tok-abc',
            'enc_key': 'QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWTEyMzQ1Njc=',
          }),
        );
      });
      debugApiBase = base;
      final record = ActivationRecord(
        code: 'ABCDEFGHJKLM',
        device: _device,
        durationDays: 30,
        activatedAtMs: 1000,
        expiresAtMs: 2000,
      );
      expect(await registerOnlineActivation(record), isTrue);
      // 设备凭证、门禁 token 与设备密钥都落盘（后续启动恢复注入用）。
      final stored = await SharedPreferences.getInstance();
      expect(stored.getString('activation.device_token.v1'), 'dtok-abc');
      expect(stored.getString('activation.device_id.v1'), _device);
      expect(stored.getString('activation.gate_token.v1'), 'tok-abc');
      expect(
        stored.getString('activation.device_enc_key.v1'),
        'QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWTEyMzQ1Njc=',
      );
      await server.close();
    });

    test('响应缺 token/enc_key（旧版服务端）不写凭证', () async {
      SharedPreferences.setMockInitialValues({});
      final (server, base) = await _fakeServer((request) async {
        request.response.headers.contentType = ContentType.json;
        request.response.write(jsonEncode({'ok': true}));
      });
      debugApiBase = base;
      final record = ActivationRecord(
        code: 'ABCDEFGHJKLM',
        device: _device,
        durationDays: 30,
        activatedAtMs: 1000,
        expiresAtMs: 2000,
      );
      expect(await registerOnlineActivation(record), isTrue);
      final stored = await SharedPreferences.getInstance();
      expect(stored.containsKey('activation.device_token.v1'), isFalse);
      expect(stored.containsKey('activation.device_id.v1'), isFalse);
      expect(stored.containsKey('activation.gate_token.v1'), isFalse);
      expect(stored.containsKey('activation.device_enc_key.v1'), isFalse);
      await server.close();
    });

    test('storeGateToken(null) 连带清除设备密钥', () async {
      SharedPreferences.setMockInitialValues({
        'flutter.activation.gate_token.v1': 'tok-abc',
        'flutter.activation.device_enc_key.v1':
            'QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWTEyMzQ1Njc=',
        'flutter.activation.device_token.v1': 'dtok-abc',
        'flutter.activation.device_id.v1': _device,
      });
      await storeGateToken(null);
      final stored = await SharedPreferences.getInstance();
      expect(stored.containsKey('activation.gate_token.v1'), isFalse);
      expect(stored.containsKey('activation.device_enc_key.v1'), isFalse);
      expect(stored.containsKey('activation.device_token.v1'), isFalse);
      expect(stored.containsKey('activation.device_id.v1'), isFalse);
    });
  });
}
