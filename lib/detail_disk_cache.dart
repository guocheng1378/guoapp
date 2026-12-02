import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:path_provider/path_provider.dart';

/// 详情（分集列表）的磁盘缓存。
///
/// 内存详情缓存进程重启即空，冷启动后从追剧/最近点一部剧必须等一次网络
/// 详情——贵源要十几秒。这里把详情 JSON 落到数据目录，下次冷启动先读盘
/// 秒进，网络结果回来后再覆盖。只缓存分集列表等元数据；播放地址由播放器
/// 各自 resolve，旧地址不会直接被使用。
class DetailDiskCache {
  DetailDiskCache._();

  static final DetailDiskCache instance = DetailDiskCache._();

  static const int _maxEntries = 160;
  static const Duration _ttl = Duration(hours: 24);
  static const String _fileName = 'detail_cache.json';

  Map<String, _DetailEntry>? _entries;
  Future<void>? _loading;
  Timer? _saveTimer;

  /// 连续写盘失败次数：驱动重试退避（10s 起步，封顶 160s）。
  int _flushFailures = 0;
  String? _path;
  bool _dirty = false;

  /// 测试可注入临时目录，避免依赖平台通道。
  static String? storagePathOverride;

  /// widget 测试默认不碰磁盘（平台通道不可用），除非显式注入目录。
  bool get _skipDisk =>
      storagePathOverride == null &&
      Platform.environment['FLUTTER_TEST'] == 'true';

  Future<String> _resolvePath() async {
    final path = _path;
    if (path != null) return path;
    final override = storagePathOverride;
    final resolved = override != null
        ? '$override${Platform.pathSeparator}$_fileName'
        : '${(await getApplicationSupportDirectory()).path}${Platform.pathSeparator}$_fileName';
    _path = resolved;
    return resolved;
  }

  Future<Map<String, _DetailEntry>> _entriesLoaded() async {
    final entries = _entries;
    if (entries != null) return entries;
    final loading = _loading;
    if (loading != null) {
      await loading;
      return _entries!;
    }
    final future = _load();
    _loading = future;
    try {
      await future;
    } finally {
      _loading = null;
    }
    return _entries!;
  }

  Future<void> _load() async {
    final loaded = <String, _DetailEntry>{};
    try {
      final file = File(await _resolvePath());
      if (await file.exists()) {
        final decoded = jsonDecode(await file.readAsString());
        final now = DateTime.now().millisecondsSinceEpoch;
        if (decoded is Map) {
          for (final entry in decoded.entries) {
            if (entry.value is! Map) continue;
            final raw = entry.value as Map;
            final ts = raw['ts'];
            final drama = raw['drama'];
            final chapters = raw['chapters'];
            if (ts is! int || drama is! Map || chapters is! List) continue;
            if (now - ts > _ttl.inMilliseconds) continue;
            loaded[entry.key.toString()] = _DetailEntry(
              Map<String, dynamic>.from(drama),
              chapters
                  .whereType<Map>()
                  .map((e) => Map<String, dynamic>.from(e))
                  .toList(),
              DateTime.fromMillisecondsSinceEpoch(ts),
            );
          }
        }
      }
    } catch (_) {
      // 缓存损坏或平台目录不可用：当作未命中，走网络。
    }
    _entries = loaded;
  }

  /// 命中返回可直接交给 DramaDetail.fromJson 的 JSON；未命中返回 null。
  Future<Map<String, dynamic>?> read(String key) async {
    if (_skipDisk) return null;
    try {
      final entry = (await _entriesLoaded())[key];
      if (entry == null) return null;
      return <String, dynamic>{
        'drama': entry.drama,
        'chapters': entry.chapters,
        'warning': '',
      };
    } catch (_) {
      return null;
    }
  }

  Future<void> write(String key, Map<String, dynamic> json) async {
    if (_skipDisk) return;
    try {
      final drama = json['drama'];
      final chapters = json['chapters'];
      if (drama is! Map || chapters is! List || chapters.isEmpty) return;
      final entries = await _entriesLoaded();
      entries[key] = _DetailEntry(
        Map<String, dynamic>.from(drama),
        chapters
            .whereType<Map>()
            .map((e) => Map<String, dynamic>.from(e))
            .toList(),
        DateTime.now(),
      );
      if (entries.length > _maxEntries) {
        final ordered =
            (entries.entries.toList()
                  ..sort((a, b) => a.value.savedAt.compareTo(b.value.savedAt)))
                .map((e) => e.key)
                .toList();
        for (final old in ordered.take(entries.length - _maxEntries)) {
          entries.remove(old);
        }
      }
      _scheduleSave();
    } catch (_) {
      // 写缓存失败不能影响播放。
    }
  }

  /// 站源偶发空包后强制重取时调用：内存与磁盘都要失效，否则重试会再次
  /// 命中旧缓存，等于没重试。
  Future<void> remove(String key) async {
    if (_skipDisk) return;
    try {
      final entries = await _entriesLoaded();
      if (entries.remove(key) != null) _scheduleSave();
    } catch (_) {
      // 忽略：内存侧已失效，下次网络结果会覆盖。
    }
  }

  void _scheduleSave() {
    _dirty = true;
    _saveTimer?.cancel();
    _saveTimer = Timer(const Duration(seconds: 2), () {
      unawaited(flush());
    });
  }

  Future<void> flush() async {
    final entries = _entries;
    if (!_dirty || entries == null) return;
    _dirty = false;
    try {
      final body = <String, dynamic>{};
      for (final entry in entries.entries) {
        body[entry.key] = <String, dynamic>{
          'drama': entry.value.drama,
          'chapters': entry.value.chapters,
          'ts': entry.value.savedAt.millisecondsSinceEpoch,
        };
      }
      final file = File(await _resolvePath());
      await file.writeAsString(jsonEncode(body), flush: true);
      _flushFailures = 0;
    } catch (_) {
      _dirty = true;
      // 写盘失败（磁盘满/IO 抖动）不能只置脏等下一次 write：期间进程
      // 被杀就丢缓存。按失败次数退避重排落盘，成功后清零。
      _flushFailures++;
      _saveTimer?.cancel();
      _saveTimer = Timer(
        Duration(seconds: 10 << (_flushFailures - 1).clamp(0, 4)),
        () {
          unawaited(flush());
        },
      );
    }
  }

  /// 仅供测试：清空内存状态，避免用例之间互相污染。
  void resetForTest() {
    _saveTimer?.cancel();
    _saveTimer = null;
    _entries = null;
    _loading = null;
    _path = null;
    _dirty = false;
  }
}

class _DetailEntry {
  const _DetailEntry(this.drama, this.chapters, this.savedAt);
  final Map<String, dynamic> drama;
  final List<Map<String, dynamic>> chapters;
  final DateTime savedAt;
}
