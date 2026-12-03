import 'dart:convert';

import 'package:duanju_app/core_bridge.dart';
import 'package:duanju_app/module_update_reminder.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// 假的原生仓库：注入在线索引条目与拉取失败标记，验证「索引为空/抛错」
/// 时静默不弹窗；正常用例的数据走触发器的 debug 注入参数。
class _FakeNativeRepo extends NativeRepository {
  _FakeNativeRepo({this.storeEntries, this.storeThrows = false});

  final List<Map<String, dynamic>>? storeEntries;
  final bool storeThrows;
  int jsModuleInfosCalls = 0;
  int jsModuleStoreCalls = 0;

  @override
  Future<List<Map<String, dynamic>>> jsModuleInfos() async {
    jsModuleInfosCalls++;
    return const [];
  }

  @override
  Future<List<Map<String, dynamic>>> jsModuleStore() async {
    jsModuleStoreCalls++;
    if (storeThrows) {
      throw StateError('索引拉取失败');
    }
    return storeEntries ?? const [];
  }
}

/// 挂一个延迟归零的提醒触发器：注入数据走触发器的 debug 参数（无注入时
/// FLUTTER_TEST 直通），再推进时钟让核对链路与弹窗动画跑完。
Future<void> _pumpTrigger(
  WidgetTester tester,
  _FakeNativeRepo repo, {
  List<Map<String, dynamic>>? debugInfos,
  List<Map<String, dynamic>>? debugStore,
}) async {
  // 先卸载旧树再挂新触发器：pumpWidget 对同型组件复用元素树，
  // 不卸载的话第二次挂载不会重跑 initState、核对不会触发。
  await tester.pumpWidget(const SizedBox.shrink());
  await tester.pumpWidget(
    MaterialApp(
      home: ModuleUpdateReminderTrigger(
        repository: repo,
        debugInfos: debugInfos,
        debugStore: debugStore,
        debugStartupDelay: Duration.zero,
        child: const Scaffold(body: Text('首页')),
      ),
    ),
  );
  // 推进时钟触发零延迟定时器（pump 不带时长不走 fake 时钟），
  // 再泵帧让核对链路与弹窗动画跑完。
  await tester.pump(const Duration(milliseconds: 10));
  await tester.pumpAndSettle();
}

void main() {
  setUp(() {
    SharedPreferences.setMockInitialValues({});
  });

  testWidgets('有更新且未提醒过：弹窗出现，含模块名与版本变化', (tester) async {
    final repo = _FakeNativeRepo();
    await _pumpTrigger(
      tester,
      repo,
      debugInfos: const [
        {'id': 'dongpiandi', 'name': '懂片帝', 'version': '1.6.8'},
      ],
      debugStore: const [
        {
          'id': 'dongpiandi',
          'name': '懂片帝',
          'version': '1.6.9',
          'tag': 'v2.0.163',
        },
      ],
    );

    expect(find.text('模块有更新'), findsOneWidget);
    // 单模块文案是整句「懂片帝 有新版本可以更新。」，用包含匹配。
    expect(find.textContaining('懂片帝'), findsWidgets);
    expect(find.text('懂片帝：1.6.8 → 1.6.9'), findsOneWidget);
  });

  testWidgets('「下次再说」：弹窗关闭并记录 tag，同 tag 再次触发不弹', (tester) async {
    final infos = const [
      {'id': 'dongpiandi', 'name': '懂片帝', 'version': '1.6.8'},
    ];
    final store = const [
      {
        'id': 'dongpiandi',
        'name': '懂片帝',
        'version': '1.6.9',
        'tag': 'v2.0.163',
      },
    ];
    await _pumpTrigger(
      tester,
      _FakeNativeRepo(),
      debugInfos: infos,
      debugStore: store,
    );

    await tester.tap(find.text('下次再说'));
    await tester.pumpAndSettle();
    expect(find.text('模块有更新'), findsNothing);

    // 无论选哪个按钮都记录本轮 tag：落盘为 {模块id: 商店tag}。
    final prefs = await SharedPreferences.getInstance();
    final reminded =
        jsonDecode(prefs.getString(moduleUpdateRemindedPrefsKey)!)
            as Map<String, dynamic>;
    expect(reminded['dongpiandi'], 'v2.0.163');

    // 同 tag 再触发（下次启动）不再弹窗。
    await _pumpTrigger(
      tester,
      _FakeNativeRepo(),
      debugInfos: infos,
      debugStore: store,
    );
    expect(find.text('模块有更新'), findsNothing);
  });

  testWidgets('商店发了新 tag：提醒过的模块会再弹一次', (tester) async {
    final infos = const [
      {'id': 'dongpiandi', 'name': '懂片帝', 'version': '1.6.8'},
    ];
    await _pumpTrigger(
      tester,
      _FakeNativeRepo(),
      debugInfos: infos,
      debugStore: const [
        {
          'id': 'dongpiandi',
          'name': '懂片帝',
          'version': '1.6.9',
          'tag': 'v2.0.163',
        },
      ],
    );
    await tester.tap(find.text('去更新'));
    await tester.pumpAndSettle();
    // 「去更新」跳模块页手动更新。
    expect(find.text('模块有更新'), findsNothing);

    // 商店发新 tag（版本也升了）后再次启动：重新提醒。
    await _pumpTrigger(
      tester,
      _FakeNativeRepo(),
      debugInfos: infos,
      debugStore: const [
        {
          'id': 'dongpiandi',
          'name': '懂片帝',
          'version': '1.7.0',
          'tag': 'v2.0.170',
        },
      ],
    );
    expect(find.text('模块有更新'), findsOneWidget);
    expect(find.text('懂片帝：1.6.8 → 1.7.0'), findsOneWidget);
  });

  testWidgets('无更新（已装与索引同版本）：不弹窗', (tester) async {
    await _pumpTrigger(
      tester,
      _FakeNativeRepo(),
      debugInfos: const [
        {'id': 'dongpiandi', 'name': '懂片帝', 'version': '1.6.9'},
      ],
      debugStore: const [
        {
          'id': 'dongpiandi',
          'name': '懂片帝',
          'version': '1.6.9',
          'tag': 'v2.0.163',
        },
      ],
    );
    expect(find.text('模块有更新'), findsNothing);
  });

  testWidgets('索引为空或拉取失败：静默不弹窗', (tester) async {
    // 索引为空（在线仓库没配或还没同步）：走桥接取到空列表。
    await _pumpTrigger(
      tester,
      _FakeNativeRepo(storeEntries: const []),
      debugInfos: const [
        {'id': 'dongpiandi', 'name': '懂片帝', 'version': '1.6.8'},
      ],
    );
    expect(find.text('模块有更新'), findsNothing);

    // 索引拉取抛错（网络异常等）：桥接异常被吞掉，静默不弹。
    await _pumpTrigger(
      tester,
      _FakeNativeRepo(storeThrows: true),
      debugInfos: const [
        {'id': 'dongpiandi', 'name': '懂片帝', 'version': '1.6.8'},
      ],
    );
    expect(find.text('模块有更新'), findsNothing);
  });
}
