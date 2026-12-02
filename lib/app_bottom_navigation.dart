import 'package:flutter/material.dart';

import 'glass.dart';
import 'poster_transition.dart';
import 'soft_glass.dart';
import 'ui_scale.dart';

/// 悬浮玻璃胶囊底栏：整条是未选态白玻璃胶囊（分类条 pill 材质），
/// 内部每枚导航项等宽分布，选中态以选中态深/白玻璃小胶囊高亮
/// （双态语言与分类条一致）；
/// 大字号/窄屏下文字自动缩略，不产生溢出。
class AppBottomNavigation extends StatelessWidget {
  const AppBottomNavigation({
    super.key,
    required this.selectedIndex,
    required this.onDestinationSelected,
    required this.destinations,
    this.compact = false,
  });

  /// 海报转场的 Dock 取景键：转场起飞时用它读底栏实时 Rect，
  /// 生成飞行副本完成「Dock→选集板」的形变收拢。
  static final GlobalKey dockKey = GlobalKey(debugLabel: 'dock');

  final int selectedIndex;
  final ValueChanged<int> onDestinationSelected;
  final List<NavigationDestination> destinations;

  /// 手机横屏紧凑档：底边距/项内边距/图标/字号整体降一档（49 → 37px）。
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final dark = Theme.of(context).brightness == Brightness.dark;
    return SafeArea(
      top: false,
      child: Padding(
        padding: EdgeInsets.fromLTRB(10, 0, 10, compact ? 6 : 12),
        // 整条一枚双态玻璃条（未选态白玻璃+σ18 磨砂+白描边），内部选中项再浮
        // 选中态小胶囊。**形态：方形圆角矩形**（用户 2026-10-29「那些大胶囊
        // 换成方的」——整条宽扁玻璃容器不做药丸）。
        // 海报转场期间：Dock 飞行副本接管视觉，本体隐藏防重影
        // （dockHidden 复位后原样恢复）。
        child: ValueListenableBuilder<bool>(
          valueListenable: PosterTransitionSignal.dockHidden,
          builder: (context, hidden, dock) => hidden
              ? const SizedBox.shrink()
              : KeyedSubtree(key: AppBottomNavigation.dockKey, child: dock!),
          child: GlassSurface(
            variant: GlassVariant.surface,
            radius: GlassTokens.radiusBar,
            borderRadius: BorderRadius.circular(GlassTokens.radiusBar),
            tint: GlassTint.pill,
            child: Row(
              children: [
                for (final (index, destination) in destinations.indexed)
                  Expanded(
                    child: _Pill(
                      navKey: ValueKey('bottom-nav-$index'),
                      destination: destination,
                      selected: index == selectedIndex,
                      colors: colors,
                      dark: dark,
                      compact: compact,
                      onTap: () => onDestinationSelected(index),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _Pill extends StatelessWidget {
  const _Pill({
    required this.navKey,
    required this.destination,
    required this.selected,
    required this.colors,
    required this.dark,
    required this.onTap,
    this.compact = false,
  });

  final Key navKey;
  final NavigationDestination destination;
  final bool selected;
  final ColorScheme colors;
  final bool dark;
  final bool compact;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    // 按钮尺寸跟随界面缩放（clamp 0.9~1.1）：只缩文字会让底栏图标/内边距
    // 显得突兀，整条缩一点观感才统一。
    final factor = UiScale.buttonFactor(context);
    return Material(
      type: MaterialType.transparency,
      child: InkWell(
        key: navKey,
        onTap: onTap,
        borderRadius: BorderRadius.circular(24),
        child: Semantics(
          container: true,
          button: true,
          selected: selected,
          child: SoftGlassSurface.inherit(
            // 选中项=胶囊（继承整条底栏的磨砂，不重复采样）；未选项
            // 透明无底，直接坐在胶囊底栏上。
            shape: SoftGlassShape.capsule,
            tint: selected
                ? GlassChipTokens.pillSelected(dark)
                : Colors.transparent,
            edgeColor: selected
                ? GlassChipTokens.pillEdge(dark, selected: true)
                : Colors.transparent,
            decorative: selected,
            padding: EdgeInsets.symmetric(
              horizontal: 10 * factor,
              vertical: (compact ? 7 : 14) * factor,
            ),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                IconTheme(
                  data: IconThemeData(
                    size: (compact ? 18 : 21) * factor,
                    color: selected
                        ? GlassChipTokens.onSelected(dark)
                        : colors.onSurfaceVariant,
                  ),
                  child: selected
                      ? (destination.selectedIcon ?? destination.icon)
                      : destination.icon,
                ),
                SizedBox(width: (compact ? 4 : 6) * factor),
                Flexible(
                  child: Text(
                    destination.label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: compact ? 11.5 : 12.5,
                      fontWeight: FontWeight.w600,
                      color: selected
                          ? GlassChipTokens.onSelected(dark)
                          : colors.onSurfaceVariant,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
