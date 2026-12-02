import 'dart:io';

import 'package:duanju_app/core_bridge.dart';
import 'package:duanju_app/models.dart';
import 'package:duanju_app/widgets.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fixtures.dart';

class CoverFixtureRepository extends FixtureRepository {
  final attempts = <bool>[];

  @override
  Future<String> cover(Drama drama, {bool force = false}) async {
    attempts.add(force);
    if (!force) {
      throw AppFailure('合成海报首次请求失败');
    }
    return File('test/fixtures/cover.png').absolute.path;
  }
}

/// 同步命中契约的测试桩：镜像 NativeRepository.cover 的行为——
/// coverPathSync 命中且未 force 时走 SynchronousFuture 当帧直出。
class SyncCoverRepository extends FixtureRepository {
  final coverCalls = <Drama>[];
  String? path;

  @override
  String? coverPathSync(Drama drama) => path;

  @override
  void evictCoverPath(Drama drama) => path = null;

  @override
  Future<String> cover(Drama drama, {bool force = false}) {
    coverCalls.add(drama);
    if (!force) {
      final cached = coverPathSync(drama);
      if (cached != null) return SynchronousFuture<String>(cached);
    }
    // force 重取：模拟重新落盘后回填同步表。
    path = File('test/fixtures/cover.png').absolute.path;
    return SynchronousFuture<String>(path!);
  }
}

void main() {
  testWidgets('failed cover can retry and render a decoded local file', (
    tester,
  ) async {
    final repository = CoverFixtureRepository();
    final widget = MaterialApp(
      home: SizedBox(
        width: 100,
        height: 150,
        child: CachedCoverImage(
          drama: FixtureRepository.free,
          repository: repository,
          placeholder: const SizedBox(),
        ),
      ),
    );
    await tester.pumpWidget(widget);
    await tester.pumpAndSettle();
    expect(find.byTooltip('重试海报'), findsOneWidget);
    Object? decodeFailure;
    await tester.runAsync(() async {
      await precacheImage(
        ResizeImage.resizeIfNeeded(
          440,
          null,
          FileImage(File('test/fixtures/cover.png').absolute),
        ),
        tester.element(find.byType(CachedCoverImage)),
        onError: (error, stack) => decodeFailure = error,
      );
    });
    expect(decodeFailure, isNull);
    await tester.tap(find.byTooltip('重试海报'));
    await tester.pumpAndSettle();
    expect(repository.attempts, [false, true]);
    expect(find.byType(Image), findsOneWidget);
    final image = tester.widget<Image>(find.byType(Image));
    final provider = image.image as ResizeImage;
    expect(provider.imageProvider, isA<FileImage>());
    expect(tester.widget<RawImage>(find.byType(RawImage)).image, isNotNull);
    await tester.pumpWidget(widget);
    await tester.pumpAndSettle();
    expect(repository.attempts, [false, true]);
    expect(tester.takeException(), isNull);
  });

  testWidgets('sync cover path hit renders on the first frame', (tester) async {
    // 回归：切分类整批重建海报组件时，同步命中必须当帧出图，
    // 不得先闪一帧占位图（FutureBuilder waiting）再出图。
    final repository = SyncCoverRepository()
      ..path = File('test/fixtures/cover.png').absolute.path;
    await tester.pumpWidget(
      MaterialApp(
        home: SizedBox(
          width: 100,
          height: 150,
          child: CachedCoverImage(
            drama: FixtureRepository.free,
            repository: repository,
            placeholder: const SizedBox(),
          ),
        ),
      ),
    );
    // 只 pump 一帧：同步命中下 Image 已在树上，没有占位帧。
    expect(find.byType(Image), findsOneWidget);
    expect(find.byTooltip('重试海报'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('stale sync path auto-recovers without the retry button', (
    tester,
  ) async {
    // 同步表给出的文件可能已被清理淘汰：错误路径应自动作废重取一次，
    // 成功后正常出图，不把「重试海报」按钮暴露给用户。
    final repository = SyncCoverRepository()..path = '/nonexistent/stale.img';
    await tester.pumpWidget(
      MaterialApp(
        home: SizedBox(
          width: 100,
          height: 150,
          child: CachedCoverImage(
            drama: FixtureRepository.free,
            repository: repository,
            placeholder: const SizedBox(),
          ),
        ),
      ),
    );
    // 文件解码失败是真实 IO，不跟测试时钟走：runAsync 放行后再收帧。
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 100)),
    );
    await tester.pumpAndSettle();
    expect(find.byType(Image), findsOneWidget);
    expect(find.byTooltip('重试海报'), findsNothing);
    // 重取走 force：同步表已回填为有效路径。
    expect(repository.path, File('test/fixtures/cover.png').absolute.path);
    expect(repository.coverCalls.length, 2);
    expect(tester.takeException(), isNull);
  });
}
