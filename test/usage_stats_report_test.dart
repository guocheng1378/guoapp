import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'package:duanju_app/core_bridge.dart' show AppRepository;
import 'package:duanju_app/usage_stats.dart';

/// UsageStats 上报链路单测（2026-11-29）：此前请求体多带 code 字段被服务端
/// 拒绝，上报永远失败、pending 只进不出、lastReportAt 从未写入。经
/// debugPost 注入桩验证成功/失败/退避/补报四条路径（flutter_test 劫持
/// HttpClient，真实网络在测试里不可用）。
void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  late List<Map<String, Object>> received;
  late int respondStatus;

  setUp(() {
    received = <Map<String, Object>>[];
    respondStatus = 200;
    SharedPreferences.setMockInitialValues(<String, Object>{});
    UsageStats.enabled = true;
    UsageStats.debugPost = (payload) async {
      received.add(payload);
      return respondStatus == 200;
    };
  });

  tearDown(() {
    UsageStats.debugPost = null;
  });

  test('上报成功：写 lastReportAt、清 pending，请求体只含服务端五字段', () async {
    UsageStats.recordSource('hongguo');
    UsageStats.recordSource('hongguo');
    UsageStats.recordSource('dongpiandi');

    await UsageStats.maybeReport(const StubRepository());

    expect(received, hasLength(1));
    final payload = received.single;
    // 请求体字段：device/version/platform/modules/ts 必有；激活记录为空时
    // code 省略（服务端不校验，带上仅用于按码聚合）。
    expect(
      payload.keys.toSet(),
      {'device', 'version', 'platform', 'modules', 'ts'},
    );
    expect(payload['modules'], {'hongguo': 2, 'dongpiandi': 1});
    // platform 取运行环境（测试机是 linux，真机是 android），只断言非空。
    expect(payload['platform'], isNotEmpty);

    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getInt('usage.stats.lastReportAt.v1'), isNotNull);
    expect(prefs.getString('usage.stats.pending.v1'), isNull);
  });

  test('上报失败：pending 落盘保留，下次成功后合并补报并清空', () async {
    respondStatus = 500;
    UsageStats.recordSource('hongguo');
    await UsageStats.maybeReport(const StubRepository());

    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getInt('usage.stats.lastReportAt.v1'), isNull);
    final pending =
        jsonDecode(prefs.getString('usage.stats.pending.v1')!)
            as Map<String, dynamic>;
    expect(pending['hongguo'], 1);

    // 下一轮成功：积压与新计数合并上报，pending 清空。
    respondStatus = 200;
    UsageStats.recordSource('heitao');
    await UsageStats.maybeReport(const StubRepository());
    expect(received, hasLength(2));
    expect(received.last['modules'], {'hongguo': 1, 'heitao': 1});
    expect(prefs.getString('usage.stats.pending.v1'), isNull);
  });

  test('有积压时退避放宽为 1 小时：未满 12 小时也重试', () async {
    respondStatus = 500;
    UsageStats.recordSource('hongguo');
    await UsageStats.maybeReport(const StubRepository());

    // 模拟 2 小时前上报过：无积压时 12 小时节流挡住，有积压时 1 小时放行。
    final prefs = await SharedPreferences.getInstance();
    final twoHoursAgo = DateTime.now().millisecondsSinceEpoch -
        const Duration(hours: 2).inMilliseconds;
    await prefs.setInt('usage.stats.lastReportAt.v1', twoHoursAgo);

    respondStatus = 200;
    await UsageStats.maybeReport(const StubRepository());
    expect(received, hasLength(2));
  });

  test('切后台：会话无计数但盘上有积压时也补报', () async {
    // 直接预置积压（模拟上次失败落盘），本次会话零计数。
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(
      'usage.stats.pending.v1',
      jsonEncode({'hongguo': 7}),
    );

    await UsageStats.flushOnBackground();

    expect(received, hasLength(1));
    expect(received.single['modules'], {'hongguo': 7});
    expect(prefs.getString('usage.stats.pending.v1'), isNull);
  });

  test('发送期间新产生的计数不丢：留在内存，下次上报合并', () async {
    UsageStats.recordSource('hongguo');
    await UsageStats.maybeReport(const StubRepository());
    expect(received.single['modules'], {'hongguo': 1});

    // 上报后继续计数（模拟发送期间/之后的使用），下次上报带上。
    UsageStats.recordSource('hongguo');
    await UsageStats.flushOnBackground();
    expect(received.last['modules'], {'hongguo': 1});
  });
}

/// maybeReport 的 repository 参数当前未使用（预留），测试传桩即可：
/// AppRepository 是具体类，桩用 noSuchMethod 吞掉全部成员。
class StubRepository implements AppRepository {
  const StubRepository();

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}
