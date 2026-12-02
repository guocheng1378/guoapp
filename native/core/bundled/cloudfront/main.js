// 黄果旧版（cloudfront）站源模块 —— 复刻 native/core/provider_legacy*.go。
// 站点前端托管在 CloudFront，API 域名从前端脚本动态探活；请求参数 AES-CBC
// 加密后放 query/body，响应 AES 解密（key/iv 由 interfaceKey + 前12字节派生）；
// 访客登录后拿 token，之后所有接口带 Authorization。
// 播放：同一分集可经多个官方 CDN 域名取流（c 参数），主线路探活后其余作
// variants 备用线路，播放器可切线/自动换线。
// host 原语：fetch/fetchText/cacheGet/cacheSet/utf8Encode/utf8Decode/
// base64Decode/aesCbcEncrypt/aesCbcDecrypt/sha256/hexEncode/randomBytes。

var sourceId = host.source;
var meta = host.manifest() || {};
var sourceName = meta.name || sourceId;
var frontend = (host.baseUrl && host.baseUrl()) || meta.baseUrl || meta.base || 'https://d2pypzndaqisk.cloudfront.net';
var frontendOrigin = frontend.replace(/\/+$/, '');

var XUA_TMPL = 'BuildID=com.abc.Butterfly;SysType=ios;DevID={dev};Ver=1.0.0;DevType=iPhone;DeviceBrand=APPLE;DeviceModel=iPhone;SystemName=iOS;SystemVersion=18.7;Terminal=1;IsH5=1;Sid=00000000000000000000000000000000';
var UA = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.6 Mobile/15E148 Safari/604.1';
var SEED_HOSTS = [
  'https://dr6skssi3nxbk.cloudfront.net',
  'https://d18ka9rqpfd3lo.cloudfront.net',
  'https://d37n0wjehmw08f.cloudfront.net'
];
var DEFAULT_CDN = 'https://d2pypzndaqisk.cloudfront.net/';
var CACHE_KEY_CRED = 'cloudfront.cred.v2';
// 官方前端 setParameterConfig 内置的 CDN 候选（2026-11-26 实测全部可用），
// 前端脚本解析失败时兜底；lkkwip 为 Go 参考实现（provider_legacy_app.go）的默认 CDN。
var FALLBACK_CDNS = [
  'https://hgghts.rlkfus.cn',
  'https://d18ka9rqpfd3lo.cloudfront.net',
  'https://4a6xf.com',
  'https://sjljsla.lkkwip.cn'
];
// cred 缓存键升到 v2：v1 缓存里没有 cdns 字段，升键强制重新解析一次。
var CACHE_KEY_HOST = 'cloudfront.host.v1';
// 站点对分集地址做防盗链轮换：同一分集的 videoUrl 过一段时间就换新，
// 旧地址不报错而是返回同一个兜底视频（表现为所有剧都播同一个视频）。
// 播放前按剧反查最新详情拿新鲜地址，详情按剧缓存 90 秒避免连播时反复拉取。
var CACHE_KEY_FRESH = 'cloudfront.freshchapters.v1';
var FRESH_TTL = 90 * 1000;
var CACHE_TTL = 10 * 60 * 1000;
// 跨集同段检测：兜底/推广视频无论包装得多真实，站点给不同分集返回的
// 首段地址都是同一条。记录上一次成功播放的首段（去 query 后比较，容忍
// 令牌轮换），本次分集地址不同但首段相同 → 判定为兜底视频，当本线路失败。
var CACHE_KEY_LASTSEG = 'cloudfront.lastseg.v1';
var LASTSEG_TTL = 24 * 60 * 60 * 1000;

function trim(v) {
  if (v === null || v === undefined) return '';
  if (typeof v === 'string') return v.trim();
  if (typeof v === 'number') return String(Math.trunc(v));
  if (typeof v === 'boolean') return String(v);
  return '';
}

function text(node) {
  if (!node || typeof node !== 'object') return '';
  for (var i = 1; i < arguments.length; i++) {
    var v = trim(node[arguments[i]]);
    if (v !== '') return v;
  }
  return '';
}

function intValue(v) {
  if (typeof v === 'number') return Math.trunc(v);
  var m = trim(v).match(/^[+-]?\d+/);
  return m ? parseInt(m[0], 10) : 0;
}

function listOf(node, key) {
  if (!node || typeof node !== 'object') return [];
  return Object.prototype.toString.call(node[key]) === '[object Array]' ? node[key] : [];
}

function bytesOf(v) {
  if (typeof v === 'string') return host.utf8Encode(v);
  return v;
}

function jsonParse(raw, fallback) {
  try { return JSON.parse(raw); } catch (e) { return fallback; }
}

// ---- 前端脚本抓 key（interfaceKey/parameterKey/parameterIv/imgKey），带缓存 ----
function discoverProtocol() {
  var cached = host.cacheGet(CACHE_KEY_CRED);
  var cred = cached ? jsonParse(cached, null) : null;
  if (cred && cred.interfaceKey && cred.paramKey && cred.paramIv) return cred;
  var homeRes = host.fetchText({ url: frontend + '/', referer: frontendOrigin + '/' });
  var home = homeRes && homeRes.body ? homeRes.body : '';
  var m = /["']([^"']*main-[^"']*\.js)["']/.exec(home);
  if (!m) throw new Error('黄果旧版前端未找到 main 脚本');
  var scriptPath = m[1];
  var scriptURL = scriptPath.indexOf('http') === 0 ? scriptPath
    : frontendOrigin + (scriptPath.indexOf('/') === 0 ? scriptPath : '/' + scriptPath);
  var jsRes = host.fetchText({ url: scriptURL, referer: frontendOrigin + '/' });
  var js = jsRes && jsRes.body ? jsRes.body : '';
  function grab(name) {
    // 前端形如 t(ue,"interfaceKey","值") / "interfaceKey":"值"：找 key 后的第一个引号串。
    var needle = '"' + name + '"';
    var at = js.indexOf(needle);
    if (at < 0) at = js.indexOf("'" + name + "'");
    if (at < 0) return '';
    // key 后可能是 ,"值"（真网 t(ue,"key","值")）或 ]="值"（对象字面量），
    // 统一跳过分隔符，取第一个成对的引号串作为值。
    var rest = js.slice(at + needle.length, at + needle.length + 8);
    var qm = /(["'])/.exec(rest);
    if (!qm) return '';
    var quote = qm[1];
    var start = at + needle.length + qm.index;
    var end = js.indexOf(quote, start + 1);
    return end > start + 1 ? js.slice(start + 1, end) : '';
  }
  var interfaceKey = grab('interfaceKey');
  var paramKey = grab('parameterKey');
  var paramIv = grab('parameterIv');
  if (interfaceKey === '' || paramKey === '' || paramIv === '') {
    throw new Error('黄果旧版前端未能解析加密密钥');
  }
  cred = { interfaceKey: interfaceKey, paramKey: paramKey, paramIv: paramIv, imgKey: grab('imgKey'), cdns: grabCdns(js) };
  host.cacheSet(CACHE_KEY_CRED, JSON.stringify(cred), CACHE_TTL);
  return cred;
}

// ---- CDN 候选：从前端脚本提取官方线路列表（JSON.parse('[...]') 形态），失败返回空 ----
function grabCdns(script) {
  var m = /JSON\.parse\(\s*['"](\[\s*(?:"https?:\/\/[^"\s]+"[\s,]*)+\])['"]\s*\)/.exec(script);
  if (!m) return [];
  var list = jsonParse(m[1], null);
  if (!list || list.length === 0) return [];
  var out = [];
  for (var i = 0; i < list.length && out.length < 6; i++) {
    var entry = trim(list[i]).replace(/\/+$/, '');
    if (entry.indexOf('https://') === 0 && out.indexOf(entry) < 0) out.push(entry);
  }
  return out;
}

// ---- API 域探活：逐个 ping/check，成功者缓存；全挂则从前端再发现 ----
function discoverHost(force) {
  if (!force) {
    var cached = host.cacheGet(CACHE_KEY_HOST);
    if (cached) return cached;
  }
  // baseUrl 指向的域优先（真网前端域兼 API 域；测试/自定义部署靠它注入）。
  var candidates = [];
  if (frontendOrigin && frontendOrigin.indexOf('http') === 0) candidates.push(frontendOrigin);
  for (var s = 0; s < SEED_HOSTS.length; s++) {
    if (candidates.indexOf(SEED_HOSTS[s]) < 0) candidates.push(SEED_HOSTS[s]);
  }
  var i;
  for (i = 0; i < candidates.length; i++) {
    try {
      var res = host.fetch({ url: candidates[i] + '/api/app/ping/check', method: 'GET', timeoutMs: 8000,
        headers: { 'User-Agent': UA, 'Accept': '*/*', 'Origin': frontendOrigin, 'Referer': frontendOrigin + '/' } });
      if (res && res.status >= 200 && res.status < 300 && /"code"\s*:\s*"?200"?/.test(res.body || '')) {
        host.cacheSet(CACHE_KEY_HOST, candidates[i], CACHE_TTL);
        return candidates[i];
      }
    } catch (e) { /* 换下一个域 */ }
  }
  // 从前端脚本正则再发现 cloudfront 域（脚本已在 discoverProtocol 读过，可重取）。
  try {
    var homeR = host.fetchText({ url: frontend + '/', referer: frontendOrigin + '/' });
    var home = homeR && homeR.body ? homeR.body : '';
    var m = /["']([^"']*main-[^"']*\.js)["']/.exec(home);
    if (m) {
      var su = m[1].indexOf('http') === 0 ? m[1] : frontendOrigin + (m[1].indexOf('/') === 0 ? m[1] : '/' + m[1]);
      var jsR = host.fetchText({ url: su, referer: frontendOrigin + '/' });
      var js = jsR && jsR.body ? jsR.body : '';
      var re = /(https:\/\/)[a-z0-9]+\.cloudfront\.net/g;
      var found;
      while ((found = re.exec(js)) !== null) {
        var h = found[0];
        if (candidates.indexOf(h) < 0) candidates.push(h);
      }
      for (i = 1; i < candidates.length; i++) {
        try {
          var res2 = host.fetch({ url: candidates[i] + '/api/app/ping/check', method: 'GET', timeoutMs: 8000,
            headers: { 'User-Agent': UA, 'Accept': '*/*', 'Origin': frontendOrigin, 'Referer': frontendOrigin + '/' } });
          if (res2 && /"code"\s*:\s*"?200"?/.test(res2.body || '')) {
            host.cacheSet(CACHE_KEY_HOST, candidates[i], CACHE_TTL);
            return candidates[i];
          }
        } catch (e2) { /* next */ }
      }
    }
  } catch (e3) { /* fall through */ }
  return candidates[0];
}

// ---- 请求参数加密：AES-CBC(JSON, key, iv) → base64 ----
function encryptParams(params, cred) {
  var raw = host.utf8Encode(JSON.stringify(params));
  var enc = host.aesCbcEncrypt(host.utf8Encode(cred.paramKey), host.utf8Encode(cred.paramIv), raw);
  return host.base64Encode(enc);
}

// ---- 响应解密：key/iv 由 interfaceKey + data 前12字节派生（复刻 decryptResponse）----
function decryptData(b64, cred) {
  var o = host.base64Decode(b64);
  var i = o.slice(0, 12);
  var r = host.utf8Encode(cred.interfaceKey).concat(i);
  var half = Math.floor(r.length / 2);
  var sha = host.sha256(r);
  var s = sha.slice(8, 24);
  var c = s.concat(r.slice(0, half));
  var a = r.slice(half).concat(s);
  var d = host.sha256(c);
  var f = host.sha256(a);
  var key = d.slice(0, 8).concat(f.slice(8, 24)).concat(d.slice(24, 32));
  var iv = f.slice(0, 4).concat(d.slice(12, 20)).concat(f.slice(28, 32));
  var plain = host.aesCbcDecrypt(key, iv, o.slice(12));
  if (plain.length > 0) {
    var pad = plain[plain.length - 1];
    if (pad > 0 && pad <= 16) plain = plain.slice(0, plain.length - pad);
  }
  return host.utf8Decode(plain);
}

// ---- 访客登录（POST），带缓存；token 失效时 force 重登 ----
// 登录失败时先强制重探 API 域再试一次：缓存的域名可能已失效（CloudFront 在国内
// 时通时断），直接报错会让用户卡在「访客登录失败」，重探可自愈。
function ensureSession(force) {
  var cached = host.cacheGet(CACHE_KEY_CRED + '.session');
  var session = cached ? jsonParse(cached, null) : null;
  if (session && session.token && !force) return session;
  var cred = discoverProtocol();
  var dev = host.hexEncode(host.randomBytes(16)).toUpperCase().slice(0, 16) + String(Date.now());
  var enc = encryptParams({ devID: dev, sysType: 'ios', isAppStore: false }, cred);
  function postLogin(hostBase) {
    return host.fetch({ url: hostBase + '/api/app/mine/login/h5', method: 'POST', timeoutMs: 20000,
      headers: { 'User-Agent': UA, 'Accept': 'application/json', 'Content-Type': 'application/json',
        'temp': 'test', 'X-User-Agent': XUA_TMPL.replace('{dev}', dev),
        'Origin': frontendOrigin, 'Referer': frontendOrigin + '/' },
      body: JSON.stringify({ data: enc }) });
  }
  var res = postLogin(discoverHost());
  var env = jsonParse(res.body, null);
  // 网络不通或返回无效时，强制重探域名（绕过 10 分钟缓存）再试一次。
  if (!env || trim(env.code) !== '200') {
    if (force !== 'reprobe') {
      res = postLogin(discoverHost(true));
      env = jsonParse(res.body, null);
    }
  }
  if (!env || trim(env.code) !== '200') {
    // 区分三类失败，提示更可判断：①连不上站点（网络问题）；②网关异常
    // （CloudFront 波动，5xx 或返回 HTML 错误页）；③站点拒绝当前网络
    // （限流/风控，403/429，或业务码非 200——多为同一 IP 反复登录触发）。
    if (trim(res.body) === '') throw new Error('黄果旧版站点连接失败，请检查网络后重试（可尝试切换 WiFi/流量或设置代理）');
    var status = res.status === undefined || res.status === null ? 0 : Number(res.status) || 0;
    if (status >= 500 || trim(res.body).indexOf('<') === 0) {
      throw new Error('黄果旧版站点网关暂时异常（CloudFront 波动），请稍后重试或切换网络');
    }
    if (status === 403 || status === 429) {
      throw new Error('黄果旧版站点拒绝了当前网络的登录请求（疑似限流），请切换 WiFi/流量或半小时后再试');
    }
    var msg = env && env.msg ? trim(env.msg) : '';
    throw new Error('黄果旧版访客登录失败' + (msg !== '' ? '：' + msg : '（站点返回异常，请稍后重试或换网）'));
  }
  var payload = jsonParse(decryptData(env.data, cred), null) || {};
  if (payload.token === '' || payload.token === undefined) throw new Error('黄果旧版登录未返回令牌');
  session = { token: payload.token, dev: dev };
  host.cacheSet(CACHE_KEY_CRED + '.session', JSON.stringify(session), CACHE_TTL);
  return session;
}

// ---- 统一 API 调用：GET + 加密 query；解 envelope；token 5005 失效重登重试 ----
function apiGet(apiPath, params, retry) {
  var cred = discoverProtocol();
  var session = ensureSession(false);
  var url = discoverHost() + apiPath;
  if (params !== undefined && params !== null) url += '?data=' + encodeURIComponent(encryptParams(params, cred));
  var res = host.fetch({ url: url, method: 'GET', timeoutMs: 20000,
    headers: { 'User-Agent': UA, 'Accept': 'application/json', 'temp': 'test',
      'X-User-Agent': XUA_TMPL.replace('{dev}', session.dev), 'Authorization': session.token,
      'Origin': frontendOrigin, 'Referer': frontendOrigin + '/' } });
  var env = jsonParse(res.body, null);
  // 与登录同模式：网络不通或返回无效时，强制重探域名再试一次（缓存域名可能已失效）。
  if (!env && retry !== true) {
    discoverHost(true);
    return apiGet(apiPath, params, true);
  }
  if (!env) throw new Error('黄果旧版接口返回无效数据');
  var code = trim(env.code);
  if (code !== '' && code !== '200' && code !== '0') {
    if (code === '5005' && retry !== true) {
      ensureSession(true);
      return apiGet(apiPath, params, true);
    }
    throw new Error('黄果旧版 API 错误 ' + code + '：' + trim(env.msg));
  }
  var raw = env.data === undefined || env.data === null ? '' : env.data;
  if (typeof raw === 'object') return raw;
  var payload = trim(env.hash) !== '' && trim(env.hash) !== 'false' && trim(env.hash) !== '0' && raw !== ''
    ? decryptData(raw, cred) : raw;
  var decoded = jsonParse(payload, null);
  if (decoded === null) throw new Error('黄果旧版接口数据无法解析');
  return decoded;
}

function categories() {
  var tabs = apiGet('/api/app/playlet-tab/all', null);
  var rows = Object.prototype.toString.call(tabs) === '[object Array]' ? tabs : (tabs.list || []);
  var out = [];
  for (var i = 0; i < rows.length; i++) {
    var id = text(rows[i], 'id', 'ID');
    if (id === '') continue;
    out.push({ id: id, name: text(rows[i], 'name', 'Name') || '分类' });
  }
  return out;
}

function dramaFromNode(node, tabName) {
  if (!node || typeof node !== 'object') return null;
  var id = text(node, 'id', 'ID', 'sourceId');
  if (id === '') return null;
  var cover = '';
  var coverKeys = ['cover', 'coverUrl', 'cover_url', 'image', 'imageUrl', 'image_url',
    'img', 'pic', 'picture', 'poster', 'thumb', 'thumbnail'];
  for (var c = 0; c < coverKeys.length; c++) {
    var cv = node[coverKeys[c]];
    if (typeof cv === 'string' && cv.indexOf('http') === 0) { cover = cv; break; }
  }
  var total = intValue(node.totalEpisode !== undefined ? node.totalEpisode
    : (node.total_episode !== undefined ? node.total_episode
      : (node.episodeCount !== undefined ? node.episodeCount
        : (node.episode_count !== undefined ? node.episode_count : node.total))));
  var cat = text(node, 'categoryName', 'category_name', 'typeName', 'type_name', 'sortName', 'sort_name', 'category') || tabName;
  return {
    id: host.dramaId(id), source: sourceId, sourceId: id,
    title: text(node, 'title', 'name'), name: text(node, 'name', 'title'),
    intro: text(node, 'desc', 'description', 'summary', 'intro'),
    cover: cover, episodeCount: total, category: cat, channelName: tabName || sourceName,
    tags: text(node, 'tags') !== '' ? String(node.tags).split(/[,，、]+/) : []
  };
}

function catalogPage(pageNumber, category) {
  var page = pageNumber > 0 ? pageNumber : 1;
  var tabs = categories();
  var chosen = [];
  for (var i = 0; i < tabs.length; i++) {
    if (category === '' || category === tabs[i].id) chosen.push(tabs[i]);
  }
  if (chosen.length === 0) throw new Error('黄果旧版分类已调整，请刷新');
  var pageSize = 30;
  var items = [];
  var seen = {};
  var hasMore = false;
  for (var k = 0; k < chosen.length; k++) {
    var result = apiGet('/api/app/playlet/home/tab/' + encodeURIComponent(chosen[k].id),
      { pageNumber: String(page), pageSize: String(pageSize), tabSortType: '1' });
    var rows = listOf(result, 'list');
    hasMore = hasMore || rows.length >= pageSize;
    for (var j = 0; j < rows.length; j++) {
      var drama = dramaFromNode(rows[j], chosen[k].name);
      if (!drama || drama.id === '' || seen[drama.id]) continue;
      seen[drama.id] = true;
      items.push(drama);
    }
  }
  return { items: items, hasMore: hasMore };
}

function detail(sourceID) {
  var id = trim(sourceID);
  if (id === '') throw new Error('黄果旧版剧集 ID 无效');
  var d = apiGet('/api/app/playlet/detail/' + encodeURIComponent(id), null);
  var drama = dramaFromNode(d, '') || {};
  drama.id = host.dramaId(id);
  drama.source = sourceId;
  drama.sourceId = id;
  drama.title = text(d, 'title', 'name') || drama.title;
  drama.name = text(d, 'name', 'title') || drama.name;
  var rows = listOf(d, 'chapters');
  if (rows.length === 0) rows = listOf(apiGet('/api/app/playlet-chapter/list/' + encodeURIComponent(id), null), 'list');
  var chapters = [];
  for (var i = 0; i < rows.length; i++) {
    var row = rows[i];
    var chapterID = text(row, 'id', 'ID') || String(i + 1);
    var number = intValue(row.currentEpisode !== undefined ? row.currentEpisode
      : (row.episode !== undefined ? row.episode : row.number));
    if (number <= 0) number = i + 1;
    chapters.push({
      id: host.dramaId(id) + ':' + number,
      source: sourceId,
      title: text(row, 'title') || ('第' + number + '集'),
      currentEpisode: number,
      videoUrl: text(row, 'videoUrl', 'video_url', 'url', 'playUrl'),
      referer: frontendOrigin + '/'
    });
  }
  if (chapters.length === 0) throw new Error('黄果旧版未返回可播放分集');
  chapters.sort(function (a, b) { return a.currentEpisode - b.currentEpisode; });
  if (drama.episodeCount === undefined || intValue(drama.episodeCount) <= 0) drama.episodeCount = chapters.length;
  return { drama: drama, chapters: chapters };
}

function search(pageNumber, query) {
  // 黄果旧版无在线搜索，走本地分类缓存过滤（与 Go 语义一致：不匹配返回空）。
  var keyword = trim(query);
  if (keyword === '') return { items: [], hasMore: false };
  var items = [];
  var seen = {};
  var tabs = categories();
  for (var i = 0; i < tabs.length && items.length < 60; i++) {
    var result = apiGet('/api/app/playlet/home/tab/' + encodeURIComponent(tabs[i].id),
      { pageNumber: '1', pageSize: '30', tabSortType: '1' });
    var rows = listOf(result, 'list');
    for (var j = 0; j < rows.length; j++) {
      var drama = dramaFromNode(rows[j], tabs[i].name);
      if (!drama || drama.id === '' || seen[drama.id]) continue;
      seen[drama.id] = true;
      if (drama.title.indexOf(keyword) >= 0 || drama.intro.indexOf(keyword) >= 0) items.push(drama);
    }
  }
  return { items: items, hasMore: false };
}

// ---- 新鲜分集地址：站点轮换防盗链地址，App 侧缓存的章节可能已过期 ----
// 过期地址不报错而是返回兜底视频，所以每次播放前都反查一次最新详情。
// dramaId 形如 "cloudfront:<详情ID>"（host.dramaId 拼装），剥前缀取详情 ID；
// 反查失败（网络抖动等）返回空串，回落用 App 传入的原地址。
function freshChapters(dramaId) {
  var bare = trim(dramaId);
  if (bare === '') return null;
  var colon = bare.indexOf(':');
  if (colon >= 0) bare = bare.slice(colon + 1);
  if (bare === '') return null;
  var cached = host.cacheGet(CACHE_KEY_FRESH + bare);
  var list = cached ? jsonParse(cached, null) : null;
  if (list) return list;
  var det = detail(bare);
  var rows = det && det.chapters ? det.chapters : [];
  list = [];
  for (var i = 0; i < rows.length; i++) {
    list.push({ n: intValue(rows[i].currentEpisode), u: trim(rows[i].videoUrl) });
  }
  if (list.length === 0) return null;
  host.cacheSet(CACHE_KEY_FRESH + bare, JSON.stringify(list), FRESH_TTL);
  return list;
}

function resolveMedia(task) {
  var chapter = task && task.chapter ? task.chapter : {};
  var address = trim(chapter.videoUrl);
  if (address === '') throw new Error('此分集没有可用的播放地址');
  var cred = discoverProtocol();
  var session = ensureSession(false);
  if (address.indexOf('http') !== 0) {
    // 防盗链轮换：App 缓存的地址可能已过期（过期会播到同一个兜底视频），
    // 先按剧反查最新详情，用新鲜地址替换；反查失败才沿用原地址。
    try {
      var episode = intValue(chapter.currentEpisode);
      var list = freshChapters(task && task.dramaId);
      if (list) {
        for (var f = 0; f < list.length; f++) {
          if (intValue(list[f].n) === episode && trim(list[f].u) !== '') { address = trim(list[f].u); break; }
        }
      }
    } catch (freshErr) { /* 反查失败沿用原地址 */ }
    // 同一分集的 m3u8 在不同 CDN 域名下内容一致（c 参数决定分段落点）：
    // 候选 = 前端域 + 官方前端内置线路（解析失败用内置表），主线路取第一个
    // 能出播放列表的候选，其余候选依次作为备用线路交给播放器切线。
    var candidates = [];
    var cdnList = cred.cdns && cred.cdns.length ? cred.cdns : FALLBACK_CDNS;
    var pool = [frontendOrigin].concat(cdnList);
    for (var i = 0; i < pool.length; i++) {
      var cdn = trim(pool[i]).replace(/\/+$/, '');
      if (cdn !== '' && candidates.indexOf(cdn) < 0) candidates.push(cdn);
    }
    // 站点对不接受的下发请求不报错，而是返回一份「推广视频」播放列表
    // （分段落在 bktadminup 路径，段数极少）。它看起来合法，若照单全收
    // 就会一直播推广视频；识别到后当作本线路失败，换下一条线路再试。
    function isPromoPlaylist(playlist) {
      if (!playlist) return false;
      if (playlist.indexOf('bktadminup') >= 0) return true;
      var segs = playlist.split('\n').filter(function (l) { return l.indexOf('http') === 0; }).length;
      return segs > 0 && segs <= 2 && playlist.indexOf('#EXT-X-STREAM-INF') < 0;
    }
    // 跨集同段检测的辅助：取播放列表首段地址（去 query），读上次成功记录。
    function firstSegmentUrl(playlist) {
      if (!playlist) return '';
      var lines = playlist.split('\n');
      for (var q = 0; q < lines.length; q++) {
        var l = trim(lines[q]);
        if (l.indexOf('http') === 0) return l.replace(/\?.*$/, '');
      }
      return '';
    }
    function lastSegRecord() {
      var raw = host.cacheGet(CACHE_KEY_LASTSEG);
      var rec = raw ? jsonParse(raw, null) : null;
      return rec && rec.a && rec.s ? rec : null;
    }
    // 一轮换线：按候选 CDN 逐个出播放列表，识别到推广就当本线路失败。
    // apiHost 单独成参：主域全挂时可换种子域重扫（CloudFront 国内时通时断）。
    function sweepLines(sess, apiHost) {
      var got = null, err = null, promo = false;
      // 本次分集地址（去 query）：与上次成功播放的地址不同才参与同段判定，
      // 同一分集重播首段相同属正常，不能误判。
      var normAddr = address.replace(/\?.*$/, '');
      for (var k = 0; k < candidates.length; k++) {
        var line = apiHost + '/api/app/vid/h5/m3u8/' + encodeURIComponent(address) +
          '?token=' + encodeURIComponent(sess.token) + '&c=' + encodeURIComponent(candidates[k]);
        try {
          got = host.prepareWebMedia({ url: line, referer: frontendOrigin + '/' }, sourceName);
          if (isPromoPlaylist(got.playlist)) {
            promo = true;
            got = null;
            continue;
          }
          // 形态上像正片、但首段与上次成功播放完全一致且分集地址已换：
          // 这是兜底视频的「真实形态」，照单全收就会全站同画，当本线路失败。
          var seg = firstSegmentUrl(got.playlist);
          var prev = lastSegRecord();
          if (seg !== '' && prev && prev.a !== normAddr && prev.s === seg) {
            promo = true;
            got = null;
            continue;
          }
          var variants = [];
          for (var j = k + 1; j < candidates.length; j++) {
            variants.push({
              url: apiHost + '/api/app/vid/h5/m3u8/' + encodeURIComponent(address) +
                '?token=' + encodeURIComponent(sess.token) + '&c=' + encodeURIComponent(candidates[j]),
              referer: frontendOrigin + '/'
            });
          }
          if (variants.length > 0) got.variants = variants;
          // 记录本次成功播放的分集地址与首段，供后续分集做同段判定。
          if (seg !== '') {
            host.cacheSet(CACHE_KEY_LASTSEG, JSON.stringify({ a: normAddr, s: seg }), LASTSEG_TTL);
          }
          return { media: got };
        } catch (error) {
          // 当前候选出不了播放列表（宕机/被墙等）时换下一个 CDN，全挂才报错。
          err = error;
        }
      }
      return { promo: promo, err: err };
    }
    var primaryHost = discoverHost();
    var out = sweepLines(session, primaryHost);
    if (!out.media && out.promo) {
      // 全线路被下发推广：站点可能按会话（而非仅按 IP）下发，换一个全新
      // 访客会话（顺带强制重探 API 域）再扫一轮；仍是推广才报换网提示。
      try {
        out = sweepLines(ensureSession('reprobe'), discoverHost());
      } catch (sessionErr) { /* 换会话失败，按原结果处理 */ }
    }
    if (!out.media && !out.promo) {
      // 主 API 域全挂：换种子域重扫一轮（token 对同族 API 域通用）。
      for (var s = 0; s < SEED_HOSTS.length && !out.media; s++) {
        if (SEED_HOSTS[s] === primaryHost) continue;
        out = sweepLines(session, SEED_HOSTS[s]);
      }
    }
    if (out.media) return out.media;
    if (out.promo) {
      // 所有线路都被下发推广视频：多为站点对当前网络风控（换 WiFi/流量或
      // 设置代理通常可解），也可能是地址已被站点作废。
      throw new Error('黄果旧版站点对当前网络下发了推广视频，请切换 WiFi/流量或设置代理后重试');
    }
    throw out.err || new Error('黄果旧版所有线路均不可用，请稍后重试');
  }
  var media = host.prepareWebMedia({ url: address, referer: frontendOrigin + '/' }, sourceName);
  return media;
}

module.exports = {
  categories: categories,
  catalogPage: catalogPage,
  detail: detail,
  search: search,
  resolveMedia: resolveMedia
};
