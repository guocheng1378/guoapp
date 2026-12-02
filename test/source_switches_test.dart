import 'package:duanju_app/app_build.dart';
import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  // 真果·鉴已改为 JS 模块分发（内置核心只剩红果）：测试环境模拟「模块
  // 已安装」，保持「默认启用红果 + 真果·鉴」的产品语义可考察。
  SourceSite.registerModuleSites([SourceSite.dongpiandi]);
  tearDownAll(() => SourceSite.registerModuleSites(const []));

  test('bulk source switches open every permitted source in one commit',
      () async {
    SharedPreferences.setMockInitialValues({});
    final store = LocalStore(await SharedPreferences.getInstance());
    addTearDown(store.dispose);
    final ids = [for (final site in SourceSite.values) site.id];
    // 默认只启用红果 + 真果·鉴（真果·鉴由模块提供，上方已模拟安装），
    // 两个变体默认可见数均为 2。
    expect(store.sources.length, 2);

    await store.setSourceSwitches({
      for (final id in ids) id: true,
      'ghost-source': true,
    });
    expect(store.sources.length, ids.length);
    expect(store.sourceEnabled('hongguo'), isTrue);
    // 当前版本不存在的站源不会写入开关表。
    expect(
      store.preferences.getString('sourceSwitches'),
      isNot(contains('ghost-source')),
    );

    await store.setSourceSwitches({for (final id in ids) id: false});
    expect(store.sources, isEmpty);
    expect(store.sourceEnabled('hongguo'), isFalse);
  });
}
