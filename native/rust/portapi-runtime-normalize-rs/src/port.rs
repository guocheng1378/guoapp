//! Rust port of `core/portapi_runtime_normalize.go`（运行时归一化集群）：
//! nativeText / flexDurationSeconds / nativeDramaCategory / providerReleaseDate /
//! nativeNormalize / validSourceBaseURL / sanitizeSourceMirrorList，外加
//! provider.SanitizeText 直通。
//!
//! 桥接口径（与 Go 包装一致）：
//!   - any 入参以 JSON 文本传入，按 Go json.Unmarshal 语义解码（数字一律
//!     float64，无 json.Number 分支）；解码失败按零值 nil 处理。
//!   - Drama 入参解码错误以 "ERR:"+msg 普通返回（触发 Drama.UnmarshalJSON
//!     的 actors 兼容逻辑，与真实调用点一致）。
//!   - PortFlexDurationSeconds 输出 strconv.FormatFloat('g',-1,64) 文本。
//!   - PortNativeNormalize 成功输出 nativeDrama 的 json.Marshal 结果
//!     （字段声明序 + omitempty）。
//!   - PortSanitizeSourceMirrorList 失败输出 {"ok":false,"list":null}。
//!   - 布尔导出输出 "true"/"false"。
//!
//! 依赖：SanitizeText/DisplayTitle（portapi-models-rs）、HTTPMediaURL
//! （portapi-helpers-rs）、源注册表 SplitDramaID（portapi-merge-rs）。

#![forbid(unsafe_code)]

use go_compat::gofmt::go_g_format;
use go_compat::gostruct::{Drama, decode_drama};
use go_compat::gotime::{civil_from_days, parse_go_date, parse_rfc3339};
use go_compat::json::{Kind, Node, go_float_json, go_quote, parse};
use go_compat::stdlib::{go_f64_to_i64, go_parse_f64, url_parse};
use portapi_helpers_rs::port::port_http_media_url;
use portapi_merge_rs::port::provider_split_drama_id;
use portapi_models_rs::port::port_sanitize_text as models_sanitize_text;
use regex::Regex;
use std::sync::OnceLock;

/// nativeDramaMetadataSchema（app_catalog_cache.go）：剧库条目元数据版本。
const NATIVE_DRAMA_METADATA_SCHEMA: i64 = 2;

// ---------- 基础对齐 ----------

/// Go strconv.Atoi：可选 +/- + 纯数字，越界/错型返回 0（调用处均丢弃 err）。
fn atoi_go(s: &str) -> i64 {
    let b = s.as_bytes();
    let digits = match b.first() {
        Some(b'+') | Some(b'-') => &b[1..],
        _ => b,
    };
    if digits.is_empty() || !digits.iter().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    let mut v: i64 = 0;
    for &c in digits {
        v = match v
            .checked_mul(10)
            .and_then(|x| x.checked_add((c - b'0') as i64))
        {
            Some(x) => x,
            None => return 0, // Go Atoi 溢出报错，调用处取零值
        };
    }
    if b[0] == b'-' { -v } else { v }
}

/// Go strings.TrimSuffix(s, "/")：只去一个尾斜杠。
fn trim_suffix_slash(s: &str) -> &str {
    s.strip_suffix('/').unwrap_or(s)
}

/// provider.SanitizeText 直通（portapi-models-rs 已对齐）。
fn sanitize(s: &str) -> String {
    models_sanitize_text(s.to_string()).unwrap_or_default()
}

// ---------- nativeText（provider/helpers.go NativeText） ----------

/// Go: NativeText —— string 取 TrimSpace；map 按 url/src/cover/image/pic
/// 序递归取首个非空；array 逐项递归取首个非空；数字 Itoa(int(v))；其余空串。
fn native_text(node: Option<&Node>) -> String {
    let Some(node) = node else {
        return String::new();
    };
    match node.kind {
        Kind::String => node.str_val.trim().to_string(),
        Kind::Number => go_f64_to_i64(node.num).to_string(),
        Kind::Object => {
            for key in ["url", "src", "cover", "image", "pic"] {
                // Go map 重复键后者覆盖，取最后一条
                if let Some((_, v)) = node.obj.iter().rev().find(|(k, _)| k == key) {
                    let text = native_text(Some(v));
                    if !text.is_empty() {
                        return text;
                    }
                }
            }
            String::new()
        }
        Kind::Array => {
            for v in &node.arr {
                let text = native_text(Some(v));
                if !text.is_empty() {
                    return text;
                }
            }
            String::new()
        }
        _ => String::new(),
    }
}

// ---------- flexDurationSeconds ----------

/// Go: flexDurationSeconds —— 数字=秒；字符串支持纯数字秒与 "1:05:30"/
/// "45:12" 冒号分级（各段 TrimSpace、负数即失败）；无效返回 0。
fn flex_duration(node: Option<&Node>) -> f64 {
    let Some(node) = node else {
        return 0.0;
    };
    match node.kind {
        Kind::Number => node.num,
        Kind::String => {
            let text = node.str_val.trim();
            if text.is_empty() {
                return 0.0;
            }
            if let Ok(n) = go_parse_f64(text) {
                return n;
            }
            let parts: Vec<&str> = text.split(':').collect();
            if parts.len() < 2 || parts.len() > 3 {
                return 0.0;
            }
            let mut total = 0.0;
            for part in parts {
                match go_parse_f64(part.trim()) {
                    // Go: err != nil || n < 0 才失败；NaN 不小于 0，继续累加
                    Ok(n) if n.is_nan() || n >= 0.0 => total = total * 60.0 + n,
                    _ => return 0.0,
                }
            }
            total
        }
        _ => 0.0,
    }
}

// ---------- nativeDramaCategory ----------

/// Go: nativeDramaCategory —— 分类字段按序取首个非空（不 trim）；
/// 全空时 ChannelName 命中白名单才返回。
fn native_drama_category(d: &Drama) -> String {
    let category = [
        &d.category_name,
        &d.category_name_snake,
        &d.type_name,
        &d.type_name_snake,
        &d.sort_name,
        &d.sort_name_snake,
        &d.category,
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .cloned()
    .unwrap_or_default();
    if !category.is_empty() {
        return category;
    }
    match d.channel_name.as_str() {
        "真人剧" | "短剧" | "漫剧" | "AI 剧" | "AI剧" | "AI 短剧" | "AI 漫剧" | "AI 换脸"
        | "AI 魔改" => d.channel_name.clone(),
        _ => String::new(),
    }
}

// ---------- providerReleaseDate（provider_sort_details.go） ----------

fn re_date_text() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Go \d 为 ASCII 数字，Rust 需显式 [0-9] 对齐
    RE.get_or_init(|| Regex::new("[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}").expect("valid regex"))
}

/// Go: normalizeDate —— 提取首个合法的 YYYY-MM-DD（y∈[2000,2100]、
/// mo∈[1,12]、d∈[1,31]），失败返回空串。
fn normalize_date(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    for m in re_date_text().find_iter(s) {
        let parts: Vec<&str> = m.as_str().split('-').collect();
        let (Ok(y), Ok(mo), Ok(d)) = (
            parts[0].parse::<i64>(),
            parts[1].parse::<i64>(),
            parts[2].parse::<i64>(),
        ) else {
            continue;
        };
        if (2000..=2100).contains(&y) && (1..=12).contains(&mo) && (1..=31).contains(&d) {
            return format!("{y:04}-{mo:02}-{d:02}");
        }
    }
    String::new()
}

/// Go: providerReleaseDate —— RFC3339 成功先转 CST(+08:00) 日期，再走
/// normalizeDate，最后按真实日历 + 年份 2000-2100 校验。
fn provider_release_date(value: &str) -> String {
    let trimmed = value.trim();
    let converted;
    let value = if let Ok((secs, _nanos, _offset)) = parse_rfc3339(trimmed) {
        let local = secs + 8 * 3600; // providerChinaTime = CST +08:00
        let (y, m, d) = civil_from_days(local.div_euclid(86400));
        converted = format!("{y:04}-{m:02}-{d:02}");
        converted.as_str()
    } else {
        trimmed
    };
    let date = normalize_date(value);
    match parse_go_date(&date) {
        Ok((year, _, _)) if (2000..=2100).contains(&year) => date,
        _ => String::new(),
    }
}

// ---------- validSourceBaseURL ----------

/// Go: validSourceBaseURL —— http/https scheme + 非空 host。
fn valid_source_base_url(text: &str) -> bool {
    match url_parse(text.trim()) {
        Ok(u) => (u.scheme == "http" || u.scheme == "https") && !u.host.is_empty(),
        Err(()) => false,
    }
}

// ---------- sanitizeSourceMirrorList ----------

/// Go: sanitizeSourceMirrorList —— 字符串、根地址合法、去重、上限 8；
/// 任一项非法即整体失败；空表也失败。
fn sanitize_source_mirror_list(list: &[Node]) -> Option<Vec<String>> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for item in list {
        if item.kind != Kind::String {
            return None;
        }
        // 先规范化（去空白+去尾斜杠）再校验/判重
        let text = trim_suffix_slash(item.str_val.trim());
        if !valid_source_base_url(text) {
            return None;
        }
        if seen.contains(&text) {
            continue;
        }
        seen.push(text);
        out.push(text.to_string());
    }
    if out.is_empty() || out.len() > 8 {
        return None;
    }
    Some(out)
}

// ---------- nativeNormalize ----------

/// Go: DisplayTitle —— trim(title) 非空用 title，否则 trim(name)，否则 "短剧"。
fn display_title(d: &Drama) -> String {
    if !d.title.trim().is_empty() {
        return d.title.clone();
    }
    if !d.name.trim().is_empty() {
        return d.name.clone();
    }
    "短剧".to_string()
}

/// Go: nativeNormalize + json.Marshal(nativeDrama)。字段声明序 + omitempty：
/// metadataSchema/id/source/sourceId/title/description/cover/episodes/category
/// 恒出，vip 无 omitempty（nil→null），其余空值省略。
fn native_normalize(d: &Drama) -> String {
    // 封面：12 个 any 字段顺序取 nativeText，"//" 前缀补 https:，命中即止
    let mut cover = String::new();
    for value in [
        d.cover.as_ref(),
        d.cover_url.as_ref(),
        d.cover_url_snake.as_ref(),
        d.image.as_ref(),
        d.image_url.as_ref(),
        d.image_url_snake.as_ref(),
        d.img.as_ref(),
        d.pic.as_ref(),
        d.picture.as_ref(),
        d.poster.as_ref(),
        d.thumb.as_ref(),
        d.thumbnail.as_ref(),
    ] {
        let mut candidate = native_text(value);
        if candidate.starts_with("//") {
            candidate = format!("https:{candidate}");
        }
        if port_http_media_url(candidate.clone()).unwrap_or(false) {
            cover = candidate;
            break;
        }
    }
    // 正规集数字段直接信任；上限防脏大值溢出
    let mut episodes: i64 = 0;
    for value in [
        d.total_episode.as_ref(),
        d.total_episode_snake.as_ref(),
        d.episode_count.as_ref(),
        d.episode_count_snake.as_ref(),
        d.episodes.as_ref(),
    ] {
        let count = atoi_go(&native_text(value));
        if count > episodes && count <= 100_000 {
            episodes = count;
        }
    }
    // 弱字段（分页总数/播放量/合集数）只在正规字段全空时兜底，上限 999
    if episodes == 0 {
        for value in [
            d.chapter_count.as_ref(),
            d.chapter_count_snake.as_ref(),
            d.total.as_ref(),
        ] {
            let count = atoi_go(&native_text(value));
            if count > episodes && count <= 999 {
                episodes = count;
            }
        }
    }
    let (mut source, mut source_id, ok) = provider_split_drama_id(&d.id);
    if !ok && !d.source.is_empty() {
        // 榜单专用源（豆瓣）不注册 provider，构造时已显式带 Source/SourceID
        source = d.source.clone();
        source_id = d.source_id.clone();
        if source_id.is_empty() {
            source_id =
                d.id.strip_prefix(&format!("{source}:"))
                    .unwrap_or(&d.id)
                    .to_string();
        }
    }
    let desc_src = if !d.desc.is_empty() {
        &d.desc
    } else {
        &d.intro
    };
    let description = sanitize(desc_src);
    let title = sanitize(&display_title(d));
    let tags: Vec<String> = d.tags.iter().flatten().map(|t| sanitize(t)).collect();
    let actors: Vec<String> = d.actors.iter().flatten().map(|a| sanitize(a)).collect();
    let category = sanitize(&native_drama_category(d));
    let online_date = provider_release_date(&d.online_date);
    let duration = flex_duration(d.duration.as_ref());

    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("\"metadataSchema\":{NATIVE_DRAMA_METADATA_SCHEMA}"));
    parts.push(format!("\"id\":{}", go_quote(&d.id)));
    parts.push(format!("\"source\":{}", go_quote(&source)));
    parts.push(format!("\"sourceId\":{}", go_quote(&source_id)));
    parts.push(format!("\"title\":{}", go_quote(&title)));
    parts.push(format!("\"description\":{}", go_quote(&description)));
    parts.push(format!("\"cover\":{}", go_quote(&cover)));
    parts.push(format!("\"episodes\":{episodes}"));
    parts.push(format!("\"category\":{}", go_quote(&category)));
    parts.push(match d.vip {
        Some(true) => "\"vip\":true".to_string(),
        Some(false) => "\"vip\":false".to_string(),
        None => "\"vip\":null".to_string(),
    });
    if !d.heat.is_empty() {
        parts.push(format!("\"heat\":{}", go_quote(&d.heat)));
    }
    if !d.views.is_empty() {
        parts.push(format!("\"views\":{}", go_quote(&d.views)));
    }
    if !online_date.is_empty() {
        parts.push(format!("\"onlineDate\":{}", go_quote(&online_date)));
    }
    if !d.area.is_empty() {
        parts.push(format!("\"area\":{}", go_quote(&d.area)));
    }
    if !d.year.is_empty() {
        parts.push(format!("\"year\":{}", go_quote(&d.year)));
    }
    if duration != 0.0 {
        // Go json.Marshal 的 float64 编码（'f'/'e' 自适应）
        let num = go_float_json(duration).unwrap_or_else(|| "0".to_string());
        parts.push(format!("\"duration\":{num}"));
    }
    if !d.score.is_empty() {
        parts.push(format!("\"score\":{}", go_quote(&d.score)));
    }
    if !tags.is_empty() {
        let items = tags
            .iter()
            .map(|t| go_quote(t))
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!("\"tags\":[{items}]"));
    }
    if !actors.is_empty() {
        let items = actors
            .iter()
            .map(|a| go_quote(a))
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!("\"actors\":[{items}]"));
    }
    if !d.release_status.is_empty() {
        parts.push(format!("\"releaseStatus\":{}", go_quote(&d.release_status)));
    }
    if !d.content_kind.is_empty() {
        parts.push(format!("\"contentKind\":{}", go_quote(&d.content_kind)));
    }
    format!("{{{}}}", parts.join(","))
}

// ---------- 端口函数 ----------

/// PortSanitizeText：provider.SanitizeText 直通。
pub fn port_sanitize_text(s: String) -> Result<String, String> {
    Ok(sanitize(&s))
}

/// PortNativeText：any 入参走 JSON 解码，解码失败按零值 nil（空串）。
pub fn port_native_text(value: String) -> Result<String, String> {
    let node = match parse(value.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    Ok(native_text(Some(&node)))
}

/// PortFlexDurationSeconds：输出 strconv.FormatFloat('g',-1,64) 文本。
pub fn port_flex_duration_seconds(value: String) -> Result<String, String> {
    let node = match parse(value.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("0".to_string()),
    };
    Ok(go_g_format(flex_duration(Some(&node))))
}

/// PortNativeDramaCategory：解码错误以 "ERR:"+msg 普通返回。
pub fn port_native_drama_category(drama_json: String) -> Result<String, String> {
    let node = match parse(drama_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let (d, err) = decode_drama(&node, "");
    if let Some(e) = err {
        return Ok(format!("ERR:{e}"));
    }
    Ok(native_drama_category(&d))
}

/// PortProviderReleaseDate：纯字符串进出。
pub fn port_provider_release_date(value: String) -> Result<String, String> {
    Ok(provider_release_date(&value))
}

/// PortNativeNormalize：Drama JSON → nativeDrama JSON；解码错误以
/// "ERR:"+msg 普通返回（非 Rust error）。
pub fn port_native_normalize(drama_json: String) -> Result<String, String> {
    let node = match parse(drama_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let (d, err) = decode_drama(&node, "");
    if let Some(e) = err {
        return Ok(format!("ERR:{e}"));
    }
    Ok(native_normalize(&d))
}

/// PortValidSourceBaseURL：布尔导出输出 "true"/"false"。
pub fn port_valid_source_base_url(text: String) -> Result<String, String> {
    Ok(if valid_source_base_url(&text) {
        "true"
    } else {
        "false"
    }
    .to_string())
}

/// PortSanitizeSourceMirrorList：失败输出 {"ok":false,"list":null}，
/// 成功带去重后的列表。
pub fn port_sanitize_source_mirror_list(list: String) -> Result<String, String> {
    let parsed = parse(list.as_bytes()).ok();
    let items: Vec<Node> = parsed
        .filter(|n| n.kind == Kind::Array)
        .map(|n| n.arr)
        .unwrap_or_default();
    match sanitize_source_mirror_list(&items) {
        Some(mirrors) => {
            let items = mirrors
                .iter()
                .map(|m| go_quote(m))
                .collect::<Vec<_>>()
                .join(",");
            Ok(format!("{{\"ok\":true,\"list\":[{items}]}}"))
        }
        None => Ok("{\"ok\":false,\"list\":null}".to_string()),
    }
}
