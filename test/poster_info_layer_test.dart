import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/widgets.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fixtures.dart';

/// 海报卡信息层（第五批动效之外的单独立项）：观看进度、差异化角标、
/// 「集数 + 观看数」底栏与 0.5px 内描边。参考 HGhubX ios.css 的
/// poster-flag 数值体系，代码自写。
void main() {
  // DramaTile 内含 InkWell，需要 Material 祖先；尺寸可按用例放宽。
  Widget host(Widget child, {double width = 120, double height = 180}) =>
      MaterialApp(
        home: Material(
          child: Center(
            child: SizedBox(width: width, height: height, child: child),
          ),
        ),
      );

  testWidgets('有观看进度时左下角显示「看到第 X 集」，替代总集数', (tester) async {
    await tester.pumpWidget(
      host(
        DramaCover(
          drama: FixtureRepository.free,
          repository: FixtureRepository(),
          watchedEpisode: 2,
        ),
      ),
    );
    expect(find.text('看到第 2 集'), findsOneWidget);
    // 观看进度优先：总集数标签不再同时出现。
    expect(find.text('共 2 集'), findsNothing);
  });

  testWidgets('无观看进度时回退总集数标签，两者皆无不占位', (tester) async {
    await tester.pumpWidget(
      host(
        DramaCover(
          drama: FixtureRepository.free,
          repository: FixtureRepository(),
        ),
      ),
    );
    expect(find.text('共 2 集'), findsOneWidget);

    // episodes <= 0 且无进度：底栏整个不渲染。
    await tester.pumpWidget(
      host(
        DramaCover(
          drama: const Drama(
            id: 'hongguo:0',
            source: 'hongguo',
            title: '无集数剧',
            category: '合成数据',
          ),
          repository: FixtureRepository(),
        ),
      ),
    );
    expect(find.text('共 2 集'), findsNothing);
    expect(find.text('看到第 1 集'), findsNothing);
  });

  testWidgets('观看数文案渲染在底栏右侧，空串不渲染', (tester) async {
    await tester.pumpWidget(
      host(
        DramaCover(
          drama: FixtureRepository.free,
          repository: FixtureRepository(),
          viewsText: '1.2万',
        ),
      ),
    );
    expect(find.text('1.2万'), findsOneWidget);

    await tester.pumpWidget(
      host(
        DramaCover(
          drama: FixtureRepository.free,
          repository: FixtureRepository(),
          viewsText: '',
        ),
      ),
    );
    expect(find.text('1.2万'), findsNothing);
  });

  test('DramaFlag.of 优先级：热播 > 评分 > 连载状态，且最多保留两个', () {
    // 三者齐备：热播、评分入选，连载被截断。
    final all = DramaFlag.of(
      const Drama(
        id: 'hongguo:1',
        source: 'hongguo',
        title: '全量剧',
        category: '合成数据',
        heat: '999',
        score: '8.5',
        releaseStatus: 'ongoing',
      ),
    );
    expect(all.map((f) => f.label), ['热播', '8.5分']);

    // 只有连载：正常入选。
    final ongoing = DramaFlag.of(
      const Drama(
        id: 'hongguo:2',
        source: 'hongguo',
        title: '连载剧',
        category: '合成数据',
        releaseStatus: 'ongoing',
      ),
    );
    expect(ongoing.map((f) => f.label), ['连载']);

    // 字段全空：不编造兜底角标。
    final bare = DramaFlag.of(
      const Drama(
        id: 'hongguo:3',
        source: 'hongguo',
        title: '素剧',
        category: '合成数据',
      ),
    );
    expect(bare, isEmpty);
  });

  testWidgets('内描边层存在：0.5px 黑 12% 装饰边框', (tester) async {
    await tester.pumpWidget(
      host(
        DramaCover(
          drama: FixtureRepository.free,
          repository: FixtureRepository(),
        ),
      ),
    );
    // 至少存在一个带 0.5px 边框的装饰层（渐变遮罩无 border，不冲突）。
    final hasHairline = tester
        .widgetList<DecoratedBox>(find.byType(DecoratedBox))
        .where((box) => box.decoration is BoxDecoration)
        .any((box) {
      final decoration = box.decoration as BoxDecoration;
      return decoration.border != null && decoration.border!.top.width == 0.5;
    });
    expect(hasHairline, isTrue);
  });

  testWidgets('DramaTile 透传观看进度到封面信息层', (tester) async {
    SharedPreferences.setMockInitialValues({});
    final store = LocalStore(await SharedPreferences.getInstance());
    addTearDown(store.dispose);
    final drama = FixtureRepository.free;
    await store.saveWatch(
      WatchEntry(
        drama: drama,
        episode: 3,
        position: 120,
        duration: 600,
        updatedAt: DateTime(2026, 12, 2),
      ),
    );

    // DramaTile 含海报下方的标题区，高度给足避免布局溢出。
    await tester.pumpWidget(
      host(
        DramaTile(
          drama: drama,
          repository: FixtureRepository(),
          onTap: () {},
          watched: store.watched(drama.id),
        ),
        width: 200,
        height: 520,
      ),
    );
    expect(find.text('看到第 3 集'), findsOneWidget);
  });
}
