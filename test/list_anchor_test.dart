import 'package:duanju_app/list_anchor.dart';
import 'package:duanju_app/models.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

/// 「位置 + ID 列表」锚定：列表整批替换（下拉刷新/缓存回填）时按 ID
/// 找回正在看的条目，找不到退回相邻条目，绝不跳回第一屏。
/// 参考 HGhubX 的锚定思路，代码自写（见 lib/list_anchor.dart）。
void main() {
  // 固定行高网格：3 列、行高 100 + 行距 10 = 110，与 dramaGridDelegate
  // 的形态一致（SliverGridDelegateWithFixedCrossAxisCount + mainAxisExtent）。
  final gridKey = GlobalKey();
  final controller = ScrollController();
  final harnessKey = GlobalKey<_HarnessState>();

  Drama drama(int id) =>
      Drama(id: 'd$id', source: 'test', title: '剧 $id', category: '合成数据');

  List<Drama> items(int count) => [for (var i = 0; i < count; i++) drama(i)];

  /// 条目卡片（网格子项）顶到视口顶的距离：文字在卡片内居中，
  /// 直接量文字会带上居中偏移，量外层 Center 才是卡片位置。
  double tileTop(WidgetTester tester, String id) =>
      tester
          .getTopLeft(
            find.ancestor(
              of: find.text(id),
              matching: find.byWidgetPredicate((w) => w is Center),
            ).first,
          )
          .dy;

  Widget harness(List<Drama> initial) => Harness(
    key: harnessKey,
    controller: controller,
    gridKey: gridKey,
    initialItems: initial,
  );

  // 生产顺序：setState 替换列表 → restore 注册帧后回调 → 下一帧渲染后
  // 跳转。测试用同一套顺序，保证帧后回调真实触发。
  Future<void> replaceAndRestore(
    WidgetTester tester,
    List<Drama> next,
    CatalogListAnchor? anchor,
  ) async {
    harnessKey.currentState!.replace(next);
    restoreCatalogAnchor(
      anchor: anchor,
      items: next,
      scroll: controller,
      gridKey: gridKey,
    );
    await tester.pump(); // 渲染新列表，帧后回调执行跳转
    await tester.pump();
  }

  testWidgets('深滚动刷新、新列表顶部插入条目：锚定条目回到视口原位', (tester) async {
    final list = items(60);
    await tester.pumpWidget(harness(list));
    await tester.pumpAndSettle();
    // 滚到第 5 行行顶（偏移 550）：视口顶是 d15。
    controller.jumpTo(550);
    await tester.pump();

    final anchor = captureCatalogAnchor(
      items: list,
      scroll: controller,
      gridKey: gridKey,
    );
    expect(anchor, isNotNull);
    expect(anchor!.id, 'd15');
    expect(anchor.index, 15);
    expect(anchor.intraRowOffset, 0);

    // 顶部插入 6 条（2 行）：d15 漂到下标 21（第 7 行），应修到 770。
    final inserted = [
      for (var i = 0; i < 6; i++)
        Drama(id: 'n$i', source: 'test', title: '新剧 $i', category: '合成数据'),
    ];
    await replaceAndRestore(tester, [...inserted, ...list], anchor);

    expect(controller.offset, moreOrLessEquals(770, epsilon: 1));
    // d15 所在卡片贴近视口顶（文字在卡片内居中，量卡片不量文字）。
    final top = tileTop(tester, 'd15');
    expect(top, moreOrLessEquals(0, epsilon: 2));
  });

  testWidgets('行内偏移原样补回：滚动到行中间刷新不跳动', (tester) async {
    final list = items(60);
    await tester.pumpWidget(harness(list));
    await tester.pumpAndSettle();
    // 偏移 570：第 5 行已滚过 20px，锚定 d15 + 行内偏移 20。
    controller.jumpTo(570);
    await tester.pump();

    final anchor = captureCatalogAnchor(
      items: list,
      scroll: controller,
      gridKey: gridKey,
    );
    expect(anchor!.id, 'd15');
    expect(anchor.intraRowOffset, moreOrLessEquals(20, epsilon: 0.5));

    await replaceAndRestore(tester, [...items(6), ...list], anchor);

    // 770（d15 新行顶）+ 20（行内偏移）= 790。
    expect(controller.offset, moreOrLessEquals(790, epsilon: 1));
  });

  testWidgets('锚定条目被移除：退回旧下标的相邻条目，不跳回第一屏', (tester) async {
    final list = items(60);
    await tester.pumpWidget(harness(list));
    await tester.pumpAndSettle();
    controller.jumpTo(550);
    await tester.pump();

    final anchor = captureCatalogAnchor(
      items: list,
      scroll: controller,
      gridKey: gridKey,
    );
    expect(anchor!.id, 'd15');

    // 刷新后 d15 被下架：其余条目顺序不变，旧下标 15 处是 d16。
    await replaceAndRestore(
      tester,
      [...list.where((d) => d.id != 'd15')],
      anchor,
    );

    // 相邻条目仍在原行：偏移不变，d16 卡片贴近视口顶。
    expect(controller.offset, moreOrLessEquals(550, epsilon: 1));
    final top = tileTop(tester, 'd16');
    expect(top, moreOrLessEquals(0, epsilon: 2));
  });

  testWidgets('新列表比滚动位置短：夹到最大滚动范围', (tester) async {
    final list = items(60);
    await tester.pumpWidget(harness(list));
    await tester.pumpAndSettle();
    controller.jumpTo(550);
    await tester.pump();

    final anchor = captureCatalogAnchor(
      items: list,
      scroll: controller,
      gridKey: gridKey,
    );

    // 刷新后只剩 30 条（10 行）：内容高 10×100 + 9×10 行距 + 16 底边距
    // = 1106，最大偏移 1106 − 600 = 506。目标 550 夹到 506。
    await replaceAndRestore(tester, items(30), anchor);

    expect(controller.offset, moreOrLessEquals(506, epsilon: 1));
  });

  testWidgets('第一屏刷新：不锚定，位置不动', (tester) async {
    final list = items(60);
    await tester.pumpWidget(harness(list));
    await tester.pumpAndSettle();
    expect(controller.offset, 0);

    final anchor = captureCatalogAnchor(
      items: list,
      scroll: controller,
      gridKey: gridKey,
    );
    // 第一屏无需锚定：切分类/换源/搜索的主动回顶不受影响。
    expect(anchor, isNull);

    await replaceAndRestore(tester, [...items(6), ...list], anchor);

    expect(controller.offset, 0);
  });
}

/// 测试壳：持有列表状态，replace 走 setState 触发真实帧，
/// 与生产里 accept() 的「setState 替换 → restore」顺序一致。
class Harness extends StatefulWidget {
  const Harness({
    super.key,
    required this.controller,
    required this.gridKey,
    required this.initialItems,
  });

  final ScrollController controller;
  final GlobalKey gridKey;
  final List<Drama> initialItems;

  @override
  State<Harness> createState() => _HarnessState();
}

class _HarnessState extends State<Harness> {
  late List<Drama> _items = widget.initialItems;

  void replace(List<Drama> next) => setState(() => _items = next);

  @override
  Widget build(BuildContext context) => MaterialApp(
    home: Scaffold(
      body: SizedBox(
        height: 600,
        child: CustomScrollView(
          controller: widget.controller,
          slivers: [
            SliverPadding(
              padding: const EdgeInsets.fromLTRB(8, 0, 8, 16),
              sliver: SliverGrid(
                key: widget.gridKey,
                gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
                  crossAxisCount: 3,
                  mainAxisSpacing: 10,
                  mainAxisExtent: 100,
                ),
                delegate: SliverChildBuilderDelegate(
                  (_, index) => Center(child: Text(_items[index].id)),
                  childCount: _items.length,
                ),
              ),
            ),
          ],
        ),
      ),
    ),
  );
}
