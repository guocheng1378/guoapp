import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import 'models.dart';

/// 「位置 + ID 列表」锚定（借鉴 HGhubX 交互思路，代码自写）。
///
/// 剧库列表整批替换（下拉刷新、更新缓存回填）时，旧实现只保留滚动
/// 偏移量：新列表顶部插入了新条目，原来正在看的那条就被顶下去，
/// 视口里换成了别的剧——体感是「刷新一下位置就漂了」。
///
/// 锚定做法：替换前记住视口顶那一行的首条目（ID + 行内像素偏移），
/// 替换后在新列表里按 ID 找回它，把滚动位置修到同一条目上；找不到
/// （被下架/被过滤）就退回旧下标处的相邻条目，绝不跳回第一屏。
///
/// 行高取自网格代理的固定 mainAxisExtent（见 dramaGridDelegate），
/// 网格起点用已布局子条目的视口位置反推——前置 sliver（最近搜索条）
/// 与内边距都自动包含，不依赖具体布局分支。
class CatalogListAnchor {
  CatalogListAnchor._({required this.id, required this.index, required this.intraRowOffset});

  /// 锚定条目 ID：新列表里按它找回，不按下标（下标会因插入/重排漂移）。
  final String id;

  /// 锚定条目在旧列表中的下标：ID 找不到时退回到这里的相邻条目。
  final int index;

  /// 锚定行顶到视口顶的像素偏移：恢复时原样补回，视觉零跳动。
  final double intraRowOffset;
}

/// 从网格渲染对象反推「网格内容起点到滚动原点的距离」。
/// 对任意已布局子条目成立：子条目视口位置 = 网格起点 + 子条目行内
/// 滚动偏移 − 当前滚动偏移。深滚动时首条目可能被回收，取活跃的
/// firstChild 即可，算式与选哪个子条目无关。
double? _gridStartOf(RenderSliverGrid sliver, ScrollController scroll) {
  final child = sliver.firstChild;
  if (child == null) return null;
  // 沿父链找 RenderViewport：视口顶即滚动原点，localToGlobal 相对它
  // 得到的就是「距滚动原点的距离」。
  RenderObject? node = sliver.parent;
  while (node != null && node is! RenderViewport) {
    node = node.parent;
  }
  if (node is! RenderViewport) return null;
  final childTop = child.localToGlobal(Offset.zero, ancestor: node).dy;
  // childScrollOffset = 子条目距该 sliver 零滚动点的距离（公开接口）。
  final childScrollOffset = sliver.childScrollOffset(child);
  if (childScrollOffset == null) return null;
  final start = childTop + scroll.offset - childScrollOffset;
  // 异常布局（NaN/负值）直接放弃锚定，退化为旧行为。
  if (start.isNaN || start < 0) return null;
  return start;
}

/// 替换列表前调用：记住视口顶那一行的首条目。
/// 还在第一屏（网格内容偏移 ≤ 0）时返回 null——此时无需锚定，
/// 主动回顶（切分类/换源/搜索）的跳顶也不受影响。
CatalogListAnchor? captureCatalogAnchor({
  required List<Drama> items,
  required ScrollController scroll,
  required GlobalKey gridKey,
}) {
  if (items.isEmpty || !scroll.hasClients) return null;
  final sliver = gridKey.currentContext?.findRenderObject();
  if (sliver is! RenderSliverGrid) return null;
  final delegate = sliver.gridDelegate;
  // 只支持固定行高的网格（dramaGridDelegate 的形态）；其他代理放弃锚定。
  if (delegate is! SliverGridDelegateWithFixedCrossAxisCount) return null;
  final mainAxisExtent = delegate.mainAxisExtent;
  if (mainAxisExtent == null || mainAxisExtent <= 0) return null;
  final rowExtent = mainAxisExtent + delegate.mainAxisSpacing;
  if (rowExtent <= 0) return null;
  final start = _gridStartOf(sliver, scroll);
  if (start == null) return null;

  final contentOffset = scroll.offset - start;
  if (contentOffset <= 0) return null;
  final row = (contentOffset / rowExtent).floor();
  var index = row * delegate.crossAxisCount;
  double intraRowOffset = contentOffset - row * rowExtent;
  if (index >= items.length) {
    // 滚进页脚（加载更多/到底提示）时锚定最后一行，行内偏移清零。
    index = items.length - 1;
    intraRowOffset = 0;
  }
  return CatalogListAnchor._(
    id: items[index].id,
    index: index,
    intraRowOffset: intraRowOffset,
  );
}

/// 替换列表后调用：把滚动位置修回锚定条目。
/// 跳转放在 post-frame——替换后的帧还没布局，maxScrollExtent 仍是
/// 旧值，等布局完成再夹取跳转，避免断言越界。
void restoreCatalogAnchor({
  required CatalogListAnchor? anchor,
  required List<Drama> items,
  required ScrollController scroll,
  required GlobalKey gridKey,
}) {
  if (anchor == null || items.isEmpty || !scroll.hasClients) return;
  final sliver = gridKey.currentContext?.findRenderObject();
  if (sliver is! RenderSliverGrid) return;
  final delegate = sliver.gridDelegate;
  if (delegate is! SliverGridDelegateWithFixedCrossAxisCount) return;
  final mainAxisExtent = delegate.mainAxisExtent;
  if (mainAxisExtent == null || mainAxisExtent <= 0) return;
  final rowExtent = mainAxisExtent + delegate.mainAxisSpacing;
  if (rowExtent <= 0) return;

  // 按 ID 找回锚定条目；找不到退回旧下标（相邻条目），不跳回第一屏。
  var index = items.indexWhere((drama) => drama.id == anchor.id);
  if (index < 0) {
    index = anchor.index.clamp(0, items.length - 1);
  }
  final row = index ~/ delegate.crossAxisCount;

  // 网格起点可能因前置 sliver（最近搜索条）增删而变化，重算一次。
  final start = _gridStartOf(sliver, scroll);
  if (start == null) return;
  final target = start + row * rowExtent + anchor.intraRowOffset;
  WidgetsBinding.instance.addPostFrameCallback((_) {
    if (!scroll.hasClients) return;
    final clamped = target.clamp(0.0, scroll.position.maxScrollExtent);
    // 位移不足 1px 不动，避免无意义重绘。
    if ((clamped - scroll.offset).abs() < 1) return;
    scroll.jumpTo(clamped);
  });
}
