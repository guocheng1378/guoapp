//! The Rust port of `core/provider_hongguo.go`（红果 hongguoduanju.com 站源纯函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核对）：
//! - 包装层按 UseNumber 解码（对齐 parseRouterData 的 Decoder 路径）：数字一律
//!   保留字面量（json.Number 语义）；包装层解码失败按 nil 处理（`_ = Decode`）；
//! - hongguoWebMediaUserAgent：url.Parse（go-compat stdlib::url_parse）+
//!   Hostname（splitHostPort：LastIndexByte ':' 且 validOptionalPort 才切，
//!   再剥 IPv6 方括号）+ strings.ToLower（按 rune 简单映射，取展开首字符）；
//! - hongguoPublicVideoPath：hongguoNumericID = `^[0-9]{1,32}$`；
//! - parseHongguoProtectedPlayInfo：Decoder.Decode 结构体（UseNumber），
//!   任何解码错误（语法/错型/数字溢出）统一报「返回了无效数据」；play_info
//!   优先、legacy_play_info 回退；地址 ≤8192 字节 + isProviderHTTPMediaURL
//!   （url.Parse + scheme http/https + Hostname 非空 + 无 userinfo）；
//!   quality 从 height/definition 用 `[0-9]+` 首个匹配 strconv.Atoi（溢出报错
//!   保持 0）；Duration = time.Duration(duration * 1e9)（f64 乘法后按 amd64
//!   语义转 int64，越界/NaN 得 i64::MIN）；Variants 结构逐字对齐：首元素为
//!   赋值时刻的副本（Variants=nil），backup 变体复制自首元素入列后的 media
//!   （其 Variants 仍指向单元素切片）；
//! - hongguoSEOAvailable：available 的 bool 断言优先，否则 mapString 小写化
//!   后 "true"/"1"；
//! - hongguoDramaFromAny：now 由参数注入（原函数内部 time.Now()）；依赖
//!   firstNonEmpty / mapString / mapStringSlice / anyList / nestedMap /
//!   releaseStatusFromRemark / hongguoHeat / hongguoOnlineDate /
//!   providerDramaID（"hongguo:" + TrimSpace(sourceID)）；
//!   category_schema 走 json.Unmarshal（整段必须为单个 JSON 值，任何错误
//!   整体跳过；null 无操作；元素 null/缺 name 按零值）；
//! - hongguoOnlineDate：first_visible_time 经 providerTimestampDate（秒/毫秒
//!   双阈值 >1e11，东八区日期，年份 2000–2100）；否则 sub_title_list 的
//!   「今日上新/昨日上新」按 now 东八区取日期（AddDate(0,0,-1) 即减一天），
//!   其余「xx上新」走 normalizeDate + time.Parse("2006-01-02")（严格校验，
//!   2 月 30 日之类会被拒）；
//! - hongguoHeat：hot_score_data.score / hot_score 经 ParseFloat（>=0 且
//!   有限），否则 hot_score_data.text；
//! - routerLoaderMap：先精确名（对象非空），再前缀回退（TrimSuffix "$" 后
//!   非空才参与；Go map 随机序——多键同命中时 Go 本身不确定，Rust 按 JSON
//!   声明序取首个，diff 语料避免多命中）。

#![forbid(unsafe_code)]

use go_compat::gomap::{map_string, map_string_slice, nested_map, obj_get};
use go_compat::gostruct::{Drama, marshal_any, marshal_drama};
use go_compat::gotime::{civil_from_days, parse_rfc3339};
use go_compat::json::{Kind, Node, go_quote, parse, parse_first};
use go_compat::stdlib::{GoUrl, go_f64_to_i64, go_parse_f64, url_parse};
use regex::Regex;
use std::sync::OnceLock;

// ---------- 常量 ----------

const SOURCE_HONGGUO: &str = "hongguo";
/// 站点网页路由只放行桌面浏览器 UA（provider_hongguo.go 常量）。
const HONGGUO_WEB_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";
/// 核心默认 UA（config_defaults.go 常量）。
const USER_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.6 Mobile/15E148 Safari/604.1";
/// Go time.Time 零值的 epoch 秒（0001-01-01T00:00:00Z）。
const ZERO_TIME_SECS: i64 = -62135596800;
/// 东八区偏移秒（providerChinaTime = FixedZone("CST", 8*60*60)）。
const CST_OFFSET: i64 = 8 * 60 * 60;

// ---------- 正则 ----------

/// Go: hongguoNumericID = `^[0-9]{1,32}$`
fn hongguo_numeric_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]{1,32}$").expect("valid regex"))
}

/// Go: hongguoQualityNumber = `[0-9]+`
fn hongguo_quality_number() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[0-9]+").expect("valid regex"))
}

/// Go: finishedEpisodeRemark = `(?:全\s*\d+\s*集|\d+\s*集全|已完结|大结局)`；
/// Go 的 \d/\s 是 ASCII 类，Rust 侧用 (?-u:) 对齐。
fn finished_episode_remark() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:全(?-u:\s)*(?-u:\d)+(?-u:\s)*集|(?-u:\d)+(?-u:\s)*集全|已完结|大结局)")
            .expect("valid regex")
    })
}

/// Go: reDateText = `\d{4}-\d{1,2}-\d{1,2}`
fn re_date_text() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?-u:\d){4}-(?-u:\d){1,2}-(?-u:\d){1,2}").expect("valid regex"))
}

// ---------- 基础辅助（与 huangdou/sort 单元同源） ----------

/// Go: provider.FirstNonEmpty —— 取第一个去空白后非空的值（返回去空白版本）。
fn first_non_empty(values: &[&str]) -> String {
    for v in values {
        let t = v.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    String::new()
}

fn string_node(s: &str) -> Node {
    Node {
        kind: Kind::String,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: s.to_string(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

/// Go strings.ToLower：按 rune 简单映射（İ→i 单字符，非全展开）。
fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

/// Go: normalizeDate —— 抽取 YYYY-M-D 片段，校验范围后补零返回。
fn normalize_date(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    for m in re_date_text().find_iter(s) {
        let parts: Vec<&str> = m.as_str().split('-').collect();
        if parts.len() != 3 {
            continue;
        }
        let nums: Vec<i32> = parts.iter().filter_map(|p| p.parse::<i32>().ok()).collect();
        if nums.len() == 3 {
            let (y, mo, d) = (nums[0], nums[1], nums[2]);
            if (2000..=2100).contains(&y) && (1..=12).contains(&mo) && (1..=31).contains(&d) {
                return format!("{y:04}-{mo:02}-{d:02}");
            }
        }
    }
    String::new()
}

/// Go: time.Parse("2006-01-02", date) 的严格校验（含每月天数与闰年）。
fn parse_ymd_strict(date: &str) -> bool {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        date[0..4].parse::<i32>(),
        date[5..7].parse::<u32>(),
        date[8..10].parse::<u32>(),
    ) else {
        return false;
    };
    // Go time.Parse 的月份/日期范围校验（闰年规则与 chrono 一致）
    let days_in_month: u32 = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    (1..=days_in_month).contains(&d)
}

/// Go: providerTimestampDate —— 秒/毫秒时间戳转东八区日期，年份越界返回空。
/// 年份 2100 上限对应约 4.14e9 秒，超出直接判越界（避免大数溢出）。
fn provider_timestamp_date(value: &str) -> String {
    let Ok(mut stamp) = value.trim().parse::<i64>() else {
        return String::new();
    };
    if stamp <= 0 {
        return String::new();
    }
    if stamp > 100_000_000_000 {
        stamp /= 1000;
    }
    if stamp > 4_200_000_000 {
        return String::new();
    }
    let days = (stamp + CST_OFFSET).div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    if !(2000..=2100).contains(&y) {
        return String::new();
    }
    format!("{y:04}-{m:02}-{d:02}")
}

/// Go: releaseStatusFromRemark —— 备注推断连载状态。
fn release_status_from_remark(remark: &str) -> String {
    if remark.contains("未完结") || remark.contains("更新至") || remark.contains("连载") {
        return "ongoing".to_string();
    }
    if finished_episode_remark().is_match(remark) || remark.contains("完结") {
        return "finished".to_string();
    }
    "unknown".to_string()
}

/// Go: anyList —— 数组原样；对象按 list/items/data 递归找非空数组。
fn any_list(v: Option<&Node>) -> Vec<&Node> {
    let Some(node) = v else {
        return Vec::new();
    };
    match node.kind {
        Kind::Array => node.arr.iter().collect(),
        Kind::Object => {
            for key in ["list", "items", "data"] {
                let out = any_list(obj_get(node, key));
                if !out.is_empty() {
                    return out;
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

// ---------- URL 辅助 ----------

/// Go: validOptionalPort —— 空串合法；否则须以 ':' 起头且其余全为数字。
fn valid_optional_port(port: &str) -> bool {
    if port.is_empty() {
        return true;
    }
    let b = port.as_bytes();
    if b[0] != b':' {
        return false;
    }
    b[1..].iter().all(|c| c.is_ascii_digit())
}

/// Go: splitHostPort（URL.Hostname 的实现）—— 最后一个合法端口冒号前截断，
/// 再剥 IPv6 方括号。
fn url_hostname(u: &GoUrl) -> String {
    let host_port = String::from_utf8_lossy(&u.host).to_string();
    let mut host = host_port.as_str();
    if let Some(colon) = host.rfind(':')
        && valid_optional_port(&host[colon..])
    {
        host = &host[..colon];
    }
    if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
        host = &host[1..host.len() - 1];
    }
    host.to_string()
}

/// Go: isProviderHTTPMediaURL —— url.Parse 后 scheme http/https、
/// Hostname 非空、无 userinfo。
fn is_provider_http_media_url(raw: &str) -> bool {
    match url_parse(raw.trim()) {
        Ok(u) => {
            (u.scheme == "http" || u.scheme == "https")
                && !url_hostname(&u).is_empty()
                && u.user.is_none()
        }
        Err(()) => false,
    }
}

// ---------- 端口函数 ----------

/// Port of `PortHongguoWebMediaUserAgent` (`core/portapi_hongguo.go:21`).
pub fn port_hongguo_web_media_user_agent(address: String) -> Result<String, String> {
    Ok(hongguo_web_media_user_agent(&address))
}

/// Go: hongguoWebMediaUserAgent —— 红果域名用桌面 UA，其余默认 UA。
fn hongguo_web_media_user_agent(address: &str) -> String {
    let parsed = match url_parse(address.trim()) {
        Ok(u) => u,
        Err(()) => return USER_AGENT.to_string(),
    };
    match go_to_lower(&url_hostname(&parsed)).as_str() {
        "hongguoduanju.com" | "www.hongguoduanju.com" => HONGGUO_WEB_USER_AGENT.to_string(),
        _ => USER_AGENT.to_string(),
    }
}

/// Port of `PortHongguoPublicVideoPath` (`core/portapi_hongguo.go:26`).
pub fn port_hongguo_public_video_path(video_id: String) -> Result<String, String> {
    Ok(hongguo_public_video_path(&video_id))
}

/// Go: hongguoPublicVideoPath —— 公开剧集 SEO 直链路径（固定 360p）。
fn hongguo_public_video_path(video_id: &str) -> String {
    if !hongguo_numeric_id().is_match(video_id) {
        return String::new();
    }
    format!("/video/public/{video_id}/360p.mp4")
}

/// Port of `PortParseHongguoProtectedPlayInfo` (`core/portapi_hongguo.go:31`).
pub fn port_parse_hongguo_protected_play_info(body: String) -> Result<String, String> {
    parse_hongguo_protected_play_info(&body)
}

/// Go 结构体字段解码：string 字段（缺失/null 无操作，其余错型报错）。
fn decode_string_field(obj: &[(String, Node)], key: &str) -> Result<Option<String>, ()> {
    match obj_get_node(obj, key) {
        None => Ok(None),
        Some(v) => match v.kind {
            Kind::Null => Ok(None),
            Kind::String => Ok(Some(v.str_val.clone())),
            _ => Err(()),
        },
    }
}

/// Go 结构体字段解码：float64 字段（缺失/null 无操作；数字溢出报错）。
fn decode_f64_field(obj: &[(String, Node)], key: &str) -> Result<Option<f64>, ()> {
    match obj_get_node(obj, key) {
        None => Ok(None),
        Some(v) => match v.kind {
            Kind::Null => Ok(None),
            Kind::Number => go_parse_f64(&v.lit).map(Some).map_err(|_| ()),
            _ => Err(()),
        },
    }
}

fn obj_get_node<'a>(obj: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    obj.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
}

#[derive(Default)]
struct PlayInfo {
    main_url: String,
    backup_url: String,
    definition: String,
    height: String,
    duration: f64,
}

/// Go 信封结构体解码：字段缺失/null 无操作；子字段错型整体报错。
fn decode_play_info(obj: &[(String, Node)], key: &str) -> Result<PlayInfo, ()> {
    let mut info = PlayInfo::default();
    let Some(node) = obj_get_node(obj, key) else {
        return Ok(info);
    };
    let fields: &[(String, Node)] = match node.kind {
        Kind::Null => return Ok(info),
        Kind::Object => &node.obj,
        _ => return Err(()),
    };
    if let Some(v) = decode_string_field(fields, "main_url")? {
        info.main_url = v;
    }
    if let Some(v) = decode_string_field(fields, "backup_url")? {
        info.backup_url = v;
    }
    if let Some(v) = decode_string_field(fields, "definition")? {
        info.definition = v;
    }
    if let Some(v) = decode_string_field(fields, "height")? {
        info.height = v;
    }
    if let Some(v) = decode_f64_field(fields, "duration")? {
        info.duration = v;
    }
    Ok(info)
}

/// providerMedia 的 Go json.Marshal 形态（字段声明序；credentials 未导出跳过）。
/// variants 为已序列化的 Variants 数组内容（None → null）。
fn provider_media_json(
    url: &str,
    quality: i64,
    duration_ns: i64,
    variants: Option<&str>,
) -> String {
    let variants_json = match variants {
        Some(v) => format!("[{v}]"),
        None => "null".to_string(),
    };
    format!(
        "{{\"URL\":{},\"Label\":\"\",\"Referer\":\"\",\"Duration\":{},\"Playlist\":\"\",\"HLSKey\":null,\"CENCKey\":null,\"Quality\":{},\"Variants\":{},\"Official\":false}}",
        go_quote(url),
        duration_ns,
        quality,
        variants_json
    )
}

/// Go: parseHongguoProtectedPlayInfo —— 受保护播放信息接口响应解析。
fn parse_hongguo_protected_play_info(body: &str) -> Result<String, String> {
    const ERR_DECODE: &str = "红果受保护播放接口返回了无效数据";
    const ERR_ADDRESS: &str = "红果受保护播放接口返回的媒体地址无效";
    let node = parse_first(body.as_bytes()).map_err(|_| ERR_DECODE.to_string())?;
    let (legacy, play) = match node.kind {
        Kind::Object => {
            let fields = &node.obj;
            (
                decode_play_info(fields, "legacy_play_info").map_err(|_| ERR_DECODE.to_string())?,
                decode_play_info(fields, "play_info").map_err(|_| ERR_DECODE.to_string())?,
            )
        }
        Kind::Null => (PlayInfo::default(), PlayInfo::default()),
        _ => return Err(ERR_DECODE.to_string()),
    };
    // 新结构优先；旧结构（legacy_play_info）字段同名，作为回退保留兼容。
    let mut address = play.main_url.trim().to_string();
    let mut backup = play.backup_url.trim().to_string();
    let mut height = play.height.clone();
    let mut definition = play.definition.clone();
    let mut duration = play.duration;
    if address.is_empty() {
        address = legacy.main_url.trim().to_string();
        backup = String::new();
        height = legacy.height.clone();
        definition = String::new();
        duration = legacy.duration;
    }
    if address.is_empty() || address.len() > 8192 || !is_provider_http_media_url(&address) {
        return Err(ERR_ADDRESS.to_string());
    }
    let mut quality = 0i64;
    if let Some(m) = hongguo_quality_number().find(&height)
        && let Some(n) = go_atoi(m.as_str())
    {
        quality = n;
    }
    if quality == 0
        && let Some(m) = hongguo_quality_number().find(&definition)
        && let Some(n) = go_atoi(m.as_str())
    {
        quality = n;
    }
    let duration_ns = go_f64_to_i64(duration * 1e9);
    // backup 变体条件：非空、异于主地址、≤8192、合法媒体 URL。
    // 首元素为赋值时刻的副本（Variants=null）；backup 变体复制自首元素
    // 入列后的 media（其 Variants 仍指向单元素切片）。
    let inner0 = provider_media_json(&address, quality, duration_ns, None);
    let mut items = vec![inner0.clone()];
    if !backup.is_empty()
        && backup != address
        && backup.len() <= 8192
        && is_provider_http_media_url(&backup)
    {
        items.push(provider_media_json(
            &backup,
            quality,
            duration_ns,
            Some(&inner0),
        ));
    }
    let variants_arr = items.join(",");
    Ok(provider_media_json(
        &address,
        quality,
        duration_ns,
        Some(&variants_arr),
    ))
}

/// Go: strconv.Atoi —— 可选符号 + 纯数字；溢出报错（返回 None）。
fn go_atoi(s: &str) -> Option<i64> {
    let t = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .unwrap_or(s);
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i64>().ok()
}

/// Port of `PortHongguoSEOAvailable` (`core/portapi_hongguo.go:44`).
pub fn port_hongguo_seo_available(seo_json: String) -> Result<bool, String> {
    let seo = decode_use_number(&seo_json);
    Ok(hongguo_seo_available(seo.as_ref()))
}

/// Go: hongguoSEOAvailable —— bool 断言优先，否则 mapString 小写化 "true"/"1"。
fn hongguo_seo_available(seo: Option<&Node>) -> bool {
    if let Some(v) = seo.and_then(|s| obj_get(s, "available"))
        && v.kind == Kind::Bool
    {
        return v.bool_val;
    }
    let text = go_to_lower(map_string(seo, &["available"]).trim());
    text == "true" || text == "1"
}

/// 包装层解码：UseNumber 语义（Decoder.Decode 失败按 None）。
fn decode_use_number(data: &str) -> Option<Node> {
    parse_first(data.as_bytes()).ok()
}

/// Port of `PortHongguoDramaFromAny` (`core/portapi_hongguo.go:54`).
pub fn port_hongguo_drama_from_any(
    v_json: String,
    category: String,
    now_json: String,
) -> Result<String, String> {
    let v = decode_use_number(&v_json);
    // Go: time.Parse(RFC3339Nano, nowJSON) 失败按零值。
    let now_secs = match parse_rfc3339(&now_json) {
        Ok((secs, _nanos, _offset)) => secs,
        Err(_) => ZERO_TIME_SECS,
    };
    let drama = hongguo_drama_from_any_at(v.as_ref(), &category, now_secs);
    Ok(marshal_drama(&drama))
}

/// Go: hongguoHeat —— hot_score_data.score / hot_score 合法非负浮点优先，
/// 否则 hot_score_data.text。
fn hongguo_heat(row: Option<&Node>) -> String {
    let hot = nested_map(row, &["hot_score_data"]);
    let score = first_non_empty(&[
        &map_string(hot, &["score"]),
        &map_string(row, &["hot_score"]),
    ]);
    if !score.is_empty()
        && let Ok(value) = go_parse_f64(&score)
        && value >= 0.0
        && value.is_finite()
    {
        return score;
    }
    map_string(hot, &["text"])
}

/// 东八区日期格式化（Go: t.Format("2006-01-02")）。
fn format_cst_date(secs: i64) -> String {
    let days = (secs + CST_OFFSET).div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Go: hongguoOnlineDate —— first_visible_time 优先，否则副标题标签分支。
fn hongguo_online_date(row: Option<&Node>, now_secs: i64) -> String {
    let date = provider_timestamp_date(&map_string(row, &["first_visible_time"]));
    if !date.is_empty() {
        return date;
    }
    for value in any_list(row.and_then(|n| obj_get(n, "sub_title_list"))) {
        let label = map_string(nested_map(Some(value), &[]), &["content"]);
        // day := now.In(providerChinaTime)
        let day_secs = now_secs + CST_OFFSET;
        match label.as_str() {
            "今日上新" => return format_cst_date(day_secs),
            "昨日上新" => return format_cst_date(day_secs - 86_400),
            _ => {
                if label.ends_with("上新") {
                    let date = normalize_date(&label);
                    if parse_ymd_strict(&date) {
                        return date;
                    }
                }
            }
        }
    }
    String::new()
}

/// Go: hongguoDramaFromAny —— 红果条目 map → Drama（时钟注入版）。
fn hongguo_drama_from_any_at(v: Option<&Node>, category: &str, now_secs: i64) -> Drama {
    let Some(m) = v.filter(|n| n.kind == Kind::Object) else {
        return Drama::default();
    };
    let vd = match obj_get(m, "video_data").filter(|n| n.kind == Kind::Object) {
        Some(x) if !x.obj.is_empty() => x,
        _ => m,
    };
    let source_id = first_non_empty(&[
        &map_string(Some(vd), &["series_id_str", "series_id"]),
        &map_string(Some(m), &["series_id_str", "series_id"]),
        &map_string(Some(vd), &["keyword"]),
        &map_string(Some(m), &["keyword"]),
    ]);
    if !hongguo_numeric_id().is_match(&source_id) {
        return Drama::default();
    }
    let title = first_non_empty(&[
        &map_string(Some(vd), &["series_title", "series_name", "title"]),
        &map_string(Some(m), &["series_name", "name"]),
        &source_id,
    ]);
    let cover = first_non_empty(&[
        &map_string(Some(vd), &["series_cover", "cover"]),
        &map_string(Some(m), &["series_cover"]),
    ]);
    let intro = first_non_empty(&[
        &map_string(Some(vd), &["series_intro", "video_desc"]),
        &map_string(Some(m), &["series_intro"]),
    ]);
    let count = first_non_empty(&[
        &map_string(Some(vd), &["episode_cnt"]),
        &map_string(Some(m), &["episode_cnt"]),
    ]);
    let mut remark = first_non_empty(&[
        &map_string(Some(vd), &["episode_right_text"]),
        &map_string(Some(m), &["episode_right_text"]),
    ]);
    let mut release_status = release_status_from_remark(&remark);
    match map_string(Some(vd), &["series_status"]).as_str() {
        "1" => release_status = "finished".to_string(),
        "0" => release_status = "ongoing".to_string(),
        _ => {}
    }
    if remark.is_empty() && !count.is_empty() {
        remark = format!("共{count}集");
    }
    let mut tags = map_string_slice(Some(vd), &["tags"]);
    for value in any_list(obj_get(vd, "category_list")) {
        let item = (value.kind == Kind::Object).then_some(value);
        let name = map_string(item, &["name"]);
        if !name.is_empty() && !tags.contains(&name) {
            tags.push(name);
        }
    }
    if let Some(categories) = decode_category_schema(&map_string(Some(vd), &["category_schema"])) {
        for name in categories {
            if !name.is_empty() && !tags.contains(&name) {
                tags.push(name);
            }
        }
    }
    let mut genre = map_string(Some(vd), &["category_name", "categoryName", "category"]);
    if genre.is_empty() && !tags.is_empty() {
        genre = tags[0].clone();
    }
    let category_name = first_non_empty(&[&genre, category]);
    let tags = if tags.is_empty() { None } else { Some(tags) };
    Drama {
        vip: None,
        id: format!("{SOURCE_HONGGUO}:{}", source_id.trim()),
        source: SOURCE_HONGGUO.to_string(),
        source_id,
        title: title.clone(),
        name: title,
        desc: intro.clone(),
        intro,
        cover: Some(string_node(&cover)),
        cover_url: Some(string_node(&cover)),
        category_name,
        channel_name: "红果".to_string(),
        remark,
        total_episode: Some(string_node(&count)),
        episode_count: Some(string_node(&count)),
        tags,
        release_status,
        score: map_string(Some(vd), &["score"]),
        views: map_string(Some(vd), &["series_play_cnt", "play_cnt"]),
        heat: hongguo_heat(Some(vd)),
        online_date: hongguo_online_date(Some(vd), now_secs),
        ..Default::default()
    }
}

/// Go: json.Unmarshal([]byte(schema), &categories) —— 整段必须为单个 JSON 值，
/// 任何错误整体跳过（返回 None）；null 无操作；元素 null/缺 name 按零值。
fn decode_category_schema(s: &str) -> Option<Vec<String>> {
    let node = parse(s.as_bytes()).ok()?;
    match node.kind {
        Kind::Null => Some(Vec::new()),
        Kind::Array => {
            let mut out = Vec::with_capacity(node.arr.len());
            for item in &node.arr {
                match item.kind {
                    Kind::Null => out.push(String::new()),
                    Kind::Object => {
                        let name = match obj_get(item, "name") {
                            None => String::new(),
                            Some(v) => match v.kind {
                                Kind::Null => String::new(),
                                Kind::String => v.str_val.clone(),
                                _ => return None,
                            },
                        };
                        out.push(name);
                    }
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Port of `PortNestedMap` (`core/portapi_hongguo.go:117`).
pub fn port_nested_map(v_json: String, keys_json: String) -> Result<String, String> {
    let v = decode_use_number(&v_json);
    let keys = decode_string_keys(&keys_json);
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    Ok(match nested_map(v.as_ref(), &key_refs) {
        Some(node) => marshal_any(node),
        None => "null".to_string(),
    })
}

/// Go: routerLoaderMap —— 精确名优先（对象非空），再前缀回退。
fn router_loader_map<'a>(data: Option<&'a Node>, names: &[String]) -> Option<&'a Node> {
    let loader = data
        .and_then(|n| obj_get(n, "loaderData"))
        .filter(|n| n.kind == Kind::Object);
    let loader = loader?;
    for name in names {
        if let Some(page) = obj_get(loader, name).filter(|n| n.kind == Kind::Object)
            && !page.obj.is_empty()
        {
            return Some(page);
        }
    }
    // Go: for key, value := range loader（随机序）；Rust 按 JSON 声明序。
    for (key, value) in &loader.obj {
        for name in names {
            let prefix = name.strip_suffix('$').unwrap_or(name);
            if !prefix.is_empty()
                && key.starts_with(prefix)
                && let Some(page) = (value.kind == Kind::Object).then_some(value)
                && !page.obj.is_empty()
            {
                return Some(page);
            }
        }
    }
    None
}

/// Go: json.Unmarshal([]byte(keysJSON), &names) —— 顶层非数组报错按 nil；
/// 数组元素 null/错型按零值空串（错误被包装层忽略，元素保留占位）。
fn decode_string_keys(keys_json: &str) -> Vec<String> {
    match parse(keys_json.as_bytes()) {
        Ok(node) => match node.kind {
            Kind::Null => Vec::new(),
            Kind::Array => node
                .arr
                .iter()
                .map(|n| match n.kind {
                    Kind::String => n.str_val.clone(),
                    _ => String::new(),
                })
                .collect(),
            _ => Vec::new(),
        },
        Err(_) => Vec::new(),
    }
}

/// Port of `PortRouterLoaderMap` (`core/portapi_hongguo.go:129`).
pub fn port_router_loader_map(data_json: String, names_json: String) -> Result<String, String> {
    let data = decode_use_number(&data_json);
    let names = decode_string_keys(&names_json);
    Ok(match router_loader_map(data.as_ref(), &names) {
        Some(node) => marshal_any(node),
        None => "null".to_string(),
    })
}

/// Port of `PortAnyList` (`core/portapi_hongguo.go:141`).
pub fn port_any_list(v_json: String) -> Result<String, String> {
    let v = decode_use_number(&v_json);
    let list = any_list(v.as_ref());
    if list.is_empty() {
        // Go: nil 切片序列化 "null"；非空数组逐元素 marshal。
        // 注意：anyList 对空数组也返回空切片（len 0），Go 侧 json.Marshal
        // 输出 "[]"——但空数组只可能来自显式 []，与 nil 不可区分于 Rust 侧，
        // 这里按 Go 语义：anyList 返回的切片为 nil 或非空（递归分支要求
        // len>0），空数组输入走 Kind::Array 分支返回空切片 → "[]"。
        if let Some(node) = v.as_ref()
            && node.kind == Kind::Array
        {
            return Ok("[]".to_string());
        }
        return Ok("null".to_string());
    }
    let items: Vec<String> = list.iter().map(|n| marshal_any(n)).collect();
    Ok(format!("[{}]", items.join(",")))
}
