//! 第 76 单元：封面地址族与杂项工具第五批的 Rust 移植。
//!
//! 对应 `core/portapi_misc_small3.go` 的 13 个导出。语义坑：
//! - 业务错误统一 `Ok("ERR:...")`（桥接层对 Err 通道 unwrap panic）；
//! - 出参 nil 切片序列化为 "null"（uniqueChapters 的 nil 入参路径）；
//! - sortProviderChapters 比较器用活跃下标（fallback=i+1 随排序位置变化），
//!   必须逐行移植 Go sort.SliceStable（insertionSort 块 20 + symMerge）；
//! - legacyCoverURL 对 url.Parse 失败返回 ""（不是 ERR）；
//! - repairLegacyCoverURL 平铺三参数，且传给 legacyCoverURL 的字符串也要
//!   先过 coverPathFromAny 的字符串归一。

#![allow(clippy::too_many_arguments)]

use go_compat::gocover::{url_hostname, valid_native_cover_url};
use go_compat::gostruct::{Chapter, decode_chapter, err_top, marshal_chapter};
use go_compat::gotime::{format_rfc3339, parse_rfc3339};
use go_compat::htmlent::unescape_string;
use go_compat::json::{Kind, Node, go_quote, parse as json_parse};
use go_compat::stdlib::{go_to_lower, resolve_reference, url_parse};
use portapi_heitao_rs::port::chapter_episode_number;
use portapi_helpers_rs::port::redact_error_string;
use portapi_jsmanifest_rs::port::js_module_prepend;
use portapi_merge_rs::port::{cover_path_from_any, provider_split_drama_id};

/// Go: doubanReferer（provider_rankings_douban.go）。
const DOUBAN_REFERER: &str = "https://m.douban.com/";
/// Go: sourceDouban。
const SOURCE_DOUBAN: &str = "douban";
/// Go: sourceCloudFront（provider.SourceCloudFront）。
const SOURCE_CLOUDFRONT: &str = "cloudfront";
/// Go: sourceHuangdou。
const SOURCE_HUANGDOU: &str = "huangdou";
/// Go: defaultCDNURL 的主机名（config_defaults.go）。
const DEFAULT_CDN_HOSTNAME: &str = "sjljsla.lkkwip.cn";
/// 内置索引地址链（js_module_index.go jsModuleIndexAddresses）。
const BUILTIN_INDEX_ADDRESSES: [&str; 3] = [
    "https://guocheng1378.dpdns.org/modules/index.json",
    "https://cdn.jsdelivr.net/gh/guocheng1378/guoapp-modules@main/index.json",
    "https://raw.githubusercontent.com/guocheng1378/guoapp-modules/main/index.json",
];
/// 内置文件模板链（js_module_index.go jsModuleFileAddresses）。
const BUILTIN_FILE_ADDRESSES: [&str; 3] = [
    "https://guocheng1378.dpdns.org/modules/%[2]s/%[3]s",
    "https://cdn.jsdelivr.net/gh/%s@%s/%s",
    "https://raw.githubusercontent.com/%s/%s/%s",
];

/// 构造字符串型 Node（coverPathFromAny 的字符串分支消费）。
#[rustfmt::skip]
fn string_node(s: &str) -> Node {
    Node { kind: Kind::String, start: 0, end: 0, bool_val: false, num: 0.0, lit: String::new(), str_val: s.to_string(), arr: Vec::new(), obj: Vec::new() }
}

/// Go: legacyCoverURL 主体（coverPathFromAny + TrimSpace 之后的逻辑）。
fn legacy_cover_body(address: String) -> String {
    if address.is_empty() {
        return String::new();
    }
    let address = if address.starts_with("//") { format!("https:{address}") } else { address };
    // Go: url.Parse 失败或带用户信息 → ""（不是 ERR）。
    let Ok(parsed) = url_parse(&address) else {
        return String::new();
    };
    if parsed.user.is_some() {
        return String::new();
    }
    if parsed.is_abs() {
        return if valid_native_cover_url(&parsed) { address } else { String::new() };
    }
    if address.contains("..") || address.contains("://") {
        return String::new();
    }
    let address = address.trim_start_matches('/').to_string();
    if address.starts_with("upload/") || address.starts_with("upload_01/") {
        return format!("https://pic.zdmhyg.cn/{address}");
    }
    format!("https://zzzznnn.lkkwip.cn/{address}")
}

/// Go: legacyCoverURL 收字符串入参（repair 路径）：先过 coverPathFromAny
/// 的字符串归一，再走主体。
fn legacy_cover_from_string(raw: &str) -> String {
    legacy_cover_body(cover_path_from_any(Some(&string_node(raw))).trim().to_string())
}

/// 解码顶层 []core.Chapter：null → 空表（is_null 区分 nil/空），数组逐元素
/// 解码（错误路径 ".0.vip"）；出错时返回已带 "ERR:" 前缀的消息。
fn decode_chapter_slice(text: &str) -> (Vec<Chapter>, bool, Option<String>) {
    let data = text.as_bytes();
    let node = match json_parse(data) {
        Ok(node) => node,
        Err(message) => return (Vec::new(), false, Some(format!("ERR:{message}"))),
    };
    let is_null = node.kind == Kind::Null;
    let mut chapters = Vec::new();
    if let Kind::Array = node.kind {
        for (index, item) in node.arr.iter().enumerate() {
            // 元素非对象/非 null 时 Go 报 core.Chapter（decode_chapter 固定 provider.Chapter）。
            match item.kind {
                Kind::Object | Kind::Null => match decode_chapter(item, data, &format!(".{index}")) {
                    Ok(chapter) => chapters.push(chapter),
                    Err(message) => return (Vec::new(), false, Some(format!("ERR:{message}"))),
                },
                _ => {
                    return (Vec::new(), false, Some(format!("ERR:{}", err_top(item, "core.Chapter"))));
                }
            }
        }
    } else if !is_null {
        return (Vec::new(), false, Some(format!("ERR:{}", err_top(&node, "[]core.Chapter"))));
    }
    (chapters, is_null, None)
}

/// `func PortLegacyCoverURL(valueJSON string) string`：任意 JSON 值 → 旧版封面地址。
pub fn port_legacy_cover_url(value_json: String) -> Result<String, String> {
    let node = match json_parse(value_json.as_bytes()) {
        Ok(node) => node,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    Ok(legacy_cover_body(cover_path_from_any(Some(&node)).trim().to_string()))
}

/// `func PortRepairLegacyCoverURL(id, source, cover string) string`：云前置封面修复。
pub fn port_repair_legacy_cover_url(id: String, source: String, cover: String) -> Result<String, String> {
    // Go: sourceFromDramaID(id) —— SplitDramaID 的 source，失败给 ""。
    let (id_source, _, ok) = provider_split_drama_id(&id);
    if (ok && id_source == SOURCE_CLOUDFRONT) || source == SOURCE_CLOUDFRONT {
        if let Ok(address) = url_parse(&cover)
            && url_hostname(&address).eq_ignore_ascii_case(DEFAULT_CDN_HOSTNAME)
        {
            // 命中默认 CDN：剥 scheme/host 后按相对地址重推（Go: address.String()）。
            let mut stripped = address;
            stripped.scheme = String::new();
            stripped.host = Vec::new();
            return Ok(legacy_cover_from_string(&stripped.to_url_string()));
        }
        return Ok(legacy_cover_from_string(&cover));
    }
    Ok(cover)
}

/// `func PortNativeCoverReferer(source, address, cloudfrontBase, huangdouHost, sourceBase string) string`：
/// 封面下载 Referer 推导（基准地址注入版）。
pub fn port_native_cover_referer(
    source: String,
    address: String,
    cloudfront_base: String,
    huangdou_host: String,
    source_base: String,
) -> Result<String, String> {
    let parsed = url_parse(&address).ok();
    let hostname = parsed.as_ref().map(url_hostname);
    // 豆瓣图片 CDN：非豆瓣域 Referer 一律 403，必须带站内 Referer。
    if source == SOURCE_DOUBAN || hostname.as_deref().map(|h| go_to_lower(h).ends_with("doubanio.com")).unwrap_or(false)
    {
        return Ok(DOUBAN_REFERER.to_string());
    }
    // 百度图片中转：带 Referer 判盗链 400，一律不发。
    if hostname.as_deref().map(|h| go_to_lower(h).ends_with(".baidu.com")).unwrap_or(false) {
        return Ok(String::new());
    }
    if source == SOURCE_CLOUDFRONT
        && hostname
            .as_deref()
            .map(|h| go_to_lower(h).ends_with(".zdmhyg.cn") || h.eq_ignore_ascii_case("pic.tuafjz.cn"))
            .unwrap_or(false)
    {
        return Ok(format!("{cloudfront_base}/"));
    }
    if source == SOURCE_HUANGDOU {
        if let Some(parsed) = &parsed {
            let host = url_hostname(parsed);
            if host.eq_ignore_ascii_case("tideember.cc") || host.eq_ignore_ascii_case("xqjurgek.top") {
                return Ok(format!("{}://{}/home", parsed.scheme, String::from_utf8_lossy(&parsed.host)));
            }
        }
        let host = if huangdou_host.is_empty() { source_base } else { huangdou_host };
        return Ok(format!("{host}/home"));
    }
    Ok(format!("{source_base}/"))
}

/// Go: newerModuleVersion 的 parse —— 恰三段、每段 Atoi（strconv.Atoi：可选
/// 正负号 + 纯数字）后 ≥0（"+1" 合法、"-1" 无效）。
fn parse_version(version: &str) -> Option<[i64; 3]> {
    let parts: Vec<&str> = version.trim().split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut numbers = [0i64; 3];
    for (index, part) in parts.iter().enumerate() {
        numbers[index] = part.trim().parse::<i64>().ok()?;
        if numbers[index] < 0 {
            return None;
        }
    }
    Some(numbers)
}

/// `func PortNewerModuleVersion(candidate, current string) string`：三段版本号比较。
pub fn port_newer_module_version(candidate: String, current: String) -> Result<String, String> {
    let newer = matches!((parse_version(&candidate), parse_version(&current)), (Some(n), Some(i)) if n > i);
    Ok(if newer { "true".to_string() } else { "false".to_string() })
}

/// `func PortResolveProviderURL(baseURL, ref string) string`：相对地址补协议转绝对。
pub fn port_resolve_provider_url(base_url: String, reference: String) -> Result<String, String> {
    let mut reference = unescape_string(&reference);
    reference = reference.trim().to_string();
    if reference.is_empty() {
        return Ok(String::new());
    }
    let reference = reference.replace("\\/", "/");
    if reference.starts_with("//") {
        return Ok(format!("https:{reference}"));
    }
    let Ok(parsed) = url_parse(&reference) else {
        return Ok(reference);
    };
    if parsed.is_abs() {
        let mut absolute = parsed;
        if absolute.scheme == "http" {
            absolute.scheme = "https".to_string();
        }
        return Ok(absolute.to_url_string());
    }
    let Ok(base) = url_parse(&base_url) else {
        return Ok(reference);
    };
    let mut resolved = resolve_reference(&base, &parsed);
    if resolved.scheme == "http" {
        resolved.scheme = "https".to_string();
    }
    Ok(resolved.to_url_string())
}

/// `func PortRehostProviderURL(rawURL, mirror string) string`：镜像换域。
pub fn port_rehost_provider_url(raw_url: String, mirror: String) -> Result<String, String> {
    // 包装层固定文案：原函数收 *url.URL，nil 由调用方保证。
    let Ok(parsed) = url_parse(&raw_url) else {
        return Ok("ERR:invalid URL".to_string());
    };
    let Ok(mirror_url) = url_parse(&mirror) else {
        return Ok(String::new());
    };
    if mirror_url.host.is_empty() {
        return Ok(String::new());
    }
    let mut copy_url = parsed;
    copy_url.scheme = mirror_url.scheme;
    copy_url.host = mirror_url.host;
    Ok(copy_url.to_url_string())
}

/// `func PortUniqueChapters(chaptersJSON string) string`：按 ID/VideoURL/下标去重。
pub fn port_unique_chapters(chapters_json: String) -> Result<String, String> {
    let (chapters, _, error) = decode_chapter_slice(&chapters_json);
    if let Some(message) = error {
        return Ok(message);
    }
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Chapter> = Vec::new();
    for (index, chapter) in chapters.into_iter().enumerate() {
        let mut key = chapter.id.clone();
        if key.is_empty() {
            key = chapter.video_url.clone();
        }
        if key.is_empty() {
            key = format!("idx_{index}");
        }
        if !seen.insert(key) {
            continue;
        }
        out.push(chapter);
    }
    // Go: out 只在 append 时分配 —— 入参空/全过滤 → nil → "null"。
    if out.is_empty() {
        return Ok("null".to_string());
    }
    let parts: Vec<String> = out.iter().map(marshal_chapter).collect();
    Ok(format!("[{}]", parts.join(",")))
}

// ---------- Go sort.SliceStable 逐行移植（zsortfunc.go） ----------
// 比较器读活跃下标（fallback=i+1 随排序位置变化），换任何等价稳定排序都会
// 得到不同结果，必须保持 Go 的交换序列；为保结构紧凑对排序段跳过 rustfmt。

/// 比较器：集数（fallback = 活跃下标 + 1）优先，平手比 ID。
fn chapter_less(data: &[Chapter], i: usize, j: usize) -> bool {
    let ei = chapter_episode_number(&data[i], i as i64 + 1);
    let ej = chapter_episode_number(&data[j], j as i64 + 1);
    if ei != ej {
        return ei < ej;
    }
    data[i].id < data[j].id
}

#[rustfmt::skip]
fn sort_impl(data: &mut [Chapter]) {
    let n = data.len();
    // Go insertionSort_func：块内插入排序。
    fn insertion_sort(data: &mut [Chapter], a: usize, b: usize) {
        for i in a + 1..b {
            let mut j = i;
            while j > a && chapter_less(data, j, j - 1) { data.swap(j, j - 1); j -= 1; }
        }
    }
    // Go swapRange_func。
    fn swap_range(data: &mut [Chapter], a: usize, b: usize, n: usize) {
        for i in 0..n { data.swap(a + i, b + i); }
    }
    // Go rotate_func。
    fn rotate(data: &mut [Chapter], a: usize, m: usize, b: usize) {
        let mut i = m - a;
        let mut j = b - m;
        while i != j {
            if i > j { swap_range(data, m - i, m, j); i -= j; }
            else { swap_range(data, m - i, m + j - i, i); j -= i; }
        }
        swap_range(data, m - i, m, i);
    }
    // Go symMerge_func。
    fn sym_merge(data: &mut [Chapter], a: usize, m: usize, b: usize) {
        if m - a == 1 {
            // 二分找最低 i 使 data[i] >= data[a]，逐位换到 i 前一格。
            let (mut i, mut j) = (m, b);
            while i < j { let h = (i + j) / 2; if chapter_less(data, h, a) { i = h + 1; } else { j = h; } }
            for k in a..i - 1 { data.swap(k, k + 1); }
            return;
        }
        if b - m == 1 {
            // 二分找最低 i 使 data[i] > data[m]，逐位换到 i。
            let (mut i, mut j) = (a, m);
            while i < j { let h = (i + j) / 2; if !chapter_less(data, m, h) { i = h + 1; } else { j = h; } }
            let mut k = m;
            while k > i { data.swap(k, k - 1); k -= 1; }
            return;
        }
        let mid = (a + b) / 2;
        let n = mid + m;
        let (mut start, mut r) = if m > mid { (n - b, mid) } else { (a, m) };
        let p = n - 1;
        while start < r {
            let c = (start + r) / 2;
            if !chapter_less(data, p - c, c) { start = c + 1; } else { r = c; }
        }
        let end = n - start;
        if start < m && m < end { rotate(data, start, m, end); }
        if a < start && start < mid { sym_merge(data, a, start, mid); }
        if mid < end && end < b { sym_merge(data, mid, end, b); }
    }
    // Go stable_func：块 20 插入排序 + 倍增 symMerge。
    let (mut a, mut b) = (0, 20);
    while b <= n { insertion_sort(data, a, b); a = b; b += 20; }
    insertion_sort(data, a, n);
    let mut block_size = 20;
    while block_size < n {
        let (mut a, mut b) = (0, 2 * block_size);
        while b <= n { sym_merge(data, a, a + block_size, b); a = b; b += 2 * block_size; }
        let m = a + block_size;
        if m < n { sym_merge(data, a, m, n); }
        block_size *= 2;
    }
}

/// `func PortSortProviderChapters(chaptersJSON string) string`：集数稳定排序。
pub fn port_sort_provider_chapters(chapters_json: String) -> Result<String, String> {
    let (mut chapters, is_null, error) = decode_chapter_slice(&chapters_json);
    if let Some(message) = error {
        return Ok(message);
    }
    sort_impl(&mut chapters);
    // Go: 入参 null → nil 切片 → "null"；入参 [] → 空切片 → "[]"。
    if is_null {
        return Ok("null".to_string());
    }
    let parts: Vec<String> = chapters.iter().map(marshal_chapter).collect();
    Ok(format!("[{}]", parts.join(",")))
}

/// `func PortRedactConfiguredString(text, token, aesKeyHex, interfaceKey, paramKey, paramIV string) string`：
/// 五个配置密钥逐个替换后走 redactErrorString。
pub fn port_redact_configured_string(
    text: String,
    token: String,
    aes_key_hex: String,
    interface_key: String,
    param_key: String,
    param_iv: String,
) -> Result<String, String> {
    let mut value = text;
    for secret in [token, aes_key_hex, interface_key, param_key, param_iv] {
        let secret = secret.trim();
        if !secret.is_empty() {
            value = value.replace(secret, "[redacted]");
        }
    }
    Ok(redact_error_string(&value))
}

/// `func PortSourcesParseTime(raw string) string`：RFC3339Nano 解析，失败给零值。
/// Go json.Marshal(time.Time) 出参是带引号的 JSON 字符串。
pub fn port_sources_parse_time(raw: String) -> Result<String, String> {
    let zero = "0001-01-01T00:00:00Z";
    let formatted = if raw.is_empty() {
        zero.to_string()
    } else {
        parse_rfc3339(&raw).map(|(s, n, o)| format_rfc3339(s, n, o)).unwrap_or_else(|_| zero.to_string())
    };
    Ok(go_quote(&formatted))
}

/// `func PortNativeDNSSuspect(errText string) string`：DNS/连接类错误判定。
/// *net.DNSError 分支经字符串注入不可达（errors.As 不命中），口径为关键词表。
pub fn port_native_dns_suspect(err_text: String) -> Result<String, String> {
    let text = go_to_lower(&err_text);
    const MARKERS: [&str; 6] = [
        "no such host",
        "server misbehaving",
        "connection refused",
        "network is unreachable",
        "no route to host",
        "cannot assign requested address",
    ];
    Ok(if MARKERS.iter().any(|marker| text.contains(marker)) { "true".to_string() } else { "false".to_string() })
}

/// Marshal []string：nil → null，非 nil → JSON 数组。
fn marshal_string_slice(value: Option<Vec<String>>) -> String {
    value
        .map(|items| format!("[{}]", items.iter().map(|s| go_quote(s)).collect::<Vec<_>>().join(",")))
        .unwrap_or_else(|| "null".to_string())
}

/// `func PortEffectiveJSModuleIndexAddresses(override string) string`：生效索引链。
pub fn port_effective_js_module_index_addresses(override_: String) -> Result<String, String> {
    let base = BUILTIN_INDEX_ADDRESSES.iter().map(|s| s.to_string()).collect();
    Ok(marshal_string_slice(js_module_prepend(Some(base), &override_)))
}

/// `func PortEffectiveJSModuleFileAddresses(override string) string`：生效文件模板链。
pub fn port_effective_js_module_file_addresses(override_: String) -> Result<String, String> {
    let base = BUILTIN_FILE_ADDRESSES.iter().map(|s| s.to_string()).collect();
    Ok(marshal_string_slice(js_module_prepend(Some(base), &override_)))
}
