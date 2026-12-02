import 'dart:convert';
import 'dart:io';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';

import 'custom_sources.dart';
import 'error_text.dart';
import 'floating_card.dart';
import 'live_source_entry.dart';
import 'local_store.dart';
import 'tvbox_config.dart';

class TvboxImportOutcome {
  const TvboxImportOutcome({
    required this.sitesAdded,
    required this.liveUrlsAdded,
    required this.skippedSites,
    required this.errors,
    this.unreachableSites = const [],
  });

  final int sitesAdded;
  final int liveUrlsAdded;
  final int skippedSites;
  final List<String> errors;

  /// 导入预检判定为失联、默认未导入的站点名单（名称 + 原因）。
  /// 用户可在导入摘要里看到，需要时逐个手动添加。
  final List<String> unreachableSites;

  String get summary {
    final parts = <String>[
      '已导入 $sitesAdded 个站源、$liveUrlsAdded 个直播源',
    ];
    if (skippedSites > 0) parts.add('跳过 $skippedSites 个已存在或超限');
    if (unreachableSites.isNotEmpty) {
      parts.add('失联 ${unreachableSites.length} 个未导入');
    }
    if (errors.isNotEmpty) parts.add('${errors.length} 项失败');
    return parts.join('，');
  }
}

/// 直播订阅的去重键：普通订阅用 URL；内联条目（TVBox 的 channels 正文）的
/// URL 只是配置内序号，必须连正文一起比，否则不同配置会互相吞掉。
String _liveEntryKey(LiveSourceEntry entry) {
  if (!entry.isInline) return entry.url;
  var hash = 0;
  for (final unit in entry.payload.codeUnits) {
    hash = (hash * 31 + unit) & 0x7fffffff;
  }
  return '${entry.url}#$hash';
}

/// 执行导入计划：逐条登记自定义站源 → 一次全量下发 Go 核心 → 合并直播订阅。
/// [publish] 由调用方提供（repository.setCustomSources），便于测试替换。
/// [fetchExt] 用于下载 XBPQ 规则文件（ext 是网址的站点），默认复用
/// [fetchTvboxConfig]，测试可注入替身。
/// [probe] 为导入预检：并发探测站点活性，失联源默认不导入。默认 null
/// 不预检（测试与本地文件导入保持零网络依赖），UI 导入入口显式传
/// [probeTvboxSites] 开启；测试可注入替身。
Future<TvboxImportOutcome> applyTvboxImport({
  required LocalStore store,
  required Future<void> Function(List<CustomSourceSpec> sources) publish,
  required TvboxImportPlan plan,
  TvboxConfigFetcher fetchExt = fetchTvboxConfig,
  TvboxSiteProber? probe,
}) async {
  final errors = <String>[];
  final existing = <String>{
    for (final source in store.customSources) source.url,
  };
  var sitesAdded = 0;
  var skippedSites = 0;
  final addedIds = <String>[];
  final unreachableSites = <String>[];

  // 导入预检：只对「地址即站点」的源做活性探测（MacCMS 接口、XBPQ 规则）。
  // drpy 脚本源的 url 是脚本分发地址，脚本下载本身已验证可得性，站点活性
  // 留给站源管理页的批量检测，这里不拦。
  final TvboxSiteProber? prober = probe;
  final probeTargets = prober == null
      ? const <TvboxSite>[]
      : plan.sites
          .where((site) =>
              site.script.isEmpty &&
              site.scriptUrl.isEmpty &&
              looksLikeTvboxUrl(site.url))
          .toList();
  final probeResults = <String, TvboxSiteProbe>{};
  if (prober != null && probeTargets.isNotEmpty) {
    probeResults.addAll(await prober(probeTargets));
  }

  for (var i = 0; i < plan.sites.length; i++) {
    final rawSite = plan.sites[i];
    // XBPQ 站点的 ext 是规则文件地址：先下载规则再入库；失败跳过该条。
    TvboxSite site = rawSite;
    if (site.extUrl.isNotEmpty) {
      try {
        site = await _resolveXbpqExtSite(site, fetchExt);
      } on TvboxConfigException catch (error) {
        errors.add('${site.name}：${error.message}');
        skippedSites++;
        continue;
      } on Object catch (error) {
        errors.add('${site.name}：下载规则文件失败：$error');
        skippedSites++;
        continue;
      }
    }
    // drpy 站点的 ext 是脚本地址：先下载脚本再入库；失败跳过该条。
    if (site.scriptUrl.isNotEmpty) {
      try {
        var body = (await fetchExt(site.scriptUrl)).trim();
        // 下载正文可能是 base64 编码的脚本（TVBox 常见做法）：解出后入库。
        final decoded = TvboxConfigParser.drpyDecodeBase64Script(body);
        if (decoded != null) body = decoded;
        if (body.isEmpty || !_scriptHasPhase(body)) {
          throw const TvboxConfigException('下载的 drpy 脚本没有可识别的环节函数');
        }
        if (body.length > 256 * 1024) {
          throw const TvboxConfigException('drpy 脚本超过 256KB 上限');
        }
        site = TvboxSite(
          name: site.name,
          url: site.url,
          category: site.category,
          typeId: site.typeId,
          headers: site.headers,
          script: body,
          section: site.section,
        );
      } on TvboxConfigException catch (error) {
        errors.add('${site.name}：${error.message}');
        skippedSites++;
        continue;
      } on Object catch (error) {
        errors.add('${site.name}：下载 drpy 脚本失败：$error');
        skippedSites++;
        continue;
      }
    }
    if (existing.contains(site.url)) {
      skippedSites++;
      continue;
    }
    // 预检判定失联：默认不导入，记入名单供摘要展示；用户想要可手动添加。
    final probeResult = probeResults[site.url];
    if (probeResult != null && probeResult.state == TvboxProbeState.unreachable) {
      unreachableSites.add('${site.name}：${probeResult.reason}');
      skippedSites++;
      continue;
    }
    if (store.customSources.length >= CustomSourceSpec.maxSources) {
      errors.add('自定义站源已达 ${CustomSourceSpec.maxSources} 个上限');
      skippedSites += plan.sites.length - i;
      break;
    }
    try {
      await store.addCustomSource(
        name: site.name,
        url: site.url,
        category: site.category,
        typeId: site.typeId,
        headers: site.headers,
        localPackage: plan.localPackage,
        rule: site.rule,
        script: site.script,
        section: site.section,
      );
      addedIds.add(CustomSourceSpec.idFor(site.url));
      existing.add(site.url);
      sitesAdded++;
    } catch (error) {
      errors.add('${site.name}：$error');
    }
  }
  if (sitesAdded > 0) {
    try {
      await publish(store.customSources);
    } catch (error) {
      // 下发核心失败必须回滚本地：否则用户重试时全部被判「已存在」跳过，
      // 留下的是一批核心并不认识的站源。
      for (final id in addedIds) {
        try {
          await store.removeCustomSource(id);
        } catch (_) {
          // 单条回滚失败不阻断其它条目。
        }
      }
      sitesAdded = 0;
      errors.add('站源下发核心失败，已回滚本次导入：$error');
    }
  }

  var liveUrlsAdded = 0;
  if (plan.liveSources.isNotEmpty) {
    final before = store.liveSourceEntries;
    // 内联条目的 url 是 inline:N（按配置内序号生成），不同配置必然撞键：
    // 只用 url 去重会把新配置的内嵌频道静默丢掉。内联条目改按「url + 正文」。
    final seen = <String>{for (final entry in before) _liveEntryKey(entry)};
    final merged = <LiveSourceEntry>[...before];
    for (final entry in plan.liveSources) {
      final key = _liveEntryKey(entry);
      if (seen.contains(key)) continue;
      seen.add(key);
      merged.add(entry);
    }
    if (merged.length > before.length) {
      try {
        await store.setLiveSourceEntries(merged);
        liveUrlsAdded = merged.length - before.length;
      } catch (error) {
        errors.add('直播源保存失败：$error');
      }
    }
  }

  return TvboxImportOutcome(
    sitesAdded: sitesAdded,
    liveUrlsAdded: liveUrlsAdded,
    skippedSites: skippedSites,
    errors: errors,
    unreachableSites: unreachableSites,
  );
}

/// 站点活性预检的判定档位。
enum TvboxProbeState {
  /// 可达：主页能抓到且有实质内容。
  reachable,

  /// 存疑：能连上但页面像发布页/空壳/跳转页，照常导入，摘要里不拦。
  dubious,

  /// 失联：连不上、超时或被明确拒绝，默认不导入。
  unreachable,
}

/// 单个站点的预检结果。
class TvboxSiteProbe {
  const TvboxSiteProbe({required this.state, this.reason = ''});

  final TvboxProbeState state;
  final String reason;
}

/// 站点活性预检函数签名：输入待测站点列表，返回按 url 索引的结果。
typedef TvboxSiteProber = Future<Map<String, TvboxSiteProbe>> Function(
    List<TvboxSite> sites);

/// 发布页/跳转页特征：域名过期后常见「站点导航」「发布页」「Redirecting」。
const List<String> _probeLandingMarkers = [
  '发布页',
  '站点导航',
  'redirecting',
  '域名发布',
  '永久地址',
];

/// 批量探测站点活性：并发 [concurrency] 路，每站最多等 [timeout]。
/// 判定口径与真实源冒烟一致：HTTP 200 且正文 >500 字节为可达；
/// 200 但命中发布页特征或正文过小为存疑；其余（超时/连接失败/4xx/5xx）
/// 为失联。只读前 64KB，避免大页面拖慢探测。
Future<Map<String, TvboxSiteProbe>> probeTvboxSites(
  List<TvboxSite> sites, {
  int concurrency = 8,
  Duration timeout = const Duration(seconds: 10),
}) async {
  final results = <String, TvboxSiteProbe>{};
  var cursor = 0;
  Future<void> worker(int _) async {
    while (cursor < sites.length) {
      final site = sites[cursor++];
      results[site.url] = await _probeSite(site, timeout);
    }
  }

  await Future.wait(
    List.generate(concurrency.clamp(1, sites.length), worker),
  );
  return results;
}

Future<TvboxSiteProbe> _probeSite(TvboxSite site, Duration timeout) async {
  final uri = Uri.tryParse(site.url.trim());
  if (uri == null ||
      uri.host.isEmpty ||
      (uri.scheme != 'http' && uri.scheme != 'https')) {
    return const TvboxSiteProbe(state: TvboxProbeState.unreachable, reason: '地址无效');
  }
  final client = HttpClient()
    ..connectionTimeout = timeout
    ..userAgent = _configUserAgents.first;
  try {
    final request = await client
        .getUrl(uri)
        .timeout(timeout)
        .catchError((Object _) => throw const HttpException('连接失败'));
    request.headers.set(HttpHeaders.acceptHeader, '*/*');
    final response = await request.close().timeout(timeout);
    if (response.statusCode < 200 || response.statusCode >= 400) {
      return TvboxSiteProbe(
        state: TvboxProbeState.unreachable,
        reason: 'HTTP ${response.statusCode}',
      );
    }
    // 只读前 64KB 判定内容形态，读完即走。
    final chunks = <int>[];
    await for (final chunk in response.timeout(timeout)) {
      chunks.addAll(chunk);
      if (chunks.length >= 64 * 1024) break;
    }
    final text = utf8.decode(chunks, allowMalformed: true);
    if (text.length < 500) {
      return const TvboxSiteProbe(
        state: TvboxProbeState.dubious,
        reason: '页面内容过少',
      );
    }
    final lower = text.toLowerCase();
    for (final marker in _probeLandingMarkers) {
      if (lower.contains(marker.toLowerCase())) {
        return TvboxSiteProbe(
          state: TvboxProbeState.dubious,
          reason: '疑似发布页/跳转页',
        );
      }
    }
    return const TvboxSiteProbe(state: TvboxProbeState.reachable);
  } on Object catch (error) {
    return TvboxSiteProbe(
      state: TvboxProbeState.unreachable,
      reason: error is HttpException ? '连接失败' : '超时或网络错误',
    );
  } finally {
    client.close(force: true);
  }
}

/// 下载 XBPQ 规则文件并解析成规则 JSON；规则带「主页url」时覆盖站点地址。
/// 解析失败抛 [TvboxConfigException]（文案可直接展示给用户）。
Future<TvboxSite> _resolveXbpqExtSite(
  TvboxSite site,
  TvboxConfigFetcher fetchExt,
) async {
  final body = await fetchExt(site.extUrl);
  final text = body.trim();
  if (!text.startsWith('{')) {
    throw const TvboxConfigException('规则文件不是 JSON 对象');
  }
  Object? decoded;
  try {
    decoded = jsonDecode(text);
  } catch (_) {
    throw const TvboxConfigException('规则文件不是有效的 JSON');
  }
  if (decoded is! Map) {
    throw const TvboxConfigException('规则文件不是 JSON 对象');
  }
  final ruleMap = Map<String, dynamic>.from(decoded);
  if (!TvboxConfigParser.hasXbpqRuleKeys(ruleMap)) {
    throw const TvboxConfigException('规则文件不是可识别的 XBPQ 规则');
  }
  // 规则里的「主页url」比 ext 地址的 origin 更准确，能拿到就覆盖。
  final homeUrl = (ruleMap['主页url'] ?? '').toString().trim();
  final uri = Uri.tryParse(homeUrl);
  final url = uri != null &&
          uri.host.isNotEmpty &&
          (uri.scheme == 'http' || uri.scheme == 'https')
      ? homeUrl
      : site.url;
  return TvboxSite(
    name: site.name,
    url: url,
    category: site.category,
    typeId: site.typeId,
    headers: site.headers,
    rule: jsonEncode(ruleMap),
    // 重建时保留分区覆盖：与 drpy 重建路径同口径，避免字段静默丢失。
    section: site.section,
  );
}

/// 判断脚本正文是否包含 drpy 环节特征（与解析侧的判定保持一致）：
/// 函数风格环节定义、规则对象定义（var rule = {...}）或 base64 编码脚本。
bool _scriptHasPhase(String text) {
  if (TvboxConfigParser.drpyDecodeBase64Script(text) != null) return true;
  return text.contains('function home') ||
      text.contains('function category') ||
      text.contains('function search') ||
      text.contains('function detail') ||
      text.contains('function play') ||
      text.contains('function init') ||
      RegExp(r'var\s+rule\s*=').hasMatch(text);
}

/// 拉取配置正文的注入点：测试用替身替代真实网络。
typedef TvboxConfigFetcher = Future<String> Function(String url);

/// 输入框里是一行 TVBox 接口地址（而不是已粘贴的 JSON 正文）。
bool looksLikeTvboxUrl(String text) {
  final lower = text.trim().toLowerCase();
  return lower.startsWith('http://') || lower.startsWith('https://');
}

/// 判断地址是否像直播订阅链接（m3u / m3u8 / txt 后缀）。
/// 这类地址无需拉取解析，可直接按单条直播源导入。
bool looksLikeLiveSubscriptionUrl(String url) {
  final uri = Uri.tryParse(url.trim());
  if (uri == null ||
      uri.host.isEmpty ||
      (uri.scheme != 'http' && uri.scheme != 'https')) {
    return false;
  }
  final path = uri.path.toLowerCase();
  return path.endsWith('.m3u') ||
      path.endsWith('.m3u8') ||
      path.endsWith('.txt');
}

/// 智能回落之一：把单个直播订阅链接包装成单条直播源的导入计划。
TvboxImportPlan? liveSubscriptionPlan(String url, {bool localPackage = false}) {
  if (!looksLikeLiveSubscriptionUrl(url)) return null;
  return TvboxImportPlan(
    liveSources: [LiveSourceEntry(url: url.trim())],
    notices: const [
      TvboxNotice('订阅链接', '识别为直播订阅，按单条直播源导入'),
    ],
    localPackage: localPackage,
  );
}

/// 智能回落之二：把单个 http(s) 地址包装成单站点导入计划（CMS 根地址，
/// 名字默认取 host，分类默认短剧类、可在预览区切换）。
/// [notice] 非空时写入计划提示（如「拉取失败，已按站点根地址离线添加」）。
TvboxImportPlan? cmsSitePlan(
  String url, {
  String category = 'shortDrama',
  String section = '',
  TvboxNotice? notice,
  bool localPackage = false,
}) {
  final trimmed = url.trim();
  final uri = Uri.tryParse(trimmed);
  if (uri == null ||
      uri.host.isEmpty ||
      (uri.scheme != 'http' && uri.scheme != 'https')) {
    return null;
  }
  return TvboxImportPlan(
    sites: [
      TvboxSite(
        name: uri.host,
        url: CustomSourceSpec.normalizeUrl(trimmed),
        category: category,
        section: section,
      ),
    ],
    notices: [
      notice ?? TvboxNotice(uri.host, '识别为 CMS 站点，按单站点导入'),
    ],
    localPackage: localPackage,
  );
}

const int _maxConfigBytes = 8 * 1024 * 1024;

/// TVBox 接口大多是静态 JSON，任何 UA 均可，但部分站点会拦非浏览器 UA；
/// 先按移动端浏览器 UA 取，失败再按 TVBox 常用的 okhttp UA 重试一次。
const List<String> _configUserAgents = [
  'Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 '
      '(KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36',
  'okhttp/3.12.11',
];

/// 从 TVBox 接口地址拉取配置正文；失败抛 [TvboxConfigException]（文案可直接展示）。
Future<String> fetchTvboxConfig(String url) async {
  final uri = Uri.tryParse(url.trim());
  if (uri == null ||
      uri.host.isEmpty ||
      (uri.scheme != 'http' && uri.scheme != 'https')) {
    throw const TvboxConfigException('请填写 http 或 https 开头的 TVBox 接口地址');
  }
  Object? failure;
  for (final agent in _configUserAgents) {
    try {
      return await _fetchConfigText(uri, agent);
    } on TvboxConfigException catch (error) {
      failure = error;
    } on Object catch (error) {
      failure = TvboxConfigException('拉取失败：$error');
    }
  }
  throw failure is TvboxConfigException
      ? failure
      : const TvboxConfigException('拉取配置失败，请检查网络或地址');
}

Future<String> _fetchConfigText(Uri uri, String agent) async {
  final client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 8)
    ..userAgent = agent;
  try {
    final request = await client
        .getUrl(uri)
        .timeout(const Duration(seconds: 10));
    request.headers.set(
      HttpHeaders.acceptHeader,
      'application/json, text/plain, */*',
    );
    final response = await request
        .close()
        .timeout(const Duration(seconds: 12));
    if (response.statusCode != 200) {
      throw TvboxConfigException('地址返回 HTTP ${response.statusCode}');
    }
    final bytes = <int>[];
    await for (final chunk in response.timeout(const Duration(seconds: 20))) {
      bytes.addAll(chunk);
      if (bytes.length > _maxConfigBytes) {
        throw const TvboxConfigException('配置超过 8MB，已中止拉取');
      }
    }
    final text = utf8
        .decode(bytes, allowMalformed: true)
        .replaceFirst('\uFEFF', '')
        .trim();
    if (text.isEmpty) {
      throw const TvboxConfigException('地址返回了空内容');
    }
    if (text.startsWith('<')) {
      throw const TvboxConfigException('该地址返回的是网页，可能已失效或需要登录');
    }
    return text;
  } finally {
    client.close(force: true);
  }
}

/// 本地配置文件包的读取结果；用户取消返回 null。
class TvboxConfigFile {
  const TvboxConfigFile({required this.name, required this.content});

  final String name;
  final String content;
}

typedef TvboxConfigFileLoader = Future<TvboxConfigFile?> Function();

/// 默认实现：系统文件选择器挑一个 .json/.txt 配置包，按 UTF-8 读正文。
/// 走 SAF 选文件，不需要存储权限。
Future<TvboxConfigFile?> pickTvboxConfigFile() async {
  final file = await FilePicker.pickFile(
    dialogTitle: '选择 TVBox 配置文件',
    type: FileType.custom,
    allowedExtensions: const ['json', 'txt', 'conf', 'config'],
  );
  if (file == null) return null;
  final bytes = await file.readAsBytes();
  final text = utf8
      .decode(bytes, allowMalformed: true)
      .replaceFirst('\uFEFF', '');
  if (text.trim().isEmpty) {
    throw const TvboxConfigException('这个文件是空的');
  }
  return TvboxConfigFile(name: file.name, content: text);
}

/// 粘贴 TVBox 配置 JSON / 填写接口地址 / 选本地配置包 → 解析预览 →
/// 用户确认后返回导入计划。输入不是 TVBox 配置时智能回落：
/// 单个 m3u/m3u8/txt 订阅链接按单条直播源导入，单个 http(s) 地址按
/// CMS 站点根地址导入（拉取失败也能离线添加）。
Future<TvboxImportPlan?> showTvboxImportDialog(
  BuildContext context, {
  TvboxConfigFetcher fetcher = fetchTvboxConfig,
  TvboxConfigFileLoader fileLoader = pickTvboxConfigFile,
}) {
  return showFloatingDialog<TvboxImportPlan>(
    context: context,
    barrierLabel: '添加站源 / 直播订阅',
    width: 460,
    title: const Text('添加站源 / 直播订阅'),
    actions: const [],
    content: _TvboxImportBody(fetcher: fetcher, fileLoader: fileLoader),
  );
}

/// 输入框的 controller 由对话框自身持有，避免弹窗退出动画期间提前 dispose。
class _TvboxImportBody extends StatefulWidget {
  const _TvboxImportBody({required this.fetcher, required this.fileLoader});

  final TvboxConfigFetcher fetcher;
  final TvboxConfigFileLoader fileLoader;

  @override
  State<_TvboxImportBody> createState() => _TvboxImportBodyState();
}

class _TvboxImportBodyState extends State<_TvboxImportBody> {
  final TextEditingController _controller = TextEditingController();
  TvboxImportPlan? _plan;
  String? _error;
  bool _busy = false;

  /// 本次解析的来源是本地配置文件包（导入后归「本地类」）。
  bool _sourceIsLocal = false;
  String? _localFileName;

  /// 智能回落的来源地址：非空表示当前计划由单条订阅 / 单个站点识别而来，
  /// 预览区据此显示分类选择器（切换时按该地址重建计划）。
  String? _fallbackUrl;

  /// 单站点回落计划当前选中的内容分类。
  String _fallbackCategory = 'shortDrama';

  /// 单站点回落计划当前选中的界面分区：''（按内容分类归类）或
  /// 'huangguo'（强制黄果类分区），与站源管理页「修改分类」口径一致。
  String _fallbackSection = '';

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  Future<void> _parse() async {
    if (_busy) return;
    final text = _controller.text.trim();
    if (!looksLikeTvboxUrl(text)) {
      _applyParsed(text);
      return;
    }
    // 直播订阅链接（m3u/m3u8/txt）无需拉取解析，直接按单条直播源导入。
    final live = liveSubscriptionPlan(text, localPackage: _sourceIsLocal);
    if (live != null) {
      setState(() {
        _busy = false;
        _plan = live;
        _fallbackUrl = text;
        _error = null;
        _sourceIsLocal = false;
        _localFileName = null;
      });
      return;
    }
    setState(() {
      _busy = true;
      _plan = null;
      _error = null;
    });
    try {
      final body = await widget.fetcher(text);
      if (!mounted) return;
      _busy = false;
      // 传入来源地址：XBPQ 站点的 ext 为相对路径时按它解析成绝对地址。
      _applyParsed(body, baseUrl: text);
      if (_plan == null) {
        // 取回的内容不是 TVBox 配置（常见于直接填 CMS 接口地址）：
        // 按输入地址回落为单站点导入。
        final fallback = cmsSitePlan(
          text,
          category: _fallbackCategory,
          notice: const TvboxNotice(
            '接口地址',
            '取回的内容不是 TVBox 配置，已按站点根地址识别',
          ),
        );
        if (fallback != null) {
          _plan = fallback;
          _fallbackUrl = text;
          _fallbackSection = '';
          _error = null;
        }
      }
      if (mounted) setState(() {});
    } on TvboxConfigException catch (error) {
      if (!mounted) return;
      // 拉取失败：回落为 CMS 站点根地址离线添加（离线也能加）。
      final fallback = cmsSitePlan(
        text,
        category: _fallbackCategory,
        notice: TvboxNotice(
          '拉取失败',
          '${error.message}，已按站点根地址离线添加',
        ),
      );
      setState(() {
        _busy = false;
        if (fallback != null) {
          _plan = fallback;
          _fallbackUrl = text;
          _fallbackSection = '';
          _error = null;
        } else {
          _plan = null;
          _fallbackUrl = null;
          _error = error.message;
        }
      });
    } on Object catch (error) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _plan = null;
        _fallbackUrl = null;
        _error = '拉取配置失败：$error';
      });
    }
  }

  Future<void> _pickFile() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _plan = null;
      _error = null;
    });
    try {
      final file = await widget.fileLoader();
      if (!mounted) return;
      if (file == null) {
        setState(() => _busy = false);
        return;
      }
      _busy = false;
      _sourceIsLocal = true;
      _localFileName = file.name;
      _fallbackUrl = null;
      _controller.clear();
      _applyParsed(file.content);
    } on TvboxConfigException catch (error) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _plan = null;
        _error = error.message;
      });
    } on Object catch (error) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _plan = null;
        _error = '读取文件失败：${friendlyError(error)}';
      });
    }
  }

  void _applyParsed(String text, {String baseUrl = ''}) {
    try {
      _plan = TvboxConfigParser.parse(
        text,
        localPackage: _sourceIsLocal,
        baseUrl: baseUrl,
      );
      _fallbackUrl = null;
      _error = null;
    } on TvboxConfigException catch (error) {
      // 不是 TVBox 配置：智能回落为单条直播订阅 / 单个 CMS 站点。
      final live = liveSubscriptionPlan(text, localPackage: _sourceIsLocal);
      final fallback = live ??
          cmsSitePlan(
            text,
            category: _fallbackCategory,
            localPackage: _sourceIsLocal,
          );
      if (fallback != null) {
        _plan = fallback;
        _fallbackUrl = text;
        _error = null;
      } else {
        _plan = null;
        _fallbackUrl = null;
        _error = error.message;
      }
    }
    if (mounted) setState(() {});
  }

  /// 单站点回落计划：预览区切换内容分类时按当前来源地址重建计划。
  /// 选「黄果类」只改界面分区，底层内容类型保持当前 [_fallbackCategory]
  /// 不变，与站源管理页「修改分类」的口径一致。
  void _setFallbackCategory(String category) {
    final url = _fallbackUrl;
    if (url == null) return;
    final section = category == 'huangguo' ? 'huangguo' : '';
    final effectiveCategory =
        category == 'huangguo' ? _fallbackCategory : category;
    final plan = cmsSitePlan(url, category: effectiveCategory, section: section);
    if (plan != null) {
      setState(() {
        _plan = plan;
        _fallbackCategory = effectiveCategory;
        _fallbackSection = section;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final plan = _plan;
    final notices = plan?.notices ?? const <TvboxNotice>[];
    return SingleChildScrollView(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Text(
            '粘贴 TVBox 配置 JSON 或接口地址可批量导入站源与直播订阅；也可以只填'
            '单个 CMS 站点地址或 m3u/m3u8/txt 直播订阅链接，会自动识别。'
            '支持 csp_XBPQ 规则站源（ext 内联规则或规则文件网址，导入时自动下载）'
            '与 drpy 脚本站源（ext 内联脚本或脚本网址，导入时自动下载）。'
            '本地配置包的站源会单独归入「本地类」。爬虫 jar 与其它 csp_ 类站点会自动跳过。',
            style: TextStyle(fontSize: 12),
          ),
          const SizedBox(height: 10),
          TextField(
            key: const ValueKey('tvbox-import-input'),
            controller: _controller,
            maxLines: 6,
            minLines: 3,
            decoration: const InputDecoration(
              hintText: 'TVBox 配置 JSON / 接口地址 / CMS 站点 / 直播订阅链接',
              border: OutlineInputBorder(),
              isDense: true,
            ),
            onChanged: (_) {
              // 手动改输入 = 不再是本地包来源，重置归类标记。
              final stale = _plan != null ||
                  _error != null ||
                  _sourceIsLocal ||
                  _localFileName != null;
              if (stale) {
                setState(() {
                  _plan = null;
                  _error = null;
                  _sourceIsLocal = false;
                  _localFileName = null;
                  _fallbackUrl = null;
                });
              }
            },
          ),
          if (_localFileName != null)
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: Text(
                '来源：本地配置包 $_localFileName（站源导入后归「本地类」）',
                key: const ValueKey('tvbox-import-local-source'),
                style: const TextStyle(fontSize: 11),
              ),
            ),
          const SizedBox(height: 8),
          Row(
            children: [
              TextButton.icon(
                key: const ValueKey('tvbox-import-pick-file'),
                onPressed: _busy ? null : _pickFile,
                icon: const Icon(Icons.folder_open, size: 18),
                label: const Text('打开本地配置包'),
              ),
              const Spacer(),
              TextButton(
                key: const ValueKey('tvbox-import-parse'),
                onPressed: _busy ? null : _parse,
                child: _busy
                    ? const SizedBox(
                        width: 14,
                        height: 14,
                        child: CircularProgressIndicator(strokeWidth: 2),
                      )
                    : const Text('解析配置'),
              ),
            ],
          ),
          if (_error != null)
            Text(
              _error!,
              key: const ValueKey('tvbox-import-error'),
              style: TextStyle(
                color: Theme.of(context).colorScheme.error,
                fontSize: 12,
              ),
            ),
          if (plan != null) ...[
            Text(
              '可导入：${plan.sites.length} 个站源 · '
              '${plan.liveSources.length} 个直播源',
              key: const ValueKey('tvbox-import-summary'),
              style: const TextStyle(fontWeight: FontWeight.w600),
            ),
            // 单站点回落：识别出的站点默认归短剧类，这里允许改分类。
            // 选项与站源管理页「修改分类」对齐：三种内容类型 + 黄果类分区。
            if (_fallbackUrl != null &&
                plan.sites.length == 1 &&
                plan.liveSources.isEmpty)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: SegmentedButton<String>(
                  key: const ValueKey('tvbox-import-fallback-category'),
                  segments: [
                    for (final item in [
                      ...CustomSourceSpec.categories,
                      'huangguo',
                    ])
                      ButtonSegment(
                        value: item,
                        label: Text(CustomSourceSpec.categoryLabel(item)),
                      ),
                  ],
                  selected: {
                    _fallbackSection == 'huangguo'
                        ? 'huangguo'
                        : plan.sites.first.category,
                  },
                  onSelectionChanged: (value) =>
                      _setFallbackCategory(value.first),
                ),
              ),
            if (plan.isEmpty)
              const Padding(
                padding: EdgeInsets.only(top: 6),
                child: Text(
                  '没有可导入的内容，请查看下方跳过原因。',
                  style: TextStyle(fontSize: 12),
                ),
              ),
            for (final site in plan.sites.take(5))
              Text('站点 · ${site.name} · ${site.url}',
                  style: const TextStyle(fontSize: 11)),
            if (plan.sites.length > 5)
              Text('……另有 ${plan.sites.length - 5} 个站点',
                  style: const TextStyle(fontSize: 11)),
            for (final entry in plan.liveSources.take(3))
              Text('直播 · ${entry.displayLabel}',
                  style: const TextStyle(fontSize: 11)),
            if (plan.liveSources.length > 3)
              Text('……另有 ${plan.liveSources.length - 3} 条直播订阅',
                  style: const TextStyle(fontSize: 11)),
            if (notices.isNotEmpty) ...[
              const SizedBox(height: 8),
              Text('跳过 / 提示 ${notices.length} 项',
                  style: const TextStyle(fontSize: 12)),
              for (final notice in notices.take(6))
                Text('${notice.label}：${notice.reason}',
                    style: const TextStyle(fontSize: 11)),
              if (notices.length > 6)
                Text('……另有 ${notices.length - 6} 项',
                    style: const TextStyle(fontSize: 11)),
            ],
          ],
          const SizedBox(height: 12),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: [
              TextButton(
                onPressed: () => Navigator.of(context).pop(),
                child: const Text('取消'),
              ),
              const SizedBox(width: 8),
              FilledButton(
                key: const ValueKey('tvbox-import-confirm'),
                onPressed: plan == null || plan.isEmpty
                    ? null
                    : () => Navigator.of(context).pop(plan),
                child: const Text('添加'),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
