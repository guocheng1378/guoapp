import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:ffi/ffi.dart';
import 'package:flutter/foundation.dart';
import 'package:path/path.dart' as path;
import 'package:path_provider/path_provider.dart';

import 'models.dart';
import 'detail_disk_cache.dart';
import 'custom_sources.dart';
import 'danmaku_models.dart';
import 'search_suggestion.dart';
import 'background_downloads.dart';
import 'local_store.dart';
import 'app_build.dart';
import 'source_status.dart';
import 'ranking_models.dart';
import 'home_feed_models.dart';
import 'live_models.dart';
import 'live_source_entry.dart';
import 'cover_decoder.dart';
import 'catalog_updates.dart';
import 'download_collections.dart';
import 'resource_settings.dart';
import 'usage_stats.dart';
import 'source_account.dart';
import 'slider_captcha_solver.dart';

typedef _NativeRequest = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _DartRequest = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _NativeFree = Void Function(Pointer<Utf8>);
typedef _DartFree = void Function(Pointer<Utf8>);

/// 站源使用统计要计数的动作：都是「真正用到某个站源模块」的请求。
/// 搜索与目录共用 catalog 动作（query 参数区分），不单列。
const Set<String> _usageCountedActions = {
  'catalog',
  'cached',
  'categories',
  'detail',
  'metadata',
  'resolve',
  'preload',
  'cover',
  'prepareCover',
  'suggestions',
  'recommendations',
  'danmaku',
};

/// 详情解析很贵的站源（真果·鉴：按集并发 resolve + 全量兑换官方票据）。
/// 文件级常量而非类静态成员，避免子类覆写方法里出现「继承来的静态成员
/// 必须限定类型名」的分析器报错。
const String _expensiveDetailSource = 'dongpiandi';
// 详情已落盘：冷启动预取命中磁盘不触发网络，贵源可多排几部把内存缓存预热。
const int _expensiveDetailPrefetchLimit = 4;

/// 详情请求载荷。后台预取（[background] = true）额外带 `background` 标记，
/// 原生侧据此把该请求的失败记进独立冷却表，不污染前台冷却——预取被上游
/// 限流时，用户点播同源剧不会被自己的预取卡住。
/// 键名与原生 `nativeInput.Background` 的 json tag 一致，改名即失效。
Map<String, dynamic> buildDetailInput(Drama drama, {required bool background}) {
  final input = <String, dynamic>{'action': 'detail', 'drama': drama.toJson()};
  if (background) input['background'] = true;
  return input;
}

String _nativeRequest(String body) {
  final DynamicLibrary library;
  if (Platform.isAndroid) {
    library = DynamicLibrary.open('libduanju_core.so');
  } else if (Platform.isWindows) {
    library = DynamicLibrary.open(
      path.join(path.dirname(Platform.resolvedExecutable), 'duanju_core.dll'),
    );
  } else if (Platform.isIOS || Platform.isMacOS) {
    // iOS/macOS 的 Go 核心以 c-archive 静态链进可执行文件，符号在进程空间内。
    library = DynamicLibrary.process();
  } else {
    throw UnsupportedError('当前支持 Android、Windows、iOS 与 macOS');
  }
  final request = library.lookupFunction<_NativeRequest, _DartRequest>(
    'DuanjuRequest',
  );
  final free = library.lookupFunction<_NativeFree, _DartFree>('DuanjuFree');
  final input = body.toNativeUtf8();
  Pointer<Utf8> output = nullptr;
  try {
    output = request(input);
    if (output == nullptr) {
      throw StateError('本地核心没有返回结果');
    }
    return output.toDartString();
  } finally {
    malloc.free(input);
    if (output != nullptr) {
      free(output);
    }
  }
}

/// 常驻 worker 的入口：一次请求进、一次结果出。
///
/// 只做「调用原生 + 原样回传」，不缓存任何业务状态；isolate 由
/// [_NativeCallPool] 复用，进程级存活。
void _nativeWorkerMain(SendPort reply) {
  final requests = ReceivePort();
  reply.send(requests.sendPort);
  requests.listen((dynamic message) {
    if (message is! String) return;
    try {
      reply.send(<Object?>[true, _nativeRequest(message)]);
    } on Object catch (error) {
      reply.send(<Object?>[false, error.toString()]);
    }
  });
}

class _NativeCallError implements Exception {
  _NativeCallError(this.message);
  final String message;
  @override
  String toString() => message;
}

class _NativeJob {
  _NativeJob(this.body, this.timeout, this.label);
  final String body;
  final Duration timeout;
  final String label;
  final DateTime queuedAt = DateTime.now();
  DateTime? startedAt;
  final Completer<String> _completer = Completer<String>();
  Timer? timer;

  Future<String> get future => _completer.future;

  bool get finished => _completer.isCompleted;

  void finish(List<Object?> message) {
    timer?.cancel();
    if (_completer.isCompleted) return;
    final bool ok = message.isNotEmpty && message.first == true;
    final String payload = message.length > 1 ? '${message[1]}' : '';
    if (ok) {
      _completer.complete(payload);
    } else {
      _completer.completeError(_NativeCallError(payload));
    }
  }

  void fail(Object error) {
    timer?.cancel();
    if (!_completer.isCompleted) _completer.completeError(error);
  }
}

class _NativeWorker {
  _NativeWorker(this._onIdle) : replies = ReceivePort() {
    replies.listen(_handle);
  }

  final void Function() _onIdle;
  final ReceivePort replies;
  final Completer<SendPort> _ready = Completer<SendPort>();
  Isolate? _isolate;
  SendPort? _port;
  _NativeJob? job;

  SendPort get port => _port!;

  static Future<_NativeWorker> start(void Function() onIdle) async {
    final worker = _NativeWorker(onIdle);
    try {
      worker._isolate = await Isolate.spawn<SendPort>(
        _nativeWorkerMain,
        worker.replies.sendPort,
        debugName: 'duanju-core',
      );
      worker._port = await worker._ready.future.timeout(
        const Duration(seconds: 10),
      );
      return worker;
    } on Object {
      worker.dispose();
      rethrow;
    }
  }

  void _handle(dynamic message) {
    if (message is SendPort) {
      if (!_ready.isCompleted) _ready.complete(message);
      return;
    }
    final _NativeJob? current = job;
    job = null;
    if (current == null) return;
    current.finish(message as List<Object?>);
    _onIdle();
  }

  void dispose() {
    replies.close();
    final Isolate? isolate = _isolate;
    _isolate = null;
    isolate?.kill(priority: Isolate.immediate);
  }
}

/// 常驻原生调用池（替代每请求一次 `Isolate.run`）。
///
/// 原生核心是 CGO 共享库，`DuanjuRequest` 内部本就按请求并发（Go 侧每个请求
/// 独立 goroutine）。此前每次调用都新建 isolate：封面、分页、详情这类高频短
/// 请求要付一次 isolate 创建 + 消息深拷贝 + 销毁的代价。这里改成按需扩容的
/// 常驻池——每个 worker 同一时刻只跑一个请求，满载才排队，既保留原有并发度
/// （长目录请求不会把封面堵死），又去掉每请求的 isolate 开销。
///
/// 原生调用无法被打断，因此超时的 worker 直接退役（kill 后由新 worker 顶上），
/// 迟到结果丢弃。超时语义与 `Future.timeout` 时代一致，且随后的 `cancelRead`
/// 会落在新 worker 上真正生效。
class _NativeCallPool {
  final int limit;

  _NativeCallPool(this.limit);

  final List<_NativeWorker> _workers = <_NativeWorker>[];
  final List<_NativeJob> _pending = <_NativeJob>[];
  int _spawning = 0;
  bool _spawnBlocked = false;
  Object? _spawnError;

  Future<String> send(String body, Duration timeout, {String label = ''}) {
    final Object? blocked = _spawnError;
    if (_spawnBlocked && _workers.isEmpty && blocked != null) {
      return Future<String>.error(blocked);
    }
    final job = _NativeJob(body, timeout, label);
    _pending.add(job);
    // 排队超时：`_dispatch` 的计时只在真正派发后生效，而原生调用无法被打断
    // ——worker 全被卡住的调用占满时，排队里的请求没有任何超时兜底，Future
    // 永不完成。封面渲染层拿不到结果也拿不到错误，就会永远停在占位图
    // （用户看到「新卡片一直不出图」）。这里给排队本身一个上限。
    job.timer = Timer(timeout, () {
      if (!_pending.remove(job)) return; // 已派发：执行期由 _dispatch 负责
      debugPrint('[DBG] pool QUEUE_TIMEOUT $label');
      job.fail(TimeoutException('本地核心排队超时', timeout));
      _pump();
    });
    _pump();
    return job.future;
  }

  void _pump() {
    while (_pending.isNotEmpty) {
      final _NativeWorker? worker = _idle();
      if (worker != null) {
        _dispatch(worker, _pending.removeAt(0));
        continue;
      }
      if (_spawnBlocked) {
        if (_workers.isNotEmpty) return; // 还有 worker 在场，等它空闲。
        final Object error = _spawnError ?? StateError('原生调用线程启动失败');
        final List<_NativeJob> jobs = List<_NativeJob>.of(_pending);
        _pending.clear();
        for (final _NativeJob job in jobs) {
          job.fail(error);
        }
        return;
      }
      if (_workers.length + _spawning >= limit) return;
      _spawn();
      return;
    }
  }

  _NativeWorker? _idle() {
    for (final _NativeWorker worker in _workers) {
      if (worker.job == null) return worker;
    }
    return null;
  }

  void _spawn() {
    _spawning++;
    _NativeWorker.start(_pump).then<void>(
      (_NativeWorker worker) {
        _spawning--;
        _workers.add(worker);
        _pump();
      },
      onError: (Object error) {
        _spawning--;
        _spawnBlocked = true;
        _spawnError = error;
        _pump();
      },
    );
  }

  void _dispatch(_NativeWorker worker, _NativeJob job) {
    worker.job = job;
    job.startedAt = DateTime.now();
    // 换掉排队计时：不 cancel 的话旧计时到点会误杀正在执行、尚未超时的请求。
    job.timer?.cancel();
    job.timer = Timer(job.timeout, () {
      if (job.finished) return;
      _retire(worker);
      job.fail(TimeoutException('本地核心响应超时', job.timeout));
      _pump();
    });
    try {
      worker.port.send(job.body);
    } on Object catch (error) {
      _retire(worker);
      job.fail(error);
      _pump();
    }
  }

  void _retire(_NativeWorker worker) {
    _workers.remove(worker);
    worker.job = null;
    worker.dispose();
  }
}

final _NativeCallPool _nativeCallPool = _NativeCallPool(6);
// 封面是小图、高频 UI 资源，独立成 12 并发池，避免与 detail/resolve 等
// 重操作争抢全局 6 worker，导致列表首屏批量海报长时间停在占位态。
final _NativeCallPool _coverCallPool = _NativeCallPool(12);

/// 远程站源配置热更（config.source）：把 app_config.json 的 sourceConfig 段
/// 转发核心应用（黄果AI 镜像表 / 真果·鉴根地址）。核心侧权威校验（scheme、
/// 去重、上限），非法段整段拒绝并保持当前生效值；本调用静默尽力而为，桥
/// 不可用 / 超时 / 核心拒绝都不抛错，不影响启动链路。与用户态无关，不经
/// _call 的访问锁与 profileEpoch 检查。
Future<void> applyNativeSourceConfig(Map<String, dynamic> sourceConfig) async {
  try {
    final body = jsonEncode(<String, dynamic>{
      'action': 'config.source',
      'sourceConfig': sourceConfig,
    });
    final encoded = await _nativeCallPool.send(
      body,
      const Duration(seconds: 10),
    );
    final response = jsonDecode(encoded);
    // applied=false（核心校验拒绝）同样静默：保持内置兜底值即可。
    if (response is Map && response['ok'] != true) return;
  } on Object {
    // 尽力而为。
  }
}

/// 在线激活门禁凭证：把服务端签发的 token 下发核心，模块下载时以
/// X-Gate-Key 带出，放行受限类（黄果/成人）模块。空串 = 清除。
/// 与 config.source 同语义，桥不可用/超时静默，不影响任何既有链路。
/// 返回核心是否确认注入成功——启动高峰期调用池排队超时会静默失败，
/// 调用方（凭据恢复）需要据此重试或走补登记兜底，不能再当永远成功。
Future<bool> applyNativeModuleGateToken(String token) async {
  try {
    final body = jsonEncode(<String, dynamic>{
      'action': 'module.gateToken',
      'gateToken': token,
    });
    final encoded = await _nativeCallPool.send(
      body,
      const Duration(seconds: 10),
    );
    final response = jsonDecode(encoded);
    return response is Map && response['ok'] == true;
  } on Object {
    // 桥不可用/超时：返回失败，让调用方决定重试或兜底。
    return false;
  }
}

/// 设备派生密钥：服务端在在线激活响应里下发的 base64 密钥（32 字节），
/// 核心侧模块下载优先用它解按设备加密的密文。空串 = 清除。
/// 与 applyNativeModuleGateToken 成对调用；桥不可用/超时静默。
/// 返回核心是否确认注入成功（语义同 applyNativeModuleGateToken）。
Future<bool> applyNativeModuleEncKey(String encKey) async {
  try {
    final body = jsonEncode(<String, dynamic>{
      'action': 'module.encKey',
      'encKey': encKey,
    });
    final encoded = await _nativeCallPool.send(
      body,
      const Duration(seconds: 10),
    );
    final response = jsonDecode(encoded);
    return response is Map && response['ok'] == true;
  } on Object {
    return false;
  }
}

/// 设备凭证（新版模块鉴权）：激活响应签发的 device_token 与设备码成对注入，
/// 核心侧模块请求带 X-Device-Token + X-Device-Id 两个头。任一为空 = 整对清除。
/// 与 applyNativeModuleEncKey 配套；桥不可用/超时静默。
/// 返回核心是否确认注入成功（语义同 applyNativeModuleGateToken）。
Future<bool> applyNativeModuleDeviceToken(String token, String deviceId) async {
  try {
    final body = jsonEncode(<String, dynamic>{
      'action': 'module.deviceToken',
      'deviceToken': token,
      'deviceId': deviceId,
    });
    final encoded = await _nativeCallPool.send(
      body,
      const Duration(seconds: 10),
    );
    final response = jsonDecode(encoded);
    return response is Map && response['ok'] == true;
  } on Object {
    return false;
  }
}

/// 强制冲刷原生侧的剧库落盘合并窗。
///
/// 剧库落盘改成合并窗后，连续翻页只落盘一次；切后台/退出/切源前必须冲一次，
/// 否则窗口里待写的快照会随进程一起消失（重启后看不到最后一次变更）。
/// 与用户态无关、不经 _call 的访问锁与 profileEpoch 检查。
///
/// 返回核心是否确认落盘成功：桥不可用 / 超时 / 核心报错（磁盘满等）都算
/// 失败。核心侧对临时故障已有 5 秒退避重试，这里不二次重试，调用方按需
/// 决定后续动作（切后台/退出路径通常只能静默）。
Future<bool> flushNativeCatalogWrites() async {
  try {
    final body = jsonEncode(<String, dynamic>{'action': 'flush'});
    final encoded = await _nativeCallPool.send(
      body,
      const Duration(seconds: 10),
    );
    final response = jsonDecode(encoded);
    return response is Map && response['ok'] == true;
  } on Object {
    // 尽力而为：冲刷失败不打断切后台/退出流程。
    return false;
  }
}

class AppFailure implements Exception {
  AppFailure(this.message, {this.code = ''});
  final String message;
  final String code;
  @override
  String toString() => message;
}

abstract class AppRepository {
  Future<Map<String, dynamic>> lan(
    String command,
    Map<String, dynamic> payload,
  ) async => throw AppFailure('当前环境不支持设备互联');

  /// WebDAV 云备份动作（test/upload/download）。HTTP 请求与备份体解密
  /// 全部在原生核心内完成，payload 平铺 url/username/password/backupPassword/data。
  Future<Map<String, dynamic>> webdav(
    String action,
    Map<String, dynamic> payload,
  ) async => throw AppFailure('当前环境不支持云备份');

  /// 本机代理转发到播放器的实时速率（字节/秒），供播放页状态栏显示。
  /// 默认 0 表示没有数据源（测试替身/纯 Dart 环境不显示网速）。
  Future<int> streamSpeed() async => 0;

  /// 站源账号接口（对齐上游 #280）：模块导出 account 函数即支持。
  /// 默认实现按「不支持」处理，测试替身按需覆写。

  /// 站源账号快照（account('info')）。
  Future<SourceAccount> sourceAccount(String source) async =>
      const SourceAccount();

  /// 取登录滑块验证码（account('captcha')）。
  Future<SliderCaptcha> sourceAccountCaptcha(String source) async =>
      throw AppFailure('当前版本不支持登录此站源');

  /// 提交登录表单（account('login')，payload 含表单字段与验证码轨迹）。
  Future<SourceAccount> sourceAccountLogin(
    String source,
    Map<String, Object?> payload,
  ) async => throw AppFailure('当前版本不支持登录此站源');

  /// 发送短信验证码（account('smscode')，payload 含 number）。
  /// 返回 {valid, retryAfter}；仅声明 smscode 字段的模块用到。
  Future<Map<String, dynamic>> sourceAccountSmsCode(
    String source,
    Map<String, Object?> payload,
  ) async => throw AppFailure('当前版本不支持登录此站源');

  /// 申请扫码登录会话（account('qr')）。
  /// 返回 {token, qrUrl, expiresAt}：qrUrl 是待渲染成二维码的扫码链接。
  Future<Map<String, dynamic>> sourceAccountQr(String source) async =>
      throw AppFailure('当前版本不支持登录此站源');

  /// 轮询扫码结果（account('poll')，payload 含 token）。
  /// 未确认返回 {status}（new/waiting）；确认成功返回登录后的账号快照。
  Future<Object?> sourceAccountPoll(
    String source,
    Map<String, Object?> payload,
  ) async => throw AppFailure('当前版本不支持登录此站源');

  /// 退出登录（account('logout')）。
  Future<SourceAccount> sourceAccountLogout(String source) async =>
      const SourceAccount();

  /// 站源账号数据动作透传（account(command)，command 为模块引擎的驼峰
  /// 数据动作，如 favorites/history/favoriteUpdate）。回执原样交给上层
  /// 解析；默认实现按「不支持」处理。
  Future<Object?> sourceAccountData(
    String source,
    String command,
    Map<String, Object?> payload,
  ) async => throw AppFailure('当前版本不支持此站源账号功能');

  /// 本机安装标识（游客注册的账号名/密码来源）。
  Future<String> installId() async => '';

  /// 确保站源的游客账号已注册并登录：未登录的 guest 源自动注册。
  /// 默认实现不做任何事（非原生核心没有游客注册）。
  Future<SourceAccount> ensureGuestSourceAccount(String source) async =>
      sourceAccount(source);

  Future<PlaybackPlan?> prepareHandoff(
    Drama drama,
    Episode episode, {
    int quality = 0,
  }) => preload(drama, episode, quality: quality);
  Future<void> cancelHandoff() async {}
  Future<ResourceSettings> resourceSettings() async => const ResourceSettings();
  Future<ResourceSettings> saveResourceSettings(
    ResourceSettings settings,
  ) async => throw AppFailure('当前环境不支持资源设置');
  final catalogUpdates = CatalogUpdates();

  /// 详情内存缓存：进过一次的剧二次点按零网络直进；配合 prefetchDetails
  /// 在目录首页加载后预取首屏剧，首次点按也能命中。带 TTL 与在途去重。
  final Map<String, DramaDetail> _detailCache = {};
  final Map<String, DateTime> _detailCacheAt = {};
  final Map<String, Future<DramaDetail>> _detailPending = {};
  static const Duration _detailTtl = Duration(minutes: 30);
  // 真果·鉴官方直链是 15 分钟预签名（X-Amz-Expires=900），30 分钟详情
  // 缓存的后半段必然下发死地址：切集要先花 3s 判死、再走全链重解析。
  // 贵源单独用短 TTL，宁可多拉一次详情，也别把过期地址塞给播放器。
  static const Duration _detailTtlDongpiandi = Duration(minutes: 8);
  static const int _detailCacheLimit = 64;

  String _detailKey(Drama drama) => '${drama.source}|${drama.id}';

  Duration _detailTtlFor(String key) =>
      key.startsWith('$_expensiveDetailSource|')
      ? _detailTtlDongpiandi
      : _detailTtl;

  /// 丢弃该剧的详情缓存：站源偶发空包后强制走一次真实请求。
  /// 磁盘副本也要失效，否则重试会再次命中旧的空/坏结果。
  void invalidateDetail(Drama drama) {
    final key = _detailKey(drama);
    _detailCache.remove(key);
    _detailCacheAt.remove(key);
    unawaited(DetailDiskCache.instance.remove(key));
  }

  /// 子类用包壳方式接入缓存：命中/在途复用，否则走 [fetch] 并落缓存，
  /// 失败与「空集数」都不缓存。测试 fake 直接覆写 detail() 即可绕开缓存。
  ///
  /// 红果 play_info 限流/空包时详情会返回 0 集但它本身是一次「成功」，
  /// 缓存 30 分钟就等于这半小时内从追剧/最近再点这部剧一直「没有视频」。
  Future<DramaDetail> detailCached(
    Drama drama,
    Future<DramaDetail> Function() fetch,
  ) async {
    final key = _detailKey(drama);
    final at = _detailCacheAt[key];
    if (at != null) {
      final cached = _detailCache[key];
      if (DateTime.now().difference(at) >= _detailTtlFor(key) ||
          cached == null ||
          cached.episodes.isEmpty) {
        _detailCache.remove(key);
        _detailCacheAt.remove(key);
      } else {
        return cached;
      }
    }
    // 冷启动后内存为空：先读磁盘副本，命中就能秒进播放，不必等网络详情。
    final cachedJson = await DetailDiskCache.instance.read(key);
    if (cachedJson != null) {
      try {
        final cached = DramaDetail.fromJson(cachedJson);
        if (cached.episodes.isNotEmpty) {
          _detailCache[key] = cached;
          _detailCacheAt[key] = DateTime.now();
          return cached;
        }
      } catch (_) {
        // 坏副本当未命中，走网络并在成功后覆盖。
      }
    }
    final pending = _detailPending[key];
    if (pending != null) return pending;
    final future = fetch().then((result) {
      if (result.episodes.isEmpty) return result;
      _detailCache[key] = result;
      _detailCacheAt[key] = DateTime.now();
      unawaited(DetailDiskCache.instance.write(key, result.toJson()));
      if (_detailCache.length > _detailCacheLimit) {
        final oldest =
            (_detailCacheAt.entries.toList()
                  ..sort((a, b) => a.value.compareTo(b.value)))
                .first
                .key;
        _detailCache.remove(oldest);
        _detailCacheAt.remove(oldest);
      }
      return result;
    });
    _detailPending[key] = future;
    return future.whenComplete(() => _detailPending.remove(key));
  }

  /// 后台预取详情（尽力而为，失败静默）。基类 no-op，由有网络的实现覆写。
  void prefetchDetail(Drama drama) {}
  void prefetchDetails(Iterable<Drama> dramas) {}
  Future<void> cancelPreload() async {}
  Future<PlaybackPlan?> preload(
    Drama drama,
    Episode episode, {
    int quality = 0,
    bool online = false,
  }) async => null;
  Future<void> cancelDanmaku() async {}
  Future<DanmakuPage> danmaku(
    PlaybackPlan plan, {
    required int startMs,
    required int durationMs,
  }) async => throw AppFailure('当前环境不支持弹幕');
  Future<void> cancelCatalog() async {}
  Future<void> cancelSuggestions() async {}
  Future<void> cancelRecommendations() async {}
  Future<void> cancelHomeFeed() async {}

  /// 远端主页板块：整份板块清单来自站点，App 不内置。不支持的源直接抛错，
  /// UI 侧据此降级（退回原有本地浏览）。
  Future<HomeFeed> homeFeed(String source, {bool force = false}) async =>
      throw AppFailure('当前环境不支持主页板块');

  /// 板块完整榜单（点分类进入）：翻页参数由站点 browse 描述驱动。
  Future<CatalogPage> homeSection(
    String source,
    String sectionId, {
    int page = 1,
    bool force = false,
  }) async => throw AppFailure('当前环境不支持主页板块');

  /// 追剧周表（「本周追剧」）：站点 /v1/watch-calendar，按天分组。
  Future<WatchCalendar> watchCalendar(
    String source, {
    bool force = false,
  }) async => throw AppFailure('当前环境不支持追剧周表');
  Future<Drama?> supplementMetadata(Drama drama) async => null;
  Future<CatalogPage> recommendations(
    String genre, {
    bool more = false,
    bool force = false,
  }) async => throw AppFailure('当前环境不支持红果推荐');
  Future<List<RankingBoard>> rankingBoards() async => const [];
  Future<RankingPage> rankings(
    String board, {
    int page = 1,
    bool force = false,
  }) async => throw AppFailure('当前环境不支持榜单');
  Future<LivePage> liveChannels({
    String listId = '',
    List<String> liveUrls = const [],
    bool force = false,
  }) async => throw AppFailure('当前环境不支持直播');

  /// 带 UA/请求头/内联正文的直播订阅通道。基类默认退化成 URL 列表，
  /// 这样所有既有测试仓库无需适配新参数。
  Future<LivePage> liveChannelsWithSources({
    String listId = '',
    List<LiveSourceEntry> liveSources = const [],
    bool force = false,
  }) => liveChannels(
    listId: listId,
    liveUrls: [for (final entry in liveSources) entry.url],
    force: force,
  );

  /// 电子节目单（xmltv）：源只来自 TVBox 的 lives[].epg 或用户手填，因此没有
  /// 配置时不产生任何网络请求，直接返回 [LiveEpg.empty]（UI 静默降级）。
  Future<LiveEpg> liveEpg({
    List<LiveSourceEntry> epgSources = const [],
    List<LiveChannel> channels = const [],
  }) async => LiveEpg.empty;

  Future<List<CatalogCategory>> categories(
    String source, {
    bool force = false,
  }) async => const [CatalogCategory.all];
  bool get supportsSourceManagement => false;

  /// 真果·鉴「仅官方线路」策略下发（见 LocalStore.dongpiandiOfficialOnly）。
  Future<void> setDongpiandiOfficialOnly(bool value) async {}

  /// 全量下发本机自定义站源到 Go 核心（config.source 的 customSources 段）。
  Future<void> setCustomSources(List<CustomSourceSpec> sources) async {}

  Future<SourceStatus> sourceStatus(String source) async =>
      SourceStatus.fromJson({'source': source});
  Future<SourceStatus> startSourceJob(
    String source,
    String operation, {
    Drama? drama,
  }) async => throw AppFailure('当前环境不支持站源管理');
  Future<SourceStatus> cancelSourceJob(String source) async =>
      throw AppFailure('当前环境不支持站源管理');
  Future<List<SearchSuggestion>> suggestions(
    String query, {
    String source = '',
  }) async => const [];
  Future<Map<String, dynamic>> storage() async => {};
  Future<String> downloadDirectory() async =>
      (await storage())['directory'] as String? ?? '';
  Future<void> moveDownloads(String directory) async =>
      throw AppFailure('当前环境不支持迁移');
  Future<int> workLease(String id, String command) async => 0;
  bool get supportsDownloads => false;
  Future<List<DownloadJob>> downloads() async => [];
  Future<int> enqueueDownloads(
    DramaDetail detail,
    List<Episode> episodes, {
    int quality = 0,
  }) async => throw AppFailure('当前环境不支持下载');
  Future<void> controlDownloads(String command, {String id = ''}) async {}

  /// 缓存一集的离线弹幕（下载完成后调用），返回缓存的弹幕条数。
  /// durationMs 为视频时长（毫秒），缺省时核心侧用任务记录的时长兜底。
  Future<int> cacheDownloadDanmaku(String id, {int durationMs = 0}) async =>
      throw AppFailure('当前环境不支持缓存弹幕');
  Future<DownloadBatchResult> controlDownloadBatch(
    String command,
    List<String> ids, {
    Map<String, String> expectedVersions = const {},
  }) async {
    if (expectedVersions.isNotEmpty) throw AppFailure('当前环境不支持校验后清理原分集');
    final completed = <String>[], failures = <String, String>{};
    for (final id in ids.toSet()) {
      try {
        await controlDownloads(command, id: id);
        completed.add(id);
      } catch (error) {
        failures[id] = error.toString();
      }
    }
    return DownloadBatchResult(completed: completed, failures: failures);
  }

  Future<int> updateDownloadCollection(
    DramaDetail detail,
    List<Episode> episodes, {
    int quality = 0,
  }) => enqueueDownloads(detail, episodes, quality: quality);
  Future<PlaybackPlan?> localPlayback(Drama drama, Episode episode) async =>
      null;
  Future<PlaybackPlan> resolveOnline(
    Drama drama,
    Episode episode, {
    int quality = 0,
  }) => resolve(drama, episode, quality: quality);
  Future<void> initialize();
  Future<CatalogPage> catalog(
    String source, {
    int page = 1,
    String query = '',
    String category = '',
    String sort = '',
    bool force = false,
  });
  Future<CatalogPage> cached(String source, {String category = ''});
  Future<String> cover(Drama drama, {bool force = false});

  /// 同步取已解析的封面路径：命中返回本地文件，未命中返回 null。
  /// 基类默认无缓存（测试替身/本地媒体仓库按需覆盖）。
  String? coverPathSync(Drama drama) => null;

  /// 作废同步缓存里的封面路径：文件被清理淘汰后由封面组件错误路径调用，
  /// 下次 cover() 走正常解析重新落盘。
  void evictCoverPath(Drama drama) {}
  Future<DramaDetail> detail(Drama drama);
  Future<PlaybackPlan> resolve(Drama drama, Episode episode, {int quality = 0});
  Future<PlaybackPlan> fallback(PlaybackPlan current);
  Future<PlaybackPlan> selectPlayback(PlaybackPlan current, int route);

  /// 线路面板打开时按需补齐线路表；基类默认直通，测试 fake 无需实现。
  /// force=true 时核心侧跳过「已有官方线且线路≥2」的门槛，每次打开面板
  /// 都向模块要一次全表（模块内部 20 分钟缓存兜住频率，过期票据借此换新）。
  Future<PlaybackPlan> playbackRoutes(
    PlaybackPlan current, {
    bool force = false,
  }) async => current;
  Future<void> cancelPlayback();
  Future<void> release(String session);
}

/// 豆瓣图床 img1-9.doubanio.com 是腾讯 EdgeOne 且开 Bot 管理：Go 引擎
/// （tls-client Chrome 指纹）在手机端被判定为爬虫，返回 ~1KB 的
/// EO_Bot_Ssid JS 挑战页（HTTP 200）而非海报。Dart dart:io HttpClient
/// 是 BoringSSL 指纹（与手机 curl 同族，实测 img9 放行），因此豆瓣条目
/// 的封面在 Dart 侧直接下载，失败再回落 Go 原路兜底。
class DoubanCoverLoader {
  static const _minImageBytes = 4096;
  static final _pending = <String, Future<String>>{};
  static final _failed = <String>{};
  static Directory? _dir;

  static bool handles(String cover) => cover.contains('.doubanio.com');

  static Future<String> load(Drama drama, {bool force = false}) async {
    final url = drama.cover;
    if (!handles(url)) return '';
    if (!force && _failed.contains(url)) return '';
    final existing = _pending[url];
    if (existing != null) return existing;
    final future = _download(url, force: force);
    _pending[url] = future;
    try {
      final result = await future;
      if (result.isEmpty && !force) _failed.add(url);
      return result;
    } finally {
      _pending.remove(url);
    }
  }

  static Future<Directory> _ensureDir() async {
    final cached = _dir;
    if (cached != null) return cached;
    final base = await getTemporaryDirectory();
    final dir = Directory(path.join(base.path, 'douban_covers'));
    if (!await dir.exists()) await dir.create(recursive: true);
    return _dir = dir;
  }

  static Future<String> _download(String url, {bool force = false}) async {
    final file = File(
      path.join(
        (await _ensureDir()).path,
        'db_${url.hashCode.toUnsigned(0x7fffffff)}.jpg',
      ),
    );
    if (!force && await file.exists()) {
      final stat = await file.stat();
      if (stat.size > _minImageBytes) return file.path;
      await file.delete();
    }
    final client = HttpClient()
      ..connectionTimeout = const Duration(seconds: 10);
    try {
      final request = await client.getUrl(Uri.parse(url));
      request.headers.set(
        HttpHeaders.userAgentHeader,
        'Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 (KHTML, like Gecko) '
        'Chrome/150.0.0.0 Mobile Safari/537.36',
      );
      request.headers.set(
        HttpHeaders.refererHeader,
        'https://movie.douban.com/',
      );
      final response = await request.close().timeout(
        const Duration(seconds: 15),
      );
      if (response.statusCode != 200) return '';
      final bytes = await response
          .fold<List<int>>([], (acc, chunk) => acc..addAll(chunk))
          .timeout(const Duration(seconds: 20));
      // 挑战页/空体防御：真海报是几十 KB 的 JPEG（FFD8 开头）
      if (bytes.length < _minImageBytes ||
          bytes.length < 2 ||
          bytes[0] != 0xFF ||
          bytes[1] != 0xD8) {
        return '';
      }
      await file.writeAsBytes(bytes, flush: true);
      return file.path;
    } catch (_) {
      return '';
    } finally {
      client.close(force: true);
    }
  }
}

class NativeRepository extends AppRepository {
  static final _coverDecoder = CoverDecoder();
  NativeRepository({this.background = false});
  final bool background;
  LocalStore? access;
  final _readOwner = DateTime.now().microsecondsSinceEpoch.toString();
  int _readSequence = 0;
  final _activeReads = <String, int>{};

  /// 封面已解析路径的内存表：切分类/回列表时海报组件整批重建，若每次都走
  /// 「方法通道 → 原生查磁盘缓存 → 回路径」的异步往返，等待期间整页占位图
  /// 闪一遍——原生磁盘命中再快也要等一个来回。命中此表时 cover() 用
  /// SynchronousFuture 同步返回，海报当帧直出，配合 Flutter 图片解码缓存
  /// 实现零闪烁。文件被原生/转码清理淘汰时由封面组件错误路径兜底重取。
  final Map<String, String> _coverPathCache = {};

  /// 缓存表所属的用户代目：切用户后同名剧的封面可能不同，整表作废。
  int? _coverPathEpoch;

  static const _coverPathCacheLimit = 4096;

  String _coverPathKey(Drama drama) =>
      '${drama.source}|${drama.id}|${drama.cover}';

  @override
  String? coverPathSync(Drama drama) {
    if (_coverPathEpoch != access?.profileEpoch) {
      _coverPathCache.clear();
      _coverPathEpoch = access?.profileEpoch;
    }
    return _coverPathCache[_coverPathKey(drama)];
  }

  @override
  void evictCoverPath(Drama drama) {
    _coverPathCache.remove(_coverPathKey(drama));
  }

  void _cacheCoverPath(Drama drama, String path) {
    if (path.isEmpty) return;
    if (_coverPathCache.length >= _coverPathCacheLimit) {
      // 路径字符串本身很小，超限直接清表重建：自愈式上限，不做 LRU。
      _coverPathCache.clear();
    }
    _coverPathCache[_coverPathKey(drama)] = path;
  }

  /// 列出运行时 JS 站源模块（<数据目录>/modules）。模块不在安装包里，
  /// 改源只需换模块文件，不必重新发版。
  Future<List<Map<String, dynamic>>> jsModules() async {
    final data = await _call({'action': 'modules'});
    final items = data['items'];
    if (items is! List) return const [];
    return [
      for (final item in items)
        if (item is Map) Map<String, dynamic>.from(item),
    ];
  }

  /// 从本地 zip 安装站源模块，返回模块 id（失败抛异常）。
  Future<String> installJsModule(String zipPath) async {
    final data = await _call({'action': 'installModule', 'command': zipPath});
    return (data['id'] as String?) ?? '';
  }

  /// 安装前预检：返回模块信息（域名/功能/限制级/是否覆盖已装版本）与安装令牌。
  /// [zipPath] / [address] / [indexed] 三选一。
  Future<Map<String, dynamic>> prepareJsModule({
    String? zipPath,
    String? address,
    String? indexed,
  }) async {
    final data = await _call({
      'action': 'prepareModule',
      if (zipPath != null) 'command': zipPath,
      if (address != null) 'address': address,
      if (indexed != null) 'source': indexed,
    });
    return Map<String, dynamic>.from(data);
  }

  /// 凭预检令牌安装（一次性）。
  Future<String> installJsModuleToken(String token) async {
    final data = await _call({'action': 'installModule', 'command': token});
    return (data['id'] as String?) ?? '';
  }

  /// 已安装模块详情（含加载失败原因、是否内置、已装版本）。
  Future<List<Map<String, dynamic>>> jsModuleInfos() async {
    final data = await _call({'action': 'moduleInfos'});
    final items = data['items'];
    if (items is! List) return const [];
    return [
      for (final item in items)
        if (item is Map) Map<String, dynamic>.from(item),
    ];
  }

  /// 在线模块商店条目：内置模块 + 联网索引（联网失败时只有内置项）。
  /// 在线模块商店条目：内置模块 + 联网索引（联网失败时只有内置项，
  /// 失败原因通过 [lastModuleStoreWarning] 读取）。
  Future<List<Map<String, dynamic>>> jsModuleStore() async {
    final data = await _call({'action': 'moduleStore'});
    lastModuleStoreWarning = data['warning'] as String?;
    final items = data['items'];
    if (items is! List) return const [];
    return [
      for (final item in items)
        if (item is Map) Map<String, dynamic>.from(item),
    ];
  }

  /// 最近一次 [jsModuleStore] 的索引拉取失败原因（成功时为空）。
  static String? lastModuleStoreWarning;

  /// 从在线仓库安装/更新一个模块，返回模块 id（失败抛异常）。
  Future<String> installJsModuleOnline(String id) async {
    final data = await _call({'action': 'installModuleOnline', 'command': id});
    return (data['id'] as String?) ?? id;
  }

  /// 从地址安装模块 zip（第三方模块直链，不必上架索引）。
  Future<String> installJsModuleFromAddress(String url) async {
    final data = await _call({
      'action': 'installModuleAddress',
      'command': url,
    });
    return (data['id'] as String?) ?? '';
  }

  /// 卸载一个已安装模块。
  Future<void> uninstallJsModule(String id) async {
    await _call({'action': 'uninstallModule', 'command': id});
  }

  @override
  Future<Map<String, dynamic>> lan(
    String command,
    Map<String, dynamic> payload,
  ) => _call({'action': 'lan', 'command': command, 'lan': payload});

  @override
  Future<Map<String, dynamic>> webdav(
    String action,
    Map<String, dynamic> payload,
  ) => _call({'action': 'webdav', 'command': action, 'webdav': payload});

  @override
  Future<int> streamSpeed() async {
    // 状态栏每秒拉一次：核心算的是本机代理的转发速率，失败就当没有读数，
    // 不抛错打断播放界面。
    try {
      final result = await _call({'action': 'streamStats'});
      return intValue(result['bytesPerSecond']);
    } on Object {
      return 0;
    }
  }

  @override
  Future<PlaybackPlan?> prepareHandoff(
    Drama drama,
    Episode episode, {
    int quality = 0,
  }) async {
    final data = await _read('handoff', {
      'action': 'prepareHandoff',
      'drama': drama.toJson(),
      'chapter': episode.raw,
      'index': episode.number,
      'quality': quality,
      'force': false,
    });
    return PlaybackPlan.fromJson(data);
  }

  @override
  Future<void> cancelHandoff() => _cancelReads('handoff');

  void _adminPermission() {
    if (access != null && (access!.locked || !access!.profile.admin)) {
      throw AppFailure('仅管理员可修改本机资源设置');
    }
  }

  /// 站源账号的权限口径与资源设置一致：锁屏或非管理员一律拒绝，
  /// 避免访客用户借账号动作改动站源会话。
  void _sourceAccountPermission() {
    if (access != null && (access!.locked || !access!.profile.admin)) {
      throw AppFailure('仅管理员可登录或退出站源账号');
    }
  }

  @override
  Future<SourceAccount> sourceAccount(String source) async =>
      SourceAccount.fromJson(
        // info 动作也要带 command：漏传会让模块收到空动作报「未知账号动作」
        // （captcha/login/logout 同款字段都在，唯独这里漏了）。
        await _call({
          'action': 'sourceAccount',
          'source': source,
          'command': 'info',
        }),
      );

  @override
  Future<SliderCaptcha> sourceAccountCaptcha(String source) async {
    _sourceAccountPermission();
    return SliderCaptcha.fromJson(
      await _call({
        'action': 'sourceAccount',
        'source': source,
        'command': 'captcha',
      }),
    );
  }

  @override
  Future<SourceAccount> sourceAccountLogin(
    String source,
    Map<String, Object?> payload,
  ) async {
    _sourceAccountPermission();
    return SourceAccount.fromJson(
      await _call({
        'action': 'sourceAccount',
        'source': source,
        'command': 'login',
        'account': payload,
      }),
    );
  }

  @override
  Future<Map<String, dynamic>> sourceAccountSmsCode(
    String source,
    Map<String, Object?> payload,
  ) async {
    _sourceAccountPermission();
    final result = await _call({
      'action': 'sourceAccount',
      'source': source,
      'command': 'smscode',
      'account': payload,
    });
    return Map<String, dynamic>.from(result as Map);
  }

  @override
  Future<Map<String, dynamic>> sourceAccountQr(String source) async {
    _sourceAccountPermission();
    final result = await _call({
      'action': 'sourceAccount',
      'source': source,
      'command': 'qr',
    });
    return Map<String, dynamic>.from(result as Map);
  }

  @override
  Future<Object?> sourceAccountPoll(
    String source,
    Map<String, Object?> payload,
  ) async {
    _sourceAccountPermission();
    final result = await _call({
      'action': 'sourceAccount',
      'source': source,
      'command': 'poll',
      'account': payload,
    });
    // 未确认回执是 {status}；确认成功是账号快照（Map），原样交给上层区分。
    return result;
  }

  @override
  Future<SourceAccount> sourceAccountLogout(String source) async {
    _sourceAccountPermission();
    return SourceAccount.fromJson(
      await _call({
        'action': 'sourceAccount',
        'source': source,
        'command': 'logout',
      }),
    );
  }

  @override
  Future<Object?> sourceAccountData(
    String source,
    String command,
    Map<String, Object?> payload,
  ) async {
    _sourceAccountPermission();
    // 数据动作（favorites/history 等）回执由模块 accountParse 解析好原样
    // 返回：{items: [...]}；上层按动作自行取字段。
    return _call({
      'action': 'sourceAccount',
      'source': source,
      'command': command,
      'account': payload,
    });
  }

  @override
  Future<String> installId() async =>
      (await _call({'action': 'installId'}))['id'] as String? ?? '';

  /// 游客注册的在途去重：同一站源并发触发时共享同一个 Future，
  /// 避免重复注册把模块端的限频打爆。
  final _guestLogins = <String, Future<SourceAccount>>{};

  @override
  Future<SourceAccount> ensureGuestSourceAccount(String source) async {
    _sourceAccountPermission();
    final pending = _guestLogins[source];
    if (pending != null) return pending;
    late final Future<SourceAccount> future;
    future = _ensureGuestSourceAccount(source).whenComplete(() {
      // 完成后摘表；期间若被并发覆盖（理论上不会），保留最新的。
      if (identical(_guestLogins[source], future)) {
        _guestLogins.remove(source);
      }
    });
    _guestLogins[source] = future;
    return future;
  }

  /// 游客注册流程：查当前账号 → 已登录或非 guest 直接返回 → 取安装标识 →
  /// 先注册（已存在则转登录）→ 注册/登录要过滑块验证码，验证码失败自动
  /// 重试（最多 3 次）。
  Future<SourceAccount> _ensureGuestSourceAccount(String source) async {
    final current = await sourceAccount(source);
    if (current.loggedIn || !current.guest) return current;
    final id = (await installId()).trim();
    if (!RegExp(r'^[0-9a-f]{32}$').hasMatch(id)) {
      throw AppFailure('设备号无效');
    }
    try {
      final registered = await _guestAccount(source, 'register', id);
      if (registered.loggedIn) return registered;
    } catch (failure) {
      // 模块端报「已存在/已注册」说明这台设备注册过：转登录复用旧号。
      if (!_guestAccountExists(failure)) rethrow;
    }
    return _guestAccount(source, 'login', id);
  }

  /// 游客注册/登录：账号名与密码都用安装标识，验证码失败（「安全验证」/
  /// 「验证码」字样）自动换一张重试，最多 3 次。
  Future<SourceAccount> _guestAccount(
    String source,
    String command,
    String id,
  ) async {
    final scene = command == 'register' ? 'register' : 'login';
    for (var attempt = 0; attempt < 3; attempt++) {
      final captcha = await _guestCaptcha(source, scene);
      final track = await solveSliderCaptcha(captcha);
      try {
        return SourceAccount.fromJson(
          await _call({
            'action': 'sourceAccount',
            'source': source,
            'command': command,
            'account': {
              'identifier': id,
              'password': id,
              'captchaId': captcha.id,
              'track': track.toJson(),
            },
          }),
        );
      } catch (failure) {
        if (attempt == 2 || !_guestCaptchaFailure(failure)) rethrow;
      }
    }
    throw AppFailure('安全验证失败');
  }

  /// 取游客场景的滑块验证码（scene 告诉模块按注册还是登录口径发码）。
  Future<SliderCaptcha> _guestCaptcha(String source, String scene) async =>
      SliderCaptcha.fromJson(
        await _call({
          'action': 'sourceAccount',
          'source': source,
          'command': 'captcha',
          'account': {'scene': scene},
        }),
      );

  bool _guestCaptchaFailure(Object failure) {
    final message = '$failure';
    return message.contains('安全验证') || message.contains('验证码');
  }

  bool _guestAccountExists(Object failure) {
    final message = '$failure';
    return message.contains('已存在') ||
        message.contains('已注册') ||
        message.contains('重复') ||
        message.contains('占用');
  }

  @override
  Future<ResourceSettings> resourceSettings() async {
    _adminPermission();
    return ResourceSettings.fromJson(
      await _call({'action': 'resourceSettings'}),
    );
  }

  @override
  Future<ResourceSettings> saveResourceSettings(
    ResourceSettings settings,
  ) async {
    _adminPermission();
    return ResourceSettings.fromJson(
      await _call({
        'action': 'saveResourceSettings',
        'settings': settings.toJson(),
      }),
    );
  }

  Future<Map<String, dynamic>> _read(
    String scope,
    Map<String, dynamic> input,
  ) async {
    final sequence = ++_readSequence;
    _activeReads[scope] = sequence;
    try {
      return await _call({
        ...input,
        'session': '$_readOwner:$scope',
        'sequence': sequence,
      });
    } finally {
      if (_activeReads[scope] == sequence) _activeReads.remove(scope);
    }
  }

  Future<void> _cancelReads(String prefix) async {
    final reads = _activeReads.entries
        .where((entry) => entry.key.startsWith(prefix))
        .toList();
    await Future.wait(
      reads.map((entry) async {
        try {
          await _call({
            'action': 'cancelRead',
            'session': '$_readOwner:${entry.key}',
            'sequence': entry.value,
          });
        } catch (_) {}
      }),
    );
  }

  @override
  Future<void> cancelDanmaku() => _cancelReads('danmaku');

  @override
  Future<void> cancelPreload() => _cancelReads('preload');

  @override
  Future<PlaybackPlan?> preload(
    Drama drama,
    Episode episode, {
    int quality = 0,
    bool online = false,
  }) async => PlaybackPlan.fromJson(
    await _read('preload', {
      'action': 'preload',
      'drama': drama.toJson(),
      'chapter': episode.raw,
      'index': episode.number,
      'quality': quality,
      'force': online,
    }),
  );

  @override
  Future<DanmakuPage> danmaku(
    PlaybackPlan plan, {
    required int startMs,
    required int durationMs,
  }) async {
    _authorize('hongguo');
    // 本地播放也支持弹幕：核心侧会给本地计划挂会话（离线缓存优先，
    // 没缓存回落在线模块），这里只要求会话与弹幕标识齐全。
    if (plan.session.isEmpty || plan.danmakuId.isEmpty) {
      throw AppFailure('本集暂不支持弹幕');
    }
    return DanmakuPage.fromJson(
      await _read('danmaku', {
        'action': 'danmaku',
        'playbackSession': plan.session,
        'startMs': startMs,
        'durationMs': durationMs,
      }),
      episodeId: plan.danmakuId,
      startMs: startMs,
      durationMs: durationMs,
    );
  }

  @override
  Future<void> cancelCatalog() => _cancelReads('catalog-');
  @override
  Future<void> cancelSuggestions() => _cancelReads('suggest');
  @override
  Future<void> cancelRecommendations() => _cancelReads('recommendations-');
  @override
  Future<void> cancelHomeFeed() async {
    await _cancelReads('homeFeed-');
    await _cancelReads('homeCalendar-');
  }

  @override
  Future<HomeFeed> homeFeed(String source, {bool force = false}) async {
    final json = await _read('homeFeed-$source', {
      'action': 'homeFeed',
      'source': source,
      'force': force,
    });
    final feed = HomeFeed.fromJson(json);
    if (feed.sections.isNotEmpty) {
      prefetchDetails(feed.sections.first.items.take(12));
    }
    return feed;
  }

  @override
  Future<CatalogPage> homeSection(
    String source,
    String sectionId, {
    int page = 1,
    bool force = false,
  }) async {
    final result = CatalogPage.fromJson(
      await _read('homeSection-$sectionId-$page', {
        'action': 'homeSection',
        'source': source,
        'category': sectionId,
        'page': page,
        'force': force,
      }),
    );
    if (page == 1 && result.items.isNotEmpty) {
      prefetchDetails(result.items.take(12));
    }
    return result;
  }

  @override
  Future<WatchCalendar> watchCalendar(
    String source, {
    bool force = false,
  }) async => WatchCalendar.fromJson(
    await _read('homeCalendar-$source', {
      'action': 'homeCalendar',
      'source': source,
      'force': force,
    }),
  );

  @override
  Future<CatalogPage> recommendations(
    String genre, {
    bool more = false,
    bool force = false,
  }) async {
    _authorize('hongguo');
    final result = CatalogPage.fromJson(
      await _read('recommendations-$genre', {
        'action': 'recommendations',
        'category': genre,
        'command': more ? 'more' : '',
        'force': force,
      }),
    );
    // 推荐首屏同理预取详情：点卡零网络等待。
    if (!more && result.items.isNotEmpty) {
      _prefetchQueue.clear();
      prefetchDetails(result.items.take(12));
    }
    return result;
  }

  @override
  Future<Drama?> supplementMetadata(Drama drama) async {
    if (!(drama.source == 'hongguo' && drama.onlineDate.isEmpty ||
        drama.source == 'huangdou' &&
            (drama.heat.isEmpty || drama.vipStatus == null))) {
      return null;
    }
    final result = await _read('metadata', {
      'action': 'metadata',
      'drama': drama.toJson(),
    });
    return Drama.fromJson(Map<String, dynamic>.from(result['drama'] as Map));
  }

  @override
  bool get supportsSourceManagement => true;

  @override
  Future<void> setDongpiandiOfficialOnly(bool value) async {
    await _call({'action': 'dongpiandi.officialOnly', 'officialOnly': value});
  }

  @override
  Future<void> setCustomSources(List<CustomSourceSpec> sources) async {
    await applyNativeSourceConfig({
      'customSources': [for (final source in sources) source.toPayload()],
    });
  }

  @override
  Future<List<RankingBoard>> rankingBoards() async {
    final result = await _call({'action': 'rankingBoards'});
    return [
          for (final row in result['items'] as List? ?? [])
            RankingBoard.fromJson(Map<String, dynamic>.from(row as Map)),
        ]
        .where(
          (board) =>
              SourceSite.isRankingOnly(board.source) ||
              SourceSite.isAvailable(board.source),
        )
        .toList();
  }

  @override
  Future<RankingPage> rankings(
    String board, {
    int page = 1,
    bool force = false,
  }) async => RankingPage.fromJson(
    await _call({
      'action': 'rankings',
      'board': board,
      'page': page,
      'force': force,
    }),
  );

  @override
  Future<LivePage> liveChannels({
    String listId = '',
    List<String> liveUrls = const [],
    bool force = false,
  }) async => LivePage.fromJson(
    await _call({
      'action': 'live.channels',
      'listId': listId,
      'liveUrls': liveUrls,
      'force': force,
    }),
  );

  @override
  Future<LivePage> liveChannelsWithSources({
    String listId = '',
    List<LiveSourceEntry> liveSources = const [],
    bool force = false,
  }) async => LivePage.fromJson(
    await _call({
      'action': 'live.channels',
      'listId': listId,
      'liveUrls': const <String>[],
      'liveSources': [for (final entry in liveSources) entry.toPayload()],
      'force': force,
    }),
  );

  @override
  Future<LiveEpg> liveEpg({
    List<LiveSourceEntry> epgSources = const [],
    List<LiveChannel> channels = const [],
  }) async {
    if (epgSources.isEmpty || channels.isEmpty) return LiveEpg.empty;
    return LiveEpg.fromJson(
      await _call({
        'action': 'live.epg',
        'liveEpg': [for (final entry in epgSources) entry.toPayload()],
        'epgChannels': [
          for (final channel in channels)
            <String, dynamic>{
              'name': channel.name,
              if (channel.tvgId.isNotEmpty) 'tvgId': channel.tvgId,
            },
        ],
      }),
    );
  }

  @override
  Future<SourceStatus> sourceStatus(String source) async =>
      SourceStatus.fromJson(
        await _call({'action': 'sourceStatus', 'source': source}),
      );

  @override
  Future<SourceStatus> startSourceJob(
    String source,
    String operation, {
    Drama? drama,
  }) async {
    _authorize(source);
    if (drama != null && drama.source != source) throw AppFailure('站源与剧集不匹配');
    final epoch = access?.profileEpoch;
    await BackgroundDownloads.ensureStarted();
    if (epoch != access?.profileEpoch) throw AppFailure('用户已切换，请重新操作');
    return SourceStatus.fromJson(
      await _call({
        'action': 'sourceJob',
        'source': source,
        'command': operation,
        if (drama != null) 'drama': drama.toJson(),
      }),
    );
  }

  @override
  Future<SourceStatus> cancelSourceJob(String source) async =>
      SourceStatus.fromJson(
        await _call({'action': 'cancelSourceJob', 'source': source}),
      );

  void _authorize(String source, {bool download = false}) {
    // 豆瓣是榜单专用源：不注册 provider、不进站源菜单，因此
    // SourceSite.isAvailable('douban') 恒为 false。榜单封面（cover）等
    // 只读请求必须在此放行，否则豆瓣条目恒抛「当前版本不包含此站源」，
    // 榜单与首页轮播的豆瓣卡全部落到失败态（只显示重试图标）。
    // 豆瓣没有播放/下载链路（点击走同名搜索），无需校验用户源权限。
    if (SourceSite.isRankingOnly(source)) return;
    if (!SourceSite.authorized(source)) {
      throw AppFailure('当前版本不包含此站源');
    }
    if (access == null) return;
    if (access!.locked ||
        !access!.allowsSource(source) ||
        download && !access!.canDownload) {
      throw AppFailure('当前用户没有此操作权限');
    }
  }

  void _downloadPermission() {
    if (access != null && (access!.locked || !access!.canDownload)) {
      throw AppFailure('当前用户仅支持在线观看');
    }
  }

  @override
  Future<List<SearchSuggestion>> suggestions(
    String query, {
    String source = '',
  }) async {
    if (source == 'dongpiandi') {
      // 真果·鉴站内搜索建议（/v1/suggest，带直达播放目标）。
      final result = await _read('suggest', {
        'action': 'suggest',
        'source': source,
        'query': query,
      });
      return (result['items'] as List? ?? [])
          .whereType<Map>()
          .map(
            (item) => SearchSuggestion.fromJson(
              item.map((key, value) => MapEntry(key.toString(), value)),
            ),
          )
          .toList();
    }
    _authorize('hongguo');
    final result = await _read('suggestions', {
      'action': 'suggestions',
      // 词库固定来自红果：必须显式带 source，否则引擎按空源查不到模块，
      // 搜索建议恒为空列表（真果·鉴分支已带 source，此处对齐）。
      'source': 'hongguo',
      'query': query,
    });
    return (result['items'] as List? ?? [])
        .whereType<String>()
        .map((label) => SearchSuggestion(label: label))
        .toList();
  }

  @override
  Future<String> downloadDirectory() async {
    _downloadPermission();
    return (await _call({'action': 'downloadDirectory'}))['directory']
            as String? ??
        '';
  }

  @override
  Future<Map<String, dynamic>> storage() async {
    _downloadPermission();
    return _call({'action': 'storage'});
  }

  @override
  Future<void> moveDownloads(String directory) async {
    _downloadPermission();
    if (access != null && !access!.profile.admin) {
      throw AppFailure('仅管理员可更改下载目录');
    }
    await BackgroundDownloads.ensureStarted();
    await workLease('storage', 'start');
    try {
      await _call({'action': 'moveDownloads', 'directory': directory});
    } finally {
      await workLease('storage', 'end');
    }
  }

  @override
  Future<int> workLease(String id, String command) async => intValue(
    (await _call({
      'action': 'workLease',
      'jobId': id,
      'command': command,
    }))['count'],
  );
  int _playbackSequence = DateTime.now().microsecondsSinceEpoch;
  // 下载列表轮询缓存：(核心回传的内容指纹, 上一次解析出来的完整列表)。
  // 指纹未变时核心不回 jobs，这里直接复用上次结果，避免每 2 秒重建整张列表。
  (String, List<DownloadJob>) _downloadCache = ('', const []);
  List<DownloadJob> _visibleDownloads = const [];

  Future<Map<String, dynamic>> _call(Map<String, dynamic> input) async {
    try {
      final action = input['action'] as String;
      final unrestricted =
          {
            'initialize',
            'release',
            'cancelPlayback',
            'cancelRead',
            'updateSystemProxy',
          }.contains(action) ||
          action == 'workLease' && input['command'] == 'end' ||
          action == 'lan' &&
              {
                'stop',
                'respond',
                'cancel',
                'disconnect',
              }.contains(input['command']);
      final epoch = access?.profileEpoch;
      if (!unrestricted && access?.locked == true) throw AppFailure('请先解锁当前用户');
      if (action == 'rankings') {
        final source = RankingBoard.sourceForID(input['board'] as String);
        // 榜单专用源（豆瓣）只读参考数据：榜单读取放行，不受站源可用性
        // 约束，但跟随访问锁；其余站源照常 _authorize。
        if (SourceSite.isRankingOnly(source)) {
          if (access?.locked ?? false) {
            throw AppFailure('当前用户没有此操作权限');
          }
        } else {
          _authorize(source);
        }
      }
      if (action == 'recommendations' ||
          action == 'cachedRecommendations' ||
          action == 'suggestions' ||
          action == 'danmaku') {
        _authorize('hongguo');
      }
      if ({
        'catalog',
        'cached',
        'categories',
        'sourceStatus',
        'sourceJob',
        'cancelSourceJob',
      }.contains(action)) {
        _authorize(input['source'] as String);
      }
      if ({
        'cover',
        'prepareCover',
        'detail',
        'metadata',
        'resolve',
        'preload',
        'prepareHandoff',
        'enqueueDownloads',
        'localPlayback',
      }.contains(action)) {
        _authorize(
          (input['drama'] as Map)['source'] as String,
          download: action == 'enqueueDownloads' || action == 'localPlayback',
        );
      }
      // 站源使用统计：目录/详情/播放/搜索（搜索与目录共用 catalog 动作）等
      // 真实用到模块的请求各记一次，按天匿名汇总上报（见 usage_stats.dart）。
      if (_usageCountedActions.contains(action)) {
        UsageStats.recordSource(
          input['source'] as String? ??
              (input['drama'] as Map?)?['source'] as String?,
        );
      }
      if (!unrestricted &&
          {
            'downloads',
            'controlDownloads',
            'controlDownloadBatch',
            'cacheDownloadDanmaku',
            'storage',
            'downloadDirectory',
            'moveDownloads',
            'workLease',
          }.contains(action)) {
        _downloadPermission();
      }
      // 「无下载权限」不是「地址必须重解析」：旧实现把 force 注进每次
      // resolve，绕过 Go 侧 5 分钟的解析缓存，受限用户每次切集/恢复都
      // 重跑全链（数秒~十几秒）。下载权限已在上面的动作白名单里校验，
      // 播放解析只按调用方显式传入的 force（用户主动刷新/换清晰度）走。
      // 真正需要重新签发的路径由各方法显式传 force（如 online 预载）。
      final body = jsonEncode(input);
      final pool = (action == 'cover' || action == 'prepareCover')
          ? _coverCallPool
          : _nativeCallPool;
      final encoded = await pool.send(
        body,
        Duration(
          seconds: action == 'moveDownloads'
              ? 620
              // 整集弹幕逐页拉取（页间限速），给足两分钟。
              : action == 'cacheDownloadDanmaku'
              ? 130
              : action == 'danmaku'
              ? 15
              : action == 'preload'
              ? 20
              // 封面：核心侧单次下载 10s、地址补齐 15s，最坏 35s 内必有结果。
              // 原来统一 70s 会让「卡住的封面」把 12 个 worker 占满一分钟，
              // 后续新卡片只能排队——用户看到的就是「新图标一直不出现」。
              : (action == 'cover' || action == 'prepareCover')
              ? 40
              : 70,
        ),
        label: action,
      );
      final response = jsonDecode(encoded) as Map<String, dynamic>;
      if (response['ok'] != true) {
        throw AppFailure(
          response['error'] as String? ?? '读取失败，请重试',
          code: response['code'] as String? ?? '',
        );
      }
      final data = response['data'];
      if (!unrestricted && epoch != access?.profileEpoch) {
        if (data is Map && data['session'] is String) {
          await release(data['session'] as String);
        }
        if (action == 'workLease' && input['command'] == 'start') {
          await workLease(input['jobId'] as String, 'end');
        }
        throw AppFailure('用户已切换，请重新操作');
      }
      return data is Map ? Map<String, dynamic>.from(data) : {};
    } on AppFailure {
      rethrow;
    } on TimeoutException {
      if (input['session'] is String &&
          input['sequence'] is int &&
          {
            'catalog',
            'categories',
            'suggestions',
            'recommendations',
            'metadata',
            'danmaku',
            'preload',
            'prepareHandoff',
          }.contains(input['action'])) {
        unawaited(
          _call({
            'action': 'cancelRead',
            'session': input['session'],
            'sequence': input['sequence'],
          }).catchError((Object _) => <String, dynamic>{}),
        );
      }
      throw AppFailure('站源响应超时，请重试');
    } catch (error) {
      throw AppFailure('本地核心加载失败，请使用完整安装包重新安装（$error）');
    }
  }

  @override
  Future<void> initialize() async {
    final directory = await getApplicationSupportDirectory();
    // 可重建缓存（封面/剧库/榜单/直播清单）单独落到系统缓存目录：用户在
    // 系统设置里「清除缓存」能一次清干净，空间紧张时也由系统自行回收，
    // 不会连带清掉下载、追剧、设置这些真正的用户数据。
    final cache = await _cacheDirectoryOrNull();
    await _call({
      'action': 'initialize',
      'directory': directory.path,
      'cache': ?cache,
    });
    if (!background) await BackgroundDownloads.prepare();
    if (!background) {
      SystemProxyMonitor.start((value) async {
        await _call({'action': 'updateSystemProxy', 'systemProxy': value});
      });
    }
  }

  /// 系统缓存目录（Android 是 getCacheDir，Windows 是 LOCALAPPDATA 下的
  /// cache）：只放封面/剧库/榜单这类可重建的缓存。取不到就返回 null，
  /// 原生侧会回落到数据目录，行为与旧版一致。
  Future<String?> _cacheDirectoryOrNull() async {
    try {
      final directory = await getApplicationCacheDirectory();
      if (directory.path.isEmpty) return null;
      return directory.path;
    } catch (_) {
      return null;
    }
  }

  @override
  Future<List<CatalogCategory>> categories(
    String source, {
    bool force = false,
  }) async {
    final result = await _read('categories-$source', {
      'action': 'categories',
      'source': source,
      'force': force,
    });
    return [
      for (final row in result['items'] as List? ?? const [])
        CatalogCategory.fromJson(Map<String, dynamic>.from(row as Map)),
    ];
  }

  @override
  Future<CatalogPage> cached(String source, {String category = ''}) async {
    final result = CatalogPage.fromJson(
      await _call({'action': 'cached', 'source': source, 'category': category}),
    );
    // 冷启动/切分类常走磁盘缓存直显（catalog() 不会被调），
    // 这里同样预取首屏剧详情，保证点卡零网络等待。
    if (result.items.isNotEmpty) {
      _prefetchQueue.clear();
      prefetchDetails(result.items.take(12));
    }
    return result;
  }

  /// 同步命中必须从非 async 函数返回：async 函数里 return
  /// SynchronousFuture 会被异步包装，FutureBuilder 首帧仍拿到 waiting、
  /// 占位图闪一帧，同步性就白做了。
  @override
  Future<String> cover(Drama drama, {bool force = false}) {
    if (!force) {
      final cached = coverPathSync(drama);
      if (cached != null) return SynchronousFuture<String>(cached);
    }
    return _cover(drama, force: force);
  }

  Future<String> _cover(Drama drama, {required bool force}) async {
    final epoch = access?.profileEpoch;
    // 豆瓣条目：Dart 直下（EdgeOne 对 Go 指纹不友好），失败回落 Go 原路。
    if (DoubanCoverLoader.handles(drama.cover)) {
      final doubanPath = await DoubanCoverLoader.load(drama, force: force);
      if (doubanPath.isNotEmpty) {
        _authorize(drama.source);
        if (epoch != access?.profileEpoch) {
          throw AppFailure('用户已切换，请重新操作');
        }
        _cacheCoverPath(drama, doubanPath);
        return doubanPath;
      }
    }
    final result = await _call({
      'action': 'cover',
      'drama': drama.toJson(),
      'force': force,
    });
    final file = result['path'] as String? ?? '';
    if (file.isEmpty) throw AppFailure('海报暂不可用');
    if (result['heic'] != true) {
      _cacheCoverPath(drama, file);
      return file;
    }
    final converted = await _coverDecoder.convert(
      file,
      () => _call({'action': 'prepareCover', 'drama': drama.toJson()}),
      force: force,
      // 屏幕渲染走前台仓库，预取/巡检走 background 仓库——后台任务排在
      // 未启动队列尾部，保证当前屏幕上的 HEIC 海报优先转码
      priority: !background,
    );
    _authorize(drama.source);
    if (epoch != access?.profileEpoch) throw AppFailure('用户已切换，请重新操作');
    _cacheCoverPath(drama, converted);
    return converted;
  }

  @override
  Future<DramaDetail> detail(Drama drama) async =>
      _detail(drama, background: false);

  /// [background] = true 供后台预取使用：原生侧把该请求的失败记进独立冷却表，
  /// 不污染前台冷却——预取被上游限流时，用户点播同源剧不会被自己的预取卡住。
  /// 缓存键与 TTL 与前台完全一致，预取到的详情仍能被前台点按直接命中。
  ///
  /// 授权放在入口而不是只靠 `_call` 内部的动作白名单：详情有 30min 的本地
  /// 缓存，命中缓存时根本不会发请求，若只在 `_call` 校验，关掉站源后仍能
  /// 读到该剧的缓存详情（与目录/封面/下载的拒绝口径不一致）。这里提前拒绝，
  /// 受限源未开启时预取也不会去打扰它。
  Future<DramaDetail> _detail(Drama drama, {required bool background}) async {
    _authorize(drama.source);
    return detailCached(drama, () async {
      return DramaDetail.fromJson(
        await _call(buildDetailInput(drama, background: background)),
      );
    });
  }

  final _prefetchQueue = <Drama>[];
  bool _prefetchPumping = false;

  @override
  void prefetchDetail(Drama drama) => prefetchDetails([drama]);

  @override
  void prefetchDetails(Iterable<Drama> dramas) {
    // 真果·鉴详情会按分集数并发 resolve + 全量兑换官方票据（13 集实测
    // ~3s、74 集 ~15s，另有后台补兑）。一次预取 12 部会把站点限流闸门
    // 打满，连带用户真正点开的那部剧也拿不到官方线、还要等 60s 冷却。
    // 贵源最多排 2 部，其余靠点卡时现取。
    var expensive =
        _detailPending.keys
            .where((key) => key.startsWith('$_expensiveDetailSource|'))
            .length +
        _prefetchQueue
            .where((drama) => drama.source == _expensiveDetailSource)
            .length;
    for (final drama in dramas) {
      final key = _detailKey(drama);
      if (_detailCache.containsKey(key) || _detailPending.containsKey(key)) {
        continue;
      }
      if (drama.source == _expensiveDetailSource) {
        if (expensive >= _expensiveDetailPrefetchLimit) continue;
        expensive++;
      }
      _prefetchQueue.add(drama);
    }
    _pumpPrefetch();
  }

  /// 串行预取队列：不打爆桥与上游站源；失败静默，
  /// 真点按时启动页会正常走网络并给出错误 UI。
  void _pumpPrefetch() {
    if (_prefetchPumping) return;
    _prefetchPumping = true;
    unawaited(() async {
      try {
        while (_prefetchQueue.isNotEmpty) {
          final drama = _prefetchQueue.removeAt(0);
          try {
            // 走后台标记：预取的失败（429/403）只进独立冷却表，
            // 不污染前台冷却，用户点播同源剧不会被预取卡住。
            await _detail(drama, background: true);
          } catch (_) {}
        }
      } finally {
        _prefetchPumping = false;
      }
    }());
  }

  @override
  Future<CatalogPage> catalog(
    String source, {
    int page = 1,
    String query = '',
    String category = '',
    String sort = '',
    bool force = false,
  }) async {
    final result = CatalogPage.fromJson(
      await _read('catalog-$source', {
        'action': 'catalog',
        'source': source,
        'page': page,
        'query': query,
        'category': category,
        'sort': sort,
        'force': force,
      }),
    );
    // 目录首页加载完即预取首屏剧详情（搜索结果不预取）：
    // 用户点卡时详情大概率已在缓存，进播放零网络等待。
    if (page == 1 && query.isEmpty && result.items.isNotEmpty) {
      _prefetchQueue.clear();
      prefetchDetails(result.items.take(12));
    }
    return result;
  }

  @override
  Future<PlaybackPlan> resolve(
    Drama drama,
    Episode episode, {
    int quality = 0,
  }) async => PlaybackPlan.fromJson(
    await _call({
      'action': 'resolve',
      'drama': drama.toJson(),
      'chapter': episode.raw,
      'index': episode.number,
      'quality': quality,
      'sequence': ++_playbackSequence,
    }),
  );
  @override
  Future<PlaybackPlan> fallback(PlaybackPlan current) async =>
      PlaybackPlan.fromJson(
        await _call({
          'action': 'fallback',
          'session': current.session,
          'sequence': ++_playbackSequence,
        }),
      );
  @override
  Future<PlaybackPlan> selectPlayback(PlaybackPlan current, int route) async =>
      PlaybackPlan.fromJson(
        await _call({
          'action': 'selectPlayback',
          'session': current.session,
          'route': route,
          'sequence': ++_playbackSequence,
        }),
      );
  @override
  Future<PlaybackPlan> playbackRoutes(
    PlaybackPlan current, {
    bool force = false,
  }) async {
    final data = await _call({
      'action': 'routes',
      'session': current.session,
      'force': force,
    });
    return current.withRoutes(
      routeIndex: intValue(data['routeIndex']),
      routeCount: intValue(data['routeCount']) > 0
          ? intValue(data['routeCount'])
          : current.routeCount,
      routeLabels: (data['routeLabels'] as List? ?? const [])
          .map((label) => label?.toString() ?? '')
          .toList(),
      routeOfficial: (data['routeOfficial'] as List? ?? const [])
          .map((flag) => flag == true)
          .toList(),
    );
  }

  @override
  Future<void> cancelPlayback() async {
    await _call({'action': 'cancelPlayback', 'sequence': ++_playbackSequence});
  }

  @override
  bool get supportsDownloads => access?.canDownload ?? true;

  @override
  Future<List<DownloadJob>> downloads() async {
    final result = await _call({
      'action': 'downloads',
      'since': _downloadCache.$1,
    });
    final jobs = result['jobs'];
    if (jobs is List) {
      _downloadCache = (
        result['fingerprint'] as String? ?? '',
        jobs
            .whereType<Map>()
            .map(
              (value) => DownloadJob.fromJson(Map<String, dynamic>.from(value)),
            )
            .toList(),
      );
    }
    final visible = _downloadCache.$2
        .where(
          (job) =>
              SourceSite.isAvailable(job.drama.source) &&
              (access == null || access!.allowsSource(job.drama.source)),
        )
        .toList();
    final previous = _visibleDownloads;
    if (visible.length == previous.length &&
        visible.indexed.every(
          (entry) => identical(entry.$2, previous[entry.$1]),
        )) {
      return previous;
    }
    return _visibleDownloads = List.unmodifiable(visible);
  }

  @override
  Future<int> enqueueDownloads(
    DramaDetail detail,
    List<Episode> episodes, {
    int quality = 0,
  }) async {
    _authorize(detail.drama.source, download: true);
    final epoch = access?.profileEpoch;
    await BackgroundDownloads.ensureStarted();
    if (epoch != access?.profileEpoch) throw AppFailure('用户已切换，请重新操作');
    final result = await _call({
      'action': 'enqueueDownloads',
      'drama': detail.drama.toJson(),
      'quality': quality,
      'entries': episodes
          .map((episode) => {'chapter': episode.raw, 'index': episode.number})
          .toList(),
    });
    return intValue(result['added']);
  }

  @override
  Future<int> updateDownloadCollection(
    DramaDetail detail,
    List<Episode> episodes, {
    int quality = 0,
  }) async {
    _authorize(detail.drama.source, download: true);
    final epoch = access?.profileEpoch;
    await BackgroundDownloads.ensureStarted();
    if (epoch != access?.profileEpoch) throw AppFailure('用户已切换，请重新操作');
    final result = await _call({
      'action': 'enqueueDownloads',
      'force': true,
      'drama': detail.drama.toJson(),
      'quality': quality,
      'entries': episodes
          .map((episode) => {'chapter': episode.raw, 'index': episode.number})
          .toList(),
    });
    return intValue(result['added']);
  }

  @override
  Future<DownloadBatchResult> controlDownloadBatch(
    String command,
    List<String> ids, {
    Map<String, String> expectedVersions = const {},
  }) async {
    _downloadPermission();
    final epoch = access?.profileEpoch;
    if (ids.isEmpty || ids.length > 500) throw AppFailure('每批请选择 1 至 500 个任务');
    final visible = (await downloads()).map((job) => job.id).toSet();
    if (ids.any((id) => !visible.contains(id))) {
      throw AppFailure('部分任务已删除或当前用户无权操作，请刷新');
    }
    if (command == 'resume') await BackgroundDownloads.ensureStarted();
    if (epoch != access?.profileEpoch) throw AppFailure('用户已切换，请重新操作');
    return DownloadBatchResult.fromJson(
      await _call({
        'action': 'controlDownloadBatch',
        'command': command,
        'jobIds': ids,
        if (expectedVersions.isNotEmpty) 'expectedVersions': expectedVersions,
      }),
    );
  }

  @override
  Future<void> controlDownloads(String command, {String id = ''}) async {
    _downloadPermission();
    if (command == 'resume' || command == 'resumeAll') {
      await BackgroundDownloads.ensureStarted();
    }
    if (access != null && !access!.profile.admin) {
      final visible = await downloads();
      if (command == 'pauseAll' || command == 'resumeAll') {
        for (final job in visible.where(
          (job) => command == 'pauseAll' ? job.active : job.resumable,
        )) {
          await _call({
            'action': 'controlDownloads',
            'command': command == 'pauseAll' ? 'pause' : 'resume',
            'jobId': job.id,
          });
        }
        return;
      }
      if (!visible.any((job) => job.id == id)) {
        throw AppFailure('当前用户没有此下载任务权限');
      }
    }
    await _call({
      'action': 'controlDownloads',
      'command': command,
      'jobId': id,
    });
  }

  @override
  Future<PlaybackPlan?> localPlayback(Drama drama, Episode episode) async {
    final result = await _call({
      'action': 'localPlayback',
      'drama': drama.toJson(),
      'index': episode.number,
    });
    if ((result['url'] as String? ?? '').isEmpty) return null;
    return PlaybackPlan.fromJson(result);
  }

  @override
  Future<int> cacheDownloadDanmaku(String id, {int durationMs = 0}) async {
    _downloadPermission();
    final result = await _call({
      'action': 'cacheDownloadDanmaku',
      'jobId': id,
      if (durationMs > 0) 'durationMs': durationMs,
    });
    return intValue(result['count']);
  }

  @override
  Future<PlaybackPlan> resolveOnline(
    Drama drama,
    Episode episode, {
    int quality = 0,
  }) async => PlaybackPlan.fromJson(
    await _call({
      'action': 'resolve',
      'drama': drama.toJson(),
      'chapter': episode.raw,
      'index': episode.number,
      'quality': quality,
      'force': true,
      'sequence': ++_playbackSequence,
    }),
  );

  @override
  Future<void> release(String session) async {
    if (session.isEmpty) {
      return;
    }
    try {
      await _call({'action': 'release', 'session': session});
    } catch (_) {}
  }
}
