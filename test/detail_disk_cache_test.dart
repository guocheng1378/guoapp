import 'dart:convert';
import 'dart:io';

import 'package:duanju_app/detail_disk_cache.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  late Directory temp;
  final cache = DetailDiskCache.instance;

  setUp(() {
    temp = Directory.systemTemp.createTempSync('detail_disk_cache_test');
    DetailDiskCache.storagePathOverride = temp.path;
    cache.resetForTest();
  });

  tearDown(() {
    cache.resetForTest();
    DetailDiskCache.storagePathOverride = null;
    if (temp.existsSync()) temp.deleteSync(recursive: true);
  });

  Map<String, dynamic> sample() => {
    'drama': {'id': '7001', 'source': 'hongguo'},
    'chapters': [
      {'id': 'c1', 'currentEpisode': 1, 'title': '第1集'},
      {'id': 'c2', 'currentEpisode': 2, 'title': '第2集'},
    ],
    'warning': '',
  };

  test('写入后重启仍可读出完整分集', () async {
    await cache.write('hongguo|7001', sample());
    await cache.flush();
    cache.resetForTest(); // 模拟冷启动：内存清空，只剩磁盘文件
    final restored = await cache.read('hongguo|7001');
    expect(restored, isNotNull);
    expect(restored!['chapters'], hasLength(2));
    expect(restored['chapters'].first['id'], 'c1');
  });

  test('空集数不写入缓存', () async {
    await cache.write('hongguo|7002', {
      'drama': {'id': '7002'},
      'chapters': [],
      'warning': '',
    });
    await cache.flush();
    cache.resetForTest();
    expect(await cache.read('hongguo|7002'), isNull);
  });

  test('过期的磁盘副本不命中', () async {
    final file = File('${temp.path}${Platform.pathSeparator}detail_cache.json');
    final staleTs =
        DateTime.now().millisecondsSinceEpoch -
        const Duration(hours: 25).inMilliseconds;
    await file.writeAsString(
      jsonEncode({
        'hongguo|7003': {
          'drama': {'id': '7003'},
          'chapters': [
            {'id': 'c1', 'currentEpisode': 1},
          ],
          'ts': staleTs,
        },
      }),
    );
    cache.resetForTest();
    expect(await cache.read('hongguo|7003'), isNull);
  });

  test('remove 让单条缓存立即失效', () async {
    await cache.write('hongguo|7004', sample());
    await cache.flush();
    await cache.remove('hongguo|7004');
    await cache.flush();
    cache.resetForTest();
    expect(await cache.read('hongguo|7004'), isNull);
  });

  test('损坏的缓存文件按未命中处理', () async {
    final file = File('${temp.path}${Platform.pathSeparator}detail_cache.json');
    await file.writeAsString('{ not json');
    cache.resetForTest();
    expect(await cache.read('hongguo|7005'), isNull);
    // 之后仍能正常写入，不被坏文件卡死。
    await cache.write('hongguo|7005', sample());
    expect(await cache.read('hongguo|7005'), isNotNull);
  });
}
