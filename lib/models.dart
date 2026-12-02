import 'dart:convert';

import 'app_build.dart';

enum SourceCategory {
  shortDrama,
  video,
  adult,

  /// 本地配置文件包（手机里的 TVBox .json/.txt 离线导入）专属分区：
  /// 只做界面归类，下发给 Go 核心的 category 仍是解析出的真实内容类型
  /// （核心只认短剧/视频/成人三枚举，不新增本地档）。
  local,
}

class SourceSite {
  const SourceSite(
    this.id,
    this.name,
    this.description, {
    this.categoryOverride,
    this.classKeyOverride,
  });
  final String id;
  final String name;
  final String description;

  /// 自定义站源（`custom-<hash>`）的运行时分类覆盖；官方源恒为 null。
  final SourceCategory? categoryOverride;

  /// 自定义站源的界面分区覆盖（'huangguo' = 强制黄果类分区，见
  /// CustomSourceSpec.section）；官方源恒为 null，分区仍按
  /// huangguoCategoryIds 名单判定。
  final String? classKeyOverride;
  SourceCategory get category =>
      categoryOverride ?? _categories[id] ?? SourceCategory.shortDrama;
  bool get isShortDrama => category == SourceCategory.shortDrama;
  bool get isVideoSource => category == SourceCategory.video;
  bool get isAdultSource => category == SourceCategory.adult;
  bool get isLocalSource => category == SourceCategory.local;

  /// 黄果类成员：黄果系入口（AI/旧版/视频）+ 黄豆/野果/剧果。
  /// 既是受限站源名单（默认关闭、开启要管理员密码，见 isRestricted），
  /// 也是界面三分类里的「黄果类」分区口径。
  static const huangguoCategoryIds = <String>{
    'huangguo-video',
    'huangguoai',
    'cloudfront',
    'huangdou',
    'yeguo',
    'huangju',
    'heitao',
    // 上游「禁果短剧」与黄果旧版同源后台，按黄果类归拢（默认关闭）。
    'jinguoduanju',
  };
  bool get inHuangguoCategory => huangguoCategoryIds.contains(id);

  /// 站源五分类口径：短剧类 / 视频类 / 本地类 / 黄果类 / 成人类。
  /// 黄果类优先级高于内容类型——黄果系入口自成一类，不与短剧类、视频类混；
  /// 界面分区、精选轮换、榜单归属、本地榜统计统一用它判定「同类」；
  /// 豆瓣选片的同名跳转按它分桶轮转，保证各大类都有候选站源。
  String get classKey =>
      classKeyOverride ?? (inHuangguoCategory ? 'huangguo' : category.name);

  /// 四分类显示名（与首页站源菜单、站源管理页口径一致）。
  static String classLabel(String classKey) => switch (classKey) {
    'huangguo' => '黄果类',
    'shortDrama' => '短剧类',
    'adult' => '成人类',
    'local' => '本地类',
    _ => '视频类',
  };

  bool? get shortPlayOverride => _shortPlay[id];
  bool get onlineSearch => id == 'hongguo' || pagedSearch;
  // 黄果 AI / 黑桃走站点在线搜索接口（/api/search 与 /vod/search/wd/），
  // 两者都按页返回 hasMore，与 Go 侧 nativeCatalog 的 query 分支对应。
  bool get pagedSearch =>
      id == 'huangju' || id == 'huangguoai' || id == 'heitao' || duanjuPaged;
  bool get duanjuPaged => const {
    'yingshigongchang',
    'hongniu',
    '360zy',
    'modu',
    'dytt',
    'zy155',
    'yutu',
    'fanhao',
    'lsbzy',
    'hsck',
    'danaizi',
    'jkun',
    'lebo',
    'senlin',
    'doudou',
    'didi',
    'heiliao',
    'taohua',
    'souav',
    'yunzhui',
  }.contains(id);
  bool get searchSuggestions => id == 'hongguo';
  // 各入口（含黄果系 AI/旧版/视频）各自成组：主界面站源菜单与站源管理页
  // 均单独显示各入口，界面上按内容类型的分类区头归拢。
  String get groupId => id;
  String get groupName => name;
  String get entryName => switch (id) {
    'huangguo-video' => '视频',
    'huangguoai' => 'AI',
    'cloudfront' => '旧版',
    _ => name,
  };

  static const hongguo = SourceSite('hongguo', '红果', '短剧 · 漫剧 · AI 剧');
  static const huangdou = SourceSite('huangdou', '黄豆', '精选短剧');
  static const dongpiandi = SourceSite(
    'dongpiandi',
    '真果·鉴',
    'AI 聚合 · 多线路 m3u8 · 短剧/影视',
  );

  /// 内置核心源只有红果。黄豆/真果鉴已移除内置，必须由已装模块提供——
  /// 在「站源模块」里安装后才出现，卸载后从站源管理/菜单消失。
  static const _coreGoValues = [hongguo];
  static const duanjuValues = [
    // 真果·鉴（AI 聚合）固定列视频类首位：用户主用源，长按选「视频类」
    // 与点按站源岛的视频类菜单均落到它。
    dongpiandi,
    SourceSite('yingshigongchang', '影视工厂', 'maccms · m3u8 · 可播放'),
    SourceSite('360zy', '360', 'maccms · m3u8 · 可播放'),
    SourceSite('modu', '魔都', 'maccms · m3u8 · 可播放'),
    SourceSite('dytt', '电影天堂', 'maccms · 真分集 · 可播放'),
    SourceSite('shandian', '闪电', 'maccms · m3u8 · 可播放'),
    SourceSite('hongniu', '红牛', 'maccms · m3u8 · 可播放'),
    SourceSite('niuniuzy', '牛牛', 'maccms · m3u8 · 可播放'),
    SourceSite('wsyzy', '无水印', 'maccms · m3u8 · 可播放'),
  ];
  static const dsd = SourceSite('dsd', '帝果', '帝果合成短剧 · VIP 直免');
  // engineValues：Go 引擎已注册（specs.go 共 25 源）、体检全绿，但此前漏出
  // UI 白名单的站源，2026-10-18 恢复展示；不在受限名单，默认启用。
  static const engineValues = [
    SourceSite('yeguo', '野果', 'API · 网页解析 · 短剧'),
    SourceSite('yaguo', '芽果', 'API · 星芽短剧'),
    SourceSite('maoguo', '猫果', 'API · 七猫短剧'),
    SourceSite('fanguo', '饭果', 'API · 西饭短剧'),
    SourceSite('heguo', '河果', '网页 · 河马剧场'),
    SourceSite('xingguo', '星果', 'API · 星星短剧'),
    SourceSite('huaguo', '花生', 'maccms · 短剧采集'),
    SourceSite('wangguo', '短剧网站', 'maccms · 短剧聚合'),
    SourceSite('faguo', '168 影院', 'maccms · 影视采集'),
    SourceSite('wuguo', '五五', 'maccms · 短剧采集'),
    SourceSite('yunzhui', '云追', '影视聚合，带日榜/总榜'),
  ];
  // adultValues：成人采集源（maccms 接口），界面归「成人类」独立分区；
  // 属受限名单（isRestricted），默认关闭、开启需管理员密码。
  // 2026-10-19 探针剔除 7 个死源：maodou/naixx/shayu/jingpin（后端无响应）、
  // lajiao/xiangjiao（整站超时）、xibao（TLS 证书无效）。
  static const adultCategoryIds = <String>{
    'zy155', 'yutu', 'fanhao', 'lsbzy', 'hsck', 'danaizi',
    'jkun', 'lebo', 'senlin', 'doudou', 'didi', 'heiliao',
    'taohua', 'souav', 'ckzy', 'aosika',
    // 上游「笔盒」是成人视频站，按成人类归档（受限，默认关闭）。
    'beabox',
  };
  static const adultValues = [
    SourceSite('zy155', '155', 'maccms · m3u8 · 可播放'),
    SourceSite('yutu', '玉兔', 'maccms · m3u8 · 可播放'),
    SourceSite('fanhao', '番号', 'maccms · m3u8 · 可播放'),
    SourceSite('lsbzy', '老色逼', 'maccms · m3u8 · 可播放'),
    SourceSite('hsck', '黄色仓库', 'maccms · 页面解析 · 可播放'),
    SourceSite('danaizi', '大奶子', 'maccms · m3u8 · 可播放'),
    SourceSite('jkun', 'jkun', 'maccms · m3u8 · 可播放'),
    SourceSite('lebo', '乐播', 'maccms · m3u8 · 可播放'),
    SourceSite('senlin', '森林', 'maccms · m3u8 · 可播放'),
    SourceSite('doudou', '豆豆', 'maccms · m3u8 · 可播放（源站不稳）'),
    SourceSite('didi', '滴滴', 'maccms · m3u8 · 可播放'),
    SourceSite('heiliao', '黑料', 'maccms · m3u8 · 可播放'),
    SourceSite('taohua', '桃花', 'maccms · m3u8 · 可播放'),
    SourceSite('souav', 'souav', 'maccms · m3u8 · 可播放'),
    SourceSite('ckzy', 'CK', 'maccms · m3u8 · 无搜索'),
    SourceSite('aosika', '奥斯卡', 'maccms · m3u8 · 无搜索'),
  ];
  // knownValues 只含当前版本提供的站源；allValues 额外保留已下线源（dsd、
  // huangguo-video），旧用户配置与备份仍可解析，但界面不再展示。
  // douban 是榜单专用源：只提供排行榜数据，无目录/搜索/播放能力，
  // 仅登记进 allValues 供 byId 解析分组名，不进 knownValues 站源菜单。
  static const douban = SourceSite('douban', '豆瓣', '榜单 · 电影/剧集');
  // 上游（Xanerix/guoapp）移植的三个内置站源，已进 knownValues 站源菜单。
  // 本地核心（native/provider）已移植对应 Go provider，分类口径：
  // 笔盒→成人类（受限默认关闭）、禁果短剧→黄果类（受限默认关闭）、
  // 韩小圈→视频类。旧备份、远程站源配置与自定义源解析到这些 id 时
  // 也能落到正确分区。
  static const beabox = SourceSite('beabox', '笔盒', '成人视频 · 热门标签');
  static const jinguoduanju = SourceSite(
    'jinguoduanju',
    '禁果短剧',
    '推荐 · 分类短剧 · 在线搜索',
  );
  static const hanxiaoquan = SourceSite(
    'hanxiaoquan',
    '韩小圈',
    '韩剧 · 韩国电影 · 综艺动漫',
  );
  static const knownValues = [
    hongguo,
    SourceSite('huangdou', '黄豆', '精选短剧'),
    SourceSite('huangju', '剧果', '热门 · 最新 · 分类短剧'),
    SourceSite('huangguoai', '黄果 AI', 'AI 短剧'),
    SourceSite('cloudfront', '黄果旧版', '旧 API 剧库'),
    SourceSite('heitao', '黑桃', '分类短剧 · 在线搜索'),
    // 上游（Xanerix/guoapp）移植的内置站源：禁果短剧归黄果类、韩小圈归视频类、
    // 笔盒归成人类（受限默认关闭）。本地核心已移植对应 Go provider（native/provider），
    // 站源菜单直接展示；分类口径与上游一致。
    jinguoduanju,
    hanxiaoquan,
    beabox,
    ...duanjuValues,
    ...engineValues,
    ...adultValues,
  ];
  static List<SourceSite> get allValues => [
    ..._officialAllValues,
    ..._customSites,
    ..._moduleSites,
  ];
  static const _officialAllValues = [
    hongguo,
    SourceSite('huangdou', '黄豆', '精选短剧'),
    SourceSite('huangju', '剧果', '热门 · 最新 · 分类短剧'),
    SourceSite('huangguo-video', '黄果视频', '视频剧集'),
    SourceSite('huangguoai', '黄果 AI', 'AI 短剧'),
    SourceSite('cloudfront', '黄果旧版', '旧 API 剧库'),
    SourceSite('heitao', '黑桃', '分类短剧 · 在线搜索'),
    dsd,
    douban,
    // 上游源：已进 knownValues 站源菜单，此处仍登记供 byId 解析与分类归属。
    beabox,
    jinguoduanju,
    hanxiaoquan,
    ...duanjuValues,
    ...engineValues,
    ...adultValues,
  ];

  /// 可用站源列表 = 核心 Go 源 + 已装模块 + 自定义源。
  /// **不再取自硬编码的官方表**：没装模块的源在这里不出现，卸载模块后
  /// 该源从站源管理与菜单一起消失（官方表 only 用于 byId 解析与分类口径）。
  /// 存在手动排序（[arrange]，管理员在站源管理页拖动产生）时按手动序重排：
  /// 表内 id 按索引在前，不在表中的保持原相对顺序垫底。
  static List<SourceSite> get values {
    const base = _coreGoValues;
    final seen = <String>{};
    final out = <SourceSite>[];
    for (final site in [...base, ..._customSites, ..._moduleSites]) {
      if (seen.add(site.id)) out.add(site);
    }
    return _applyManualOrder(out);
  }

  /// 站源手动排序（管理员长按拖动产生，随备份保存）。
  /// 列表为站源 id 按用户期望顺序存放；这里只做内存态，持久化由
  /// LocalStore（sourceOrder 键）负责，启动/恢复备份后回灌。
  /// 单一事实源：[values] 排序后自动流向站源菜单、管理页与各处筛选，
  /// 消费方无需逐点改造（对齐上游 guoapp #186 的 arrange 语义）。
  static List<String> _manualOrder = const [];

  /// 当前手动序（只读视图；空列表表示未设置手动序）。
  static List<String> get manualOrder => List.unmodifiable(_manualOrder);

  /// 灌入手动序。重复 id 以首次出现为准；表里没有的站源 id 无害——
  /// [values] 只按命中的索引排序，模块暂时卸载后重装顺序不丢。
  static void arrange(Iterable<String> order) {
    final seen = <String>{};
    _manualOrder = [
      for (final id in order)
        if (id.isNotEmpty && seen.add(id)) id,
    ];
  }

  /// 按 [_manualOrder] 重排：命中的按表内索引排前，未命中的按原相对
  /// 顺序垫底（新装模块、未拖动过的源自然落在已排序源的后面）。
  static List<SourceSite> _applyManualOrder(List<SourceSite> sites) {
    if (_manualOrder.isEmpty) return sites;
    final index = <String, int>{
      for (final (i, id) in _manualOrder.indexed) id: i,
    };
    final ordered = <SourceSite>[];
    final rest = <SourceSite>[];
    for (final site in sites) {
      (index.containsKey(site.id) ? ordered : rest).add(site);
    }
    ordered.sort(
      (a, b) => index[a.id]!.compareTo(index[b.id]!),
    );
    return [...ordered, ...rest];
  }

  /// 本机注册的自定义站源（`custom-<hash>`），由 LocalStore 全量同步
  /// （启动加载 + 每次增删后）。并入 [values]/[allValues] 后，
  /// isAvailable/isKnown/byId、站源菜单、管理页、用户档案授权等
  /// 所有消费方自动感知，无需逐点改造。
  static final List<SourceSite> _customSites = <SourceSite>[];
  static List<SourceSite> get customSites => List.unmodifiable(_customSites);
  static void registerCustomSites(Iterable<SourceSite> sites) {
    _customSites
      ..clear()
      ..addAll(sites);
  }

  /// 运行时装载的 JS 站源模块（`<数据目录>/modules/<id>/`）。与自定义源分开
  /// 存放，避免模块同步覆盖用户自建的 custom 源；两者都并入 [values] /
  /// [allValues]，所以 isAvailable/byId/站源菜单/管理页自动感知。
  static final List<SourceSite> _moduleSites = <SourceSite>[];
  static List<SourceSite> get moduleSites => List.unmodifiable(_moduleSites);
  static void registerModuleSites(Iterable<SourceSite> sites) {
    // 模块源现在直接进站源列表（[values] 不再铺官方表）。与官方表同 id 的，
    // 名称/描述沿用官方口径（界面文案不变）；分类按模块显式声明优先
    // （对齐在线模块的 manifest category），未声明时回落官方口径。
    final official = <String, SourceSite>{
      for (final site in _officialAllValues) site.id: site,
    };
    _moduleSites
      ..clear()
      ..addAll(sites.map((site) {
        final officialSite = official[site.id];
        if (officialSite == null) return site;
        if (site.categoryOverride == null && site.classKeyOverride == null) {
          return officialSite;
        }
        return SourceSite(
          officialSite.id,
          officialSite.name,
          officialSite.description,
          categoryOverride: site.categoryOverride,
          classKeyOverride: site.classKeyOverride,
        );
      }));
  }

  static bool isAvailable(String id) => values.any((site) => site.id == id);
  static bool isKnown(String id) => allValues.any((site) => site.id == id);

  /// 榜单专用源：不注册 provider、不进站源菜单（values/isAvailable 口径
  /// 天然排除），只提供榜单参考数据。榜单链路（榜列表/榜条目/授权）按
  /// 此放行，与 Go 侧 nativeSourceAvailable 的豆瓣特判同语义。
  static bool isRankingOnly(String id) => id == douban.id;

  /// 该站源是否真的向服务端发过在线搜索。搜索结果里只有这类源的条目
  /// 可以跳过客户端关键词复核；其余源（本地剧库匹配、忽略 query 的目录
  /// 接口）必须再过一遍 matchesDramaQuery，否则会混入不匹配条目。
  static bool searchesOnline(String id) => byId(id)?.onlineSearch ?? false;

  /// 数据请求(封面/榜单等只读链路)的站源授权口径：榜单专用源（豆瓣）
  /// 不注册 provider、不在站源菜单内，只提供榜单参考数据，因此直接放行；
  /// 其余站源仍须落在当前变体白名单 [values] 里。
  static bool authorized(String id) => isRankingOnly(id) || isAvailable(id);
  // 受限站源 = 黄果类成员（黄果系入口 + 黄豆/野果/剧果）与成人类源，
  // 默认关闭，开启需管理员密码；其余分类的站源一律默认开放。
  // 自定义站源按用户选择的分类跟随：分类为成人类时同样受限；改分类
  // 移入黄果类分区也与模块同口径受限（界面隐藏 + 开启要密码）。
  static bool isRestricted(String id) =>
      huangguoCategoryIds.contains(id) ||
      adultCategoryIds.contains(id) ||
      _customSites.any(
        (site) =>
            site.id == id &&
            (site.category == SourceCategory.adult ||
                site.classKeyOverride == 'huangguo'),
      ) ||
      // 运行时安装的 JS 模块同理：成人模块默认关闭，需解锁后显示；
      // manifest 声明黄果类的模块与黄果系同口径（默认关闭需解锁）。
      _moduleSites.any(
        (site) =>
            site.id == id &&
            (site.category == SourceCategory.adult ||
                site.classKeyOverride == 'huangguo'),
      );

  /// 需登录站源：站点侧加了账号墙——登录 + 滑块验证码才能播放、无试看，
  /// App 无账号体系，播放必然失败。默认关闭并在站源管理里标注原因；站点
  /// 恢复匿名可播后用户可在站源管理自行开启。与 [isRestricted] 的区别：
  /// 不涉及内容分级，开启不需要管理员密码。
  /// 2026-11-18 青空（sorani，原唯一成员）已按用户要求彻底移除，当前为空表。
  static const loginRequiredIds = <String>{};
  static bool isLoginRequired(String id) => loginRequiredIds.contains(id);
  bool get loginRequired => SourceSite.isLoginRequired(id);

  /// 支持账号的站源 id（运行时登记）：模块导出 account 函数或清单声明
  /// account 能力时，applySourceModules 把模块 id 记进来（见
  /// js_module_screen.dart）。官方表没有账号体系，重启后由模块登记重建；
  /// 未登记的源一律视为不支持账号，界面不显示登录入口。
  static final Set<String> _accountIds = <String>{};
  static void registerAccountSources(Iterable<String> ids) => _accountIds
    ..clear()
    ..addAll(ids);
  static bool isAccountSource(String id) => _accountIds.contains(id);

  /// 按 id 查站源；未知或已彻底下线的 id 返回 null，不再静默回退红果，
  /// 调用方按展示场景选择默认值或「未知源」。
  static SourceSite? byId(String id) {
    for (final site in allValues) {
      if (site.id == id) return site;
    }
    return null;
  }

  /// 站源 id → 界面分区口径（classKey）：个性化分源定制按分类覆盖时，
  /// 调用方只有 drama.source 这类 id 字符串，统一走这里解析；
  /// 未知 id 原样返回（查覆盖表必然落空，自然跟随全局）。
  static String classKeyOfId(String id) => byId(id)?.classKey ?? id;

  static const _categories = <String, SourceCategory>{
    'hongguo': SourceCategory.shortDrama,
    'huangdou': SourceCategory.shortDrama,
    'huangju': SourceCategory.shortDrama,
    'huangguoai': SourceCategory.shortDrama,
    'cloudfront': SourceCategory.video,
    'huangguo-video': SourceCategory.video,
    'yeguo': SourceCategory.shortDrama,
    'dsd': SourceCategory.shortDrama,
    'yaguo': SourceCategory.shortDrama,
    'maoguo': SourceCategory.shortDrama,
    'fanguo': SourceCategory.shortDrama,
    'heguo': SourceCategory.shortDrama,
    'xingguo': SourceCategory.shortDrama,
    'huaguo': SourceCategory.shortDrama,
    'wangguo': SourceCategory.shortDrama,
    'faguo': SourceCategory.video,
    'wuguo': SourceCategory.shortDrama,
    'yunzhui': SourceCategory.video,
    'yingshigongchang': SourceCategory.video,
    '360zy': SourceCategory.video,
    'modu': SourceCategory.video,
    'dytt': SourceCategory.video,
    'shandian': SourceCategory.video,
    'hongniu': SourceCategory.video,
    'niuniuzy': SourceCategory.video,
    'wsyzy': SourceCategory.video,
    'dongpiandi': SourceCategory.video,
    'douban': SourceCategory.video,
    'zy155': SourceCategory.adult,
    'yutu': SourceCategory.adult,
    'fanhao': SourceCategory.adult,
    'lsbzy': SourceCategory.adult,
    'hsck': SourceCategory.adult,
    'danaizi': SourceCategory.adult,
    'jkun': SourceCategory.adult,
    'lebo': SourceCategory.adult,
    'senlin': SourceCategory.adult,
    'doudou': SourceCategory.adult,
    'didi': SourceCategory.adult,
    'heiliao': SourceCategory.adult,
    'taohua': SourceCategory.adult,
    'souav': SourceCategory.adult,
    'ckzy': SourceCategory.adult,
    'aosika': SourceCategory.adult,
    // 上游三源的内容类型归类。classKey 另由 huangguoCategoryIds 把
    // 禁果短剧抬到「黄果类」，所以它的底层类型仍是短剧。
    'beabox': SourceCategory.adult,
    'jinguoduanju': SourceCategory.shortDrama,
    'hanxiaoquan': SourceCategory.video,
  };

  static const _shortPlay = <String, bool>{
    'hongguo': true,
    'huangdou': true,
    'huangju': true,
    'huangguoai': true,
    'huangguo-video': false,
    'cloudfront': false,
    'yingshigongchang': false,
    '360zy': false,
    'modu': false,
    'dytt': false,
    'shandian': false,
    'hongniu': false,
    'niuniuzy': false,
    'wsyzy': false,
    'zy155': false,
    'yutu': false,
    'fanhao': false,
    'lsbzy': false,
    'hsck': false,
    'danaizi': false,
    'jkun': false,
    'lebo': false,
    'senlin': false,
    'doudou': false,
    'didi': false,
    'heiliao': false,
    'taohua': false,
    'souav': false,
    'ckzy': false,
    'aosika': false,
  };

  /// 视频类分组恒以真果·鉴打头（用户主用源，长按选「视频类」/点按站源岛
  /// 的视频类菜单都先落到它）。不依赖 [values] 的声明顺序：后续再往上插
  /// 韩小圈/短视频类源也不会把它挤走。
  static const videoPriorityId = 'dongpiandi';

  /// 返回把 [videoPriorityId] 提到首位的副本；列表里没有该源时原样返回。
  static List<SourceSite> orderVideoGroup(Iterable<SourceSite> items) {
    final list = items.toList();
    final index = list.indexWhere((site) => site.id == videoPriorityId);
    if (index > 0) {
      list.insert(0, list.removeAt(index));
    }
    return list;
  }

  /// 按使用频率排序：次数高的在前；次数相同、或从未使用过的源保持原顺序。
  ///
  /// 用户定调（2026-11-18）：分组里的源不要硬排序，按使用频率排。
  /// 排序必须稳定——并列时退回原始下标，否则每次 build 都会因 Dart 的
  /// 不稳定 sort 让同频次源互相跳动。
  static List<SourceSite> orderByUsage(
    Iterable<SourceSite> items,
    Map<String, int> usage,
  ) {
    final indexed = [for (final entry in items.indexed) entry];
    indexed.sort((a, b) {
      final left = usage[a.$2.id] ?? 0;
      final right = usage[b.$2.id] ?? 0;
      if (left != right) return right.compareTo(left);
      return a.$1.compareTo(b.$1);
    });
    return [for (final entry in indexed) entry.$2];
  }
}

class SourceGroup {
  const SourceGroup(this.id, this.name, this.sources);
  final String id;
  final String name;
  final List<SourceSite> sources;

  static List<SourceGroup> fromSources(Iterable<SourceSite> sources) {
    final groups = <String, List<SourceSite>>{};
    for (final source in sources) {
      (groups[source.groupId] ??= []).add(source);
    }
    return [
      for (final group in groups.entries)
        SourceGroup(group.key, group.value.first.groupName, group.value),
    ];
  }
}

class CatalogCategory {
  const CatalogCategory(this.id, this.name, {this.local = false});
  static const all = CatalogCategory('', '全部');
  final String id;
  final String name;
  final bool local;
  factory CatalogCategory.fromJson(Map<String, dynamic> json) =>
      CatalogCategory(
        json['id'] as String? ?? '',
        json['name'] as String? ?? '全部',
      );
}

int intValue(Object? value) =>
    value is num ? value.toInt() : int.tryParse('$value') ?? 0;

class Drama {
  const Drama({
    required this.id,
    required this.source,
    required this.title,
    this.sourceId = '',
    this.description = '',
    this.cover = '',
    this.episodes = 0,
    this.category = '',
    bool? vip,
    this.heat = '',
    this.views = '',
    this.onlineDate = '',
    this.area = '',
    this.year = '',
    this.score = '',
    this.duration = 0,
    this.tags = const [],
    this.actors = const [],
    this.releaseStatus = '',
    this.contentKind,
  }) : vipStatus = vip;
  final String id;
  final String source;
  final String sourceId;
  final String title;
  final String description;
  final String cover;
  final int episodes;
  final String category;
  final bool? vipStatus;
  bool get vip => vipStatus == true;
  final String heat;
  final String views;
  final String onlineDate;
  final String area;
  final String year;
  final String score;

  /// 单集时长（秒）。0 = 未知。**仅用于展示**，不再参与短剧/长剧判定
  /// （时长会漂移：缓存里有无、详情回填自愈，同一部剧前后判定不一致会
  /// 让播放器形态在切集时跳变）。
  final int duration;

  /// 显式内容类型：'short'=短剧、'long'=长剧、null=未提供（走信号链）。
  /// 长短剧判定的最高优先级信号（见 catalog_browser.dramaIsLongDrama）。
  final String? contentKind;
  final List<String> tags;

  /// 主演（按源站顺序，取前 8 位）；简介页「同主演推荐」用第一个。
  /// 红果不暴露主演数据，该源恒为空（相关推荐自动降级到分类链）。
  final List<String> actors;
  final String releaseStatus;
  String get releaseLabel => switch (releaseStatus) {
    'finished' || 'completed' => '已完结',
    'ongoing' => '连载中',
    _ => '状态未知',
  };

  /// 集数文案。连载中的条目，内核给的是「已更新集数」（站点原文就是
  /// 「更新至74集」），一律写「共 N 集」等于宣称全集已放出，所以按连载
  /// 状态切换措辞；状态未知时沿用「共 N 集」。
  String get episodeLabel => episodes <= 0
      ? ''
      : (releaseStatus == 'ongoing' ? '更新至 $episodes 集' : '共 $episodes 集');

  factory Drama.fromJson(Map<String, dynamic> json) => Drama(
    id: json['id'] as String? ?? '',
    source: json['source'] as String? ?? 'hongguo',
    sourceId: json['sourceId'] as String? ?? '',
    title: json['title'] as String? ?? '短剧',
    description: json['description'] as String? ?? '',
    cover: json['cover'] as String? ?? '',
    episodes: intValue(json['episodes']),
    category: json['category'] as String? ?? '',
    vip: json['vip'] == true
        ? true
        : json['vip'] == false &&
              (json['source'] != 'huangdou' ||
                  intValue(json['metadataSchema']) >= 1)
        ? false
        : null,
    heat: json['heat']?.toString() ?? '',
    views: json['views']?.toString() ?? '',
    onlineDate: json['onlineDate'] as String? ?? '',
    area: json['area']?.toString() ?? '',
    year: json['year']?.toString() ?? '',
    score: json['score']?.toString() ?? '',
    duration: intValue(json['duration']),
    tags: (json['tags'] as List? ?? const []).whereType<String>().toList(),
    actors: (json['actors'] as List? ?? const []).whereType<String>().toList(),
    releaseStatus: json['releaseStatus'] as String? ?? '',
    contentKind: json['contentKind'] as String?,
  );
  Map<String, dynamic> toJson() => {
    // 与 Go nativeDramaMetadataSchema 对齐（2=真果·鉴集数已改取
    // playback_groups）。此前写死 1 会让本端回传的剧集在 Go 侧被误判为
    // 旧 schema，若将来迁移规则扩展会误清字段；当前 2 的两条迁移只对
    // schema<2 生效，写 2 不会触发它们。
    'metadataSchema': 2,
    'id': id,
    'source': source,
    'sourceId': sourceId,
    'title': title,
    'description': description,
    'cover': cover,
    'episodes': episodes,
    'category': category,
    'vip': vipStatus,
    'heat': heat,
    'views': views,
    'onlineDate': onlineDate,
    'area': area,
    'year': year,
    'score': score,
    'duration': duration,
    'tags': tags,
    'actors': actors,
    'releaseStatus': releaseStatus,
    'contentKind': contentKind,
  };

  Drama merge(Drama fresh) {
    if (id != fresh.id) return fresh;
    const genericCategories = {
      '短剧',
      '真人剧',
      '漫剧',
      'AI剧',
      'AI 剧',
      'AI短剧',
      'AI 短剧',
      'AI漫剧',
      'AI 漫剧',
    };
    return Drama(
      id: id,
      source: fresh.source.isEmpty ? source : fresh.source,
      sourceId: fresh.sourceId.isEmpty ? sourceId : fresh.sourceId,
      title: fresh.title.isEmpty || fresh.title == '短剧' ? title : fresh.title,
      description: fresh.description.isEmpty ? description : fresh.description,
      cover: fresh.cover.isEmpty ? cover : fresh.cover,
      episodes: fresh.episodes > 0 ? fresh.episodes : episodes,
      duration: fresh.duration > 0 ? fresh.duration : duration,
      category:
          fresh.category.isEmpty ||
              genericCategories.contains(fresh.category) &&
                  category.isNotEmpty &&
                  !genericCategories.contains(category)
          ? category
          : fresh.category,
      vip: fresh.vipStatus ?? vipStatus,
      heat: fresh.heat.isEmpty ? heat : fresh.heat,
      views: fresh.views.isEmpty ? views : fresh.views,
      onlineDate: fresh.onlineDate.isEmpty ? onlineDate : fresh.onlineDate,
      area: fresh.area.isEmpty ? area : fresh.area,
      year: fresh.year.isEmpty ? year : fresh.year,
      score: fresh.score.isEmpty ? score : fresh.score,
      tags: fresh.tags.isEmpty ? tags : fresh.tags,
      actors: fresh.actors.isEmpty ? actors : fresh.actors,
      releaseStatus:
          fresh.releaseStatus.isEmpty || fresh.releaseStatus == 'unknown'
          ? releaseStatus
          : fresh.releaseStatus,
      // 显式定性：详情回填的取值优先（缺省保留原值）。
      contentKind: fresh.contentKind ?? contentKind,
    );
  }
}

class Episode {
  Episode(this.raw, int fallback)
    : id = raw['id'] as String? ?? '',
      title = raw['title'] as String? ?? '第$fallback集',
      number = intValue(raw['currentEpisode']) > 0
          ? intValue(raw['currentEpisode'])
          : fallback,
      vip = raw['vip'] == true,
      // 红果详情下发的分集横竖屏标记（null=未提供）：竖屏短剧
      // 判定优先取官方标记（按整剧聚合），缺失时回退全局信号链。
      vertical = raw['vertical'] as bool?;
  final Map<String, dynamic> raw;
  final String id;
  final String title;
  final int number;
  final bool vip;
  final bool? vertical;

  /// 站点下发的分集标题里真正带信息的那一版：批次打包的「第1-20集」、
  /// 附加内容的「陪看1」「第3集彩蛋」都靠它才有正确语义；而站点没给
  /// 标题、由序号兜底生成的「第N集」返回 null——那种显示数字就够了
  /// （平铺 96 集时硬写文字只会挤爆格子）。
  ///
  /// 选集格子很窄（播放器面板一格只有六十来像素），站点原文直接塞进去
  /// 会被省略号切成「第1…」「第3…」，等于没显示。所以这里归一到**紧凑
  /// 写法**：批次「第1-20集」→「1-20」，带后缀的「第3集彩蛋」→「彩蛋3」
  /// （集号留在后面，才读得出是第几个彩蛋）；其余（陪看1/正片/预告）原样。
  /// 完整标题仍是 [title]，读屏用 [title] 播报，不受这里影响。
  String? get remoteLabel {
    final compact = title.replaceAll(RegExp(r'\s+'), '');
    if (compact.isEmpty) return null;
    if (compact == '第$number集') return null;
    final range = RegExp(r'^第?(\d+)[-~至](\d+)集?$').firstMatch(compact);
    if (range != null) return '${range.group(1)}-${range.group(2)}';
    final suffixed = RegExp(r'^第(\d+)集(.+)$').firstMatch(compact);
    if (suffixed != null) return '${suffixed.group(2)}${suffixed.group(1)}';
    return compact;
  }

  /// 详情磁盘缓存用：raw 是原生下发的原始章节 JSON，原样回写即可被
  /// DramaDetail.fromJson 还原，不必为每个站点字段写一套序列化。
  Map<String, dynamic> toJson() => Map<String, dynamic>.from(raw);
}

class DramaDetail {
  DramaDetail(this.drama, this.episodes, {this.warning = ''});
  final Drama drama;
  final List<Episode> episodes;
  final String warning;
  factory DramaDetail.fromJson(Map<String, dynamic> json) {
    final rows = json['chapters'] as List? ?? const [];
    return DramaDetail(
      Drama.fromJson(Map<String, dynamic>.from(json['drama'] as Map)),
      [
        for (var i = 0; i < rows.length; i++)
          Episode(Map<String, dynamic>.from(rows[i] as Map), i + 1),
      ],
      warning: json['warning'] as String? ?? '',
    );
  }

  /// 与 fromJson 对称的序列化，供详情磁盘缓存使用。
  Map<String, dynamic> toJson() => {
    'drama': drama.toJson(),
    'chapters': [for (final episode in episodes) episode.toJson()],
    'warning': warning,
  };
}

class CatalogPage {
  CatalogPage(
    this.items, {
    this.hasMore = false,
    this.warning = '',
    this.page = 1,
    this.fresh = false,
  });
  final List<Drama> items;
  final bool hasMore;
  final String warning;
  final int page;
  final bool fresh;
  factory CatalogPage.fromJson(Map<String, dynamic> json) => CatalogPage(
    [
      for (final row in json['items'] as List? ?? const [])
        Drama.fromJson(Map<String, dynamic>.from(row as Map)),
    ],
    hasMore: json['hasMore'] == true,
    warning: json['warning'] as String? ?? '',
    page: intValue(json['page']) > 0 ? intValue(json['page']) : 1,
    fresh: json['fresh'] == true,
  );
}

class PlaybackPlan {
  const PlaybackPlan({
    required this.url,
    this.headers = const {},
    this.decryptionKey = '',
    this.quality = 0,
    this.qualities = const [],
    this.session = '',
    this.danmakuId = '',
    this.danmakuLocal = false,
    this.prefetchedBytes = 0,
    this.expiresAt = 0,
    this.routeIndex = 0,
    this.routeCount = 1,
    this.routeLabels = const [],
    this.routeOfficial = const [],
    this.local = false,
    this.skipIntroSeconds = 0,
    this.skipOutroFromEndSeconds = 0,
  });
  final String url;
  final Map<String, String> headers;
  final String decryptionKey;
  final int quality;
  final List<int> qualities;
  final String session;
  final String danmakuId;

  /// 弹幕来自离线缓存（本地播放挂载缓存文件时为 true）。
  final bool danmakuLocal;
  final int prefetchedBytes;
  final int expiresAt;
  final int routeIndex;
  final int routeCount;
  final List<String> routeLabels;

  /// 与 [routeLabels] 一一对应：true 表示该线路是站源官方线（目前只有
  /// 真果·鉴有）。空表表示该源没有官方线，线路面板按平铺处理。
  final List<bool> routeOfficial;
  final bool local;

  /// 站源下发的社区跳过预设（秒，真果·鉴）：片头在该秒结束 / 片尾从
  /// 距结尾这么多秒处开始。0 表示站源未下发，播放器沿用手动标定。
  final int skipIntroSeconds;
  final int skipOutroFromEndSeconds;
  bool get hasAlternative => session.isNotEmpty && routeIndex + 1 < routeCount;

  bool _isOfficial(int index) =>
      index >= 0 && index < routeOfficial.length && routeOfficial[index];

  /// 官方线路索引（面板平铺展示）。
  List<int> get officialRoutes => [
    for (var index = 0; index < routeCount; index++)
      if (_isOfficial(index)) index,
  ];

  /// 第三方线路索引（面板折叠成一条入口）。
  List<int> get thirdPartyRoutes => [
    for (var index = 0; index < routeCount; index++)
      if (!_isOfficial(index)) index,
  ];

  /// 当前线路是否官方线。
  bool get onOfficialRoute => _isOfficial(routeIndex);

  /// 线路面板按需补线后合并线路元数据：保留 url/session/流会话等不变，
  /// 只替换 route* 字段（P0-3 起播零等待后首帧可能只有一条线路）。
  PlaybackPlan withRoutes({
    required int routeIndex,
    required int routeCount,
    required List<String> routeLabels,
    required List<bool> routeOfficial,
  }) => PlaybackPlan(
    url: url,
    headers: headers,
    decryptionKey: decryptionKey,
    quality: quality,
    qualities: qualities,
    session: session,
    danmakuId: danmakuId,
    danmakuLocal: danmakuLocal,
    prefetchedBytes: prefetchedBytes,
    expiresAt: expiresAt,
    routeIndex: routeIndex,
    routeCount: routeCount,
    routeLabels: routeLabels,
    routeOfficial: routeOfficial,
    local: local,
    skipIntroSeconds: skipIntroSeconds,
    skipOutroFromEndSeconds: skipOutroFromEndSeconds,
  );

  factory PlaybackPlan.fromJson(Map<String, dynamic> json) => PlaybackPlan(
    url: json['url'] as String? ?? '',
    local: json['local'] == true,
    headers: (json['headers'] as Map? ?? {}).map(
      (key, value) => MapEntry(key.toString(), value.toString()),
    ),
    decryptionKey: json['decryptionKey'] as String? ?? '',
    quality: intValue(json['quality']),
    qualities: (json['qualities'] as List? ?? []).map(intValue).toSet().toList()
      ..sort((a, b) => b.compareTo(a)),
    session: json['session'] as String? ?? '',
    danmakuId: json['danmakuId'] as String? ?? '',
    danmakuLocal: json['danmakuLocal'] == true,
    prefetchedBytes: intValue(json['prefetchedBytes']),
    expiresAt: intValue(json['expiresAt']),
    routeIndex: intValue(json['routeIndex']),
    routeCount: intValue(json['routeCount']) > 0
        ? intValue(json['routeCount'])
        : 1,
    routeLabels: (json['routeLabels'] as List? ?? [])
        .map((label) => label?.toString() ?? '')
        .toList(),
    routeOfficial: (json['routeOfficial'] as List? ?? [])
        .map((flag) => flag == true)
        .toList(),
    skipIntroSeconds: intValue(json['skipIntroSeconds']),
    skipOutroFromEndSeconds: intValue(json['skipOutroFromEndSeconds']),
  );
}

class WatchEntry {
  WatchEntry({
    required this.drama,
    required this.episode,
    required this.position,
    required this.duration,
    required this.updatedAt,
  });
  final Drama drama;
  final int episode;
  final double position;
  final double duration;
  final DateTime updatedAt;
  bool get finished =>
      duration > 1 &&
      position >= duration - (duration * 0.05).clamp(2.0, 10.0).toDouble();
  Map<String, dynamic> toJson() => {
    'drama': drama.toJson(),
    'episode': episode,
    'position': position,
    'duration': duration,
    'updatedAt': updatedAt.toIso8601String(),
  };
  factory WatchEntry.fromJson(Map<String, dynamic> json) => WatchEntry(
    drama: Drama.fromJson(Map<String, dynamic>.from(json['drama'] as Map)),
    episode: intValue(json['episode']),
    position: (json['position'] as num?)?.toDouble() ?? 0,
    duration: (json['duration'] as num?)?.toDouble() ?? 0,
    updatedAt:
        DateTime.tryParse(json['updatedAt'].toString()) ?? DateTime(2000),
  );
}

/// 单集续播进度：按（剧, 集）粒度存储，换集/回头重看互不覆盖。
///
/// 序列化为紧凑列表 `[position, duration, updatedAtISO]`——每集一条、
/// 整部剧可能上百条，列表形态比对象键值省一半体积。
class EpisodeProgress {
  const EpisodeProgress({
    required this.position,
    required this.duration,
    required this.updatedAt,
  });
  final double position;
  final double duration;
  final DateTime updatedAt;
  bool get finished =>
      duration > 1 &&
      position >= duration - (duration * 0.05).clamp(2.0, 10.0).toDouble();
  List<dynamic> toJson() => [position, duration, updatedAt.toIso8601String()];

  /// 防御解析：形态不符返回 null，单条损坏不影响整表。
  static EpisodeProgress? fromJson(Object? row) {
    if (row is! List || row.length < 3) return null;
    final position = (row[0] as num?)?.toDouble();
    final duration = (row[1] as num?)?.toDouble();
    final updatedAt = DateTime.tryParse(row[2]?.toString() ?? '');
    if (position == null || duration == null || updatedAt == null) {
      return null;
    }
    return EpisodeProgress(
      position: position,
      duration: duration,
      updatedAt: updatedAt,
    );
  }
}

class DownloadJob {
  const DownloadJob({
    required this.id,
    required this.drama,
    required this.episode,
    required this.state,
    this.bytes = 0,
    this.total = 0,
    this.progress = 0,
    this.quality = 0,
    this.actualQuality = 0,
    this.error = '',
    this.created = 0,
    this.revision = 0,
    this.archived = false,
    this.durationMs = 0,
    this.danmakuCached = false,
    this.danmakuCount = 0,
  });
  final int created;
  final int revision;
  final bool archived;
  final String id;
  final Drama drama;
  final Episode episode;
  final String state;
  final int bytes;
  final int total;
  final double progress;
  final int quality;
  final int actualQuality;
  final String error;

  /// 离线弹幕缓存状态：时长（补缓存兜底）、是否已缓存与缓存条数。
  final int durationMs;
  final bool danmakuCached;
  final int danmakuCount;
  bool get completed => state == 'completed';
  bool get active => state == 'queued' || state == 'downloading';
  bool get resumable => state == 'paused' || state == 'failed';
  String get stateLabel => switch (state) {
    'queued' => '等待下载',
    'downloading' => '正在下载',
    'paused' => '已暂停',
    'failed' => '下载失败',
    'completed' => '已下载',
    'removing' => '正在取消',
    _ => '等待更新',
  };
  factory DownloadJob.fromJson(Map<String, dynamic> value) => DownloadJob(
    id: value['id'] as String? ?? '',
    drama: Drama.fromJson(Map<String, dynamic>.from(value['drama'] as Map)),
    episode: Episode(
      Map<String, dynamic>.from(value['chapter'] as Map),
      intValue(value['index']),
    ),
    state: value['state'] as String? ?? 'failed',
    bytes: intValue(value['bytes']),
    total: intValue(value['total']),
    progress: ((value['progress'] as num?)?.toDouble() ?? 0).clamp(0, 1),
    quality: intValue(value['quality']),
    actualQuality: intValue(value['actualQuality']),
    error: value['error'] as String? ?? '',
    created: intValue(value['created']),
    revision: intValue(value['revision']),
    archived: value['archived'] == true,
    durationMs: intValue(value['durationMs']),
    danmakuCached: value['danmakuCached'] == true,
    danmakuCount: intValue(value['danmakuCount']),
  );
}

List<Map<String, dynamic>> readJsonList(String? value) {
  try {
    return (jsonDecode(value ?? '[]') as List)
        .whereType<Map>()
        .map((row) => Map<String, dynamic>.from(row))
        .toList();
  } catch (_) {
    return [];
  }
}
