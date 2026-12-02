//! The Rust port of `core/provider_huangju.go`（黄菊 huangju.net 站源纯函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核对）：
//! - 包装层按 UseNumber 解码（对齐 huangjuPayload 的 Decoder 路径）：数字一律
//!   保留字面量（json.Number 语义）；解码错误消息按 Go v1 兼容口径逐字对齐
//!   （map[string]interface {} / http.Header / Header.<key> / Header.<key>.<i>）；
//! - validHuangjuID：控制字符 = unicode.IsControl（U+0000–001F、U+007F–009F）；
//! - huangjuExpiration：正整数秒/毫秒双阈值（>1e11 视为毫秒），否则
//!   RFC3339Nano 解析（失败归零值 "0001-01-01T00:00:00Z"）；
//! - huangjuMediaCredentials：Set-Cookie 解析按 go1.27 net/http ParseSetCookie
//!   逐行移植（token 名校验、双引号剥离、max-age 前导零拒绝、expires 双布局
//!   RFC1123 / "Mon, 02-Jan-2006 15:04:05 MST"、未知缩写按 0 偏移）；
//!   正则回扫与解析结果同表覆盖（正则后写优先）；时钟由 now 参数注入。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::gotime::{civil_from_days, format_rfc3339, parse_rfc3339};
use go_compat::json::{Kind, Node, go_quote, parse_first};
use go_compat::stdlib::{GoUrl, go_parse_f64, resolve_reference, url_parse};
use std::collections::BTreeMap;

// ---------- 基础辅助（与 beabox/hanxiaoquan 单元同源） ----------

const SOURCE_HUANGJU: &str = "huangju";
/// 剧果移动端 UA（provider_huangju_client.go 常量）。
const HUANGJU_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 11; Pixel 5) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/90.0.4430.91 Mobile Safari/537.36";
/// Go time.Time 零值的 epoch 秒（0001-01-01T00:00:00Z）。
const ZERO_TIME_SECS: i64 = -62135596800;

fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go strings.ToLower（简单映射；取全展开首字符对齐）。
fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii() {
                c.to_ascii_lowercase()
            } else {
                c.to_lowercase().next().unwrap_or(c)
            }
        })
        .collect()
}

/// Go: provider.Truncate —— TrimSpace 后按 rune 截断，超出补「...」。
fn truncate_go(s: &str, n: usize) -> String {
    let s = go_trim(s);
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        return s.to_string();
    }
    let mut out: String = chars[..n].iter().collect();
    out.push_str("...");
    out
}

/// Go: provider.DramaID。
fn drama_id(source: &str, source_id: &str) -> String {
    format!("{}:{}", source, go_trim(source_id))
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

fn number_node(n: i64) -> Node {
    Node {
        kind: Kind::Number,
        start: 0,
        end: 0,
        bool_val: false,
        num: n as f64,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

// ---------- JSON 值辅助（UseNumber 语义：数字保留字面量） ----------

fn obj_get<'a>(obj: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Go: mapString —— 依次取键；string（TrimSpace 非空）/bool/json.Number。
fn map_string(m: &[(String, Node)], keys: &[&str]) -> String {
    for key in keys {
        if let Some(v) = obj_get(m, key) {
            match v.kind {
                Kind::String => {
                    let text = go_trim(&v.str_val);
                    if !text.is_empty() {
                        return text.to_string();
                    }
                }
                Kind::Bool => return v.bool_val.to_string(),
                Kind::Number => return v.lit.clone(),
                _ => {}
            }
        }
    }
    String::new()
}

/// Go: provider.NativeText —— string TrimSpace；map 递归 url/src/cover/image/pic；
/// 切片递归；json.Number 字面量；其余（bool/nil）空串。
fn native_text(value: &Node) -> String {
    match value.kind {
        Kind::String => go_trim(&value.str_val).to_string(),
        Kind::Object => {
            for key in ["url", "src", "cover", "image", "pic"] {
                if let Some(v) = obj_get(&value.obj, key) {
                    let text = native_text(v);
                    if !text.is_empty() {
                        return text;
                    }
                }
            }
            String::new()
        }
        Kind::Array => {
            for entry in &value.arr {
                let text = native_text(entry);
                if !text.is_empty() {
                    return text;
                }
            }
            String::new()
        }
        Kind::Number => value.lit.clone(),
        _ => String::new(),
    }
}

/// Go: provider.CoverAddress —— 数组递归 / map 按 url/contentUrl/thumbnailUrl /
/// 字符串解析并相对 pageURL 解析后校验。
fn cover_address(value: &Node, page_url: &str) -> String {
    match value.kind {
        Kind::Array => {
            for entry in &value.arr {
                let address = cover_address(entry, page_url);
                if !address.is_empty() {
                    return address;
                }
            }
            String::new()
        }
        Kind::Object => {
            for key in ["url", "contentUrl", "thumbnailUrl"] {
                if let Some(v) = obj_get(&value.obj, key) {
                    let address = cover_address(v, page_url);
                    if !address.is_empty() {
                        return address;
                    }
                }
            }
            String::new()
        }
        Kind::String => {
            let item = go_trim(&value.str_val);
            if item.is_empty() {
                return String::new();
            }
            let Ok(mut address) = url_parse(item) else {
                return String::new();
            };
            if let Ok(base) = url_parse(page_url)
                && base.is_abs()
            {
                address = resolve_reference(&base, &address);
            }
            if valid_cover_url(&address) {
                address.to_url_string()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

/// Go: provider.ValidCoverURL —— http/https + hostname 非空 + 无 userinfo。
fn valid_cover_url(u: &GoUrl) -> bool {
    (u.scheme == "http" || u.scheme == "https") && !go_hostname(u).is_empty() && u.user.is_none()
}

/// Go url.URL.Hostname()：去端口（IPv6 保留方括号内）。
fn go_hostname(u: &GoUrl) -> String {
    let host = go_lossy(&u.host);
    match host.find(':') {
        None => host,
        Some(_) => {
            if host.contains(']') {
                host
            } else {
                host[..host.find(':').unwrap()].to_string()
            }
        }
    }
}

/// Go: provider.HTTPMediaURL。
fn is_provider_http_media_url(raw: &str) -> bool {
    let Ok(parsed) = url_parse(go_trim(raw)) else {
        return false;
    };
    (parsed.scheme == "http" || parsed.scheme == "https")
        && !go_hostname(&parsed).is_empty()
        && parsed.user.is_none()
}

/// Go string(bytes) 的无效 UTF-8 语义：逐字节替换 U+FFFD（Go accept 区间表）。
fn go_decode_rune(b: &[u8], i: usize) -> (char, usize) {
    let b0 = b[i];
    if b0 < 0x80 {
        return (b0 as char, 1);
    }
    let (need, first_lo, first_hi) = match b0 {
        0xC2..=0xDF => (1, 0x80, 0xBF),
        0xE0 => (2, 0xA0, 0xBF),
        0xE1..=0xEC => (2, 0x80, 0xBF),
        0xED => (2, 0x80, 0x9F),
        0xEE..=0xEF => (2, 0x80, 0xBF),
        0xF0 => (3, 0x90, 0xBF),
        0xF1..=0xF3 => (3, 0x80, 0xBF),
        0xF4 => (3, 0x80, 0x8F),
        _ => return ('\u{FFFD}', 1),
    };
    if i + need >= b.len() {
        return ('\u{FFFD}', 1);
    }
    let mut r = match need {
        1 => (b0 & 0x1F) as u32,
        2 => (b0 & 0x0F) as u32,
        _ => (b0 & 0x07) as u32,
    };
    for k in 1..=need {
        let c = b[i + k];
        let (lo, hi) = if k == 1 {
            (first_lo, first_hi)
        } else {
            (0x80, 0xBF)
        };
        if c < lo || c > hi {
            return ('\u{FFFD}', 1);
        }
        r = (r << 6) | ((c - 0x80) as u32);
    }
    match char::from_u32(r) {
        Some(ch) => (ch, need + 1),
        None => ('\u{FFFD}', 1),
    }
}

fn go_lossy(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let (ch, n) = go_decode_rune(b, i);
        out.push(ch);
        i += n;
    }
    out
}

// ---------- 黄菊纯函数 ----------

/// Go: unicode.IsControl —— U+0000–001F 与 U+007F–009F。
fn is_control(ch: char) -> bool {
    let c = ch as u32;
    c <= 0x1F || (0x7F..=0x9F).contains(&c)
}

/// Go: validHuangjuID —— 非空、≤450 字节、TrimSpace 等长、非 "."/".."、
/// 不含路径与保留字符、无控制字符。
fn valid_huangju_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 450
        && go_trim(value) == value
        && value != "."
        && value != ".."
        && !value.contains(['/', '\\', ':', '?', '#', '%', '|', '"', '<', '>'])
        && !value.chars().any(is_control)
}

/// Go: huangjuInteger —— Atoi(nativeText(value))，0<=n<=maximum 才 ok。
/// Atoi 溢出时 Go 返回钳位值（±MaxInt64）加 ErrRange，ok 仍为 false 但 n 保留钳位。
fn huangju_integer(value: &Node, maximum: i64) -> (i64, bool) {
    let text = native_text(value);
    match text.parse::<i64>() {
        Ok(n) => (n, n >= 0 && n <= maximum),
        Err(_) => match text.parse::<i128>() {
            Ok(n) => {
                let clamped = if n > i64::MAX as i128 {
                    i64::MAX
                } else if n < i64::MIN as i128 {
                    i64::MIN
                } else {
                    0
                };
                (clamped, false)
            }
            Err(_) => (0, false),
        },
    }
}

/// Go: huangjuCategoryNames —— category/categories 提取，TrimSpace、≤48 rune、
/// 去重、24 上限。
fn huangju_category_names(row: &[(String, Node)]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut seen: BTreeMap<String, bool> = BTreeMap::new();
    fn add(value: &Node, names: &mut Vec<String>, seen: &mut BTreeMap<String, bool>) {
        let raw = match value.kind {
            Kind::Object => match obj_get(&value.obj, "name") {
                Some(v) if v.kind == Kind::String => v.str_val.clone(),
                _ => String::new(),
            },
            Kind::String => value.str_val.clone(),
            _ => String::new(),
        };
        let name = go_trim(&raw);
        if !name.is_empty()
            && name.chars().count() <= 48
            && !seen.contains_key(name)
            && names.len() < 24
        {
            seen.insert(name.to_string(), true);
            names.push(name.to_string());
        }
    }
    if let Some(v) = obj_get(row, "category") {
        add(v, &mut names, &mut seen);
    }
    if let Some(entries) = obj_get(row, "categories")
        && entries.kind == Kind::Array
    {
        for entry in &entries.arr {
            add(entry, &mut names, &mut seen);
        }
    }
    names
}

/// Go: huangjuDramaFromMap —— 剧集映射；错误消息逐字对齐。
fn huangju_drama_from_map(
    row: &[(String, Node)],
    site: &str,
    source_id: &str,
) -> Result<Drama, String> {
    let id = map_string(row, &["id"]);
    let slug = map_string(row, &["slug"]);
    let title = match obj_get(row, "title") {
        Some(v) if v.kind == Kind::String => v.str_val.clone(),
        _ => String::new(),
    };
    if !valid_huangju_id(&id) || go_trim(&title).is_empty() {
        return Err("剧果返回的剧集信息不完整".to_string());
    }
    let mut source_id = source_id.to_string();
    if source_id.is_empty() {
        if !valid_huangju_id(&slug) {
            return Err("剧果返回的剧集地址无效".to_string());
        }
        source_id = format!("{}-{}", slug, id);
    }
    if !valid_huangju_id(&source_id) || !source_id.ends_with(&format!("-{}", id)) {
        return Err("剧果详情与请求剧集不符".to_string());
    }
    let mut episodes: i64 = 0;
    if let Some(v) = obj_get(row, "totalEpisodes")
        && v.kind != Kind::Null
    {
        let (n, valid) = huangju_integer(v, 100000);
        if !valid {
            return Err("剧果集数格式无效".to_string());
        }
        episodes = n;
    }
    let categories = huangju_category_names(row);
    let category = if categories.is_empty() {
        "短剧".to_string()
    } else {
        categories[0].clone()
    };
    let mut tags: Vec<String> = categories.clone();
    let region = map_string(row, &["region"]);
    if !region.is_empty() {
        tags.push(truncate_go(&region, 48));
    }
    let (year, year_valid) = match obj_get(row, "year") {
        Some(v) => huangju_integer(v, 9999),
        None => (0, false),
    };
    if year_valid && year >= 1000 {
        tags.push(format!("{}年", year));
    }
    let mut score = map_string(row, &["score"]);
    let score_valid = match go_parse_f64(&score) {
        Ok(value) => value > 0.0 && value <= 10.0 && !value.is_nan() && !value.is_infinite(),
        Err(_) => false,
    };
    if score_valid {
        tags.push(format!("评分 {}", score));
    } else {
        score = String::new();
    }
    let mut status = map_string(row, &["status"]);
    if status == "completed" {
        status = "finished".to_string();
    }
    if status != "finished" && status != "ongoing" {
        status = String::new();
    }
    let description = match obj_get(row, "description") {
        Some(v) if v.kind == Kind::String => v.str_val.clone(),
        _ => String::new(),
    };
    let cover = match obj_get(row, "coverUrl") {
        Some(v) => cover_address(v, &format!("{}/", site)),
        None => String::new(),
    };
    Ok(Drama {
        vip: None,
        id: drama_id(SOURCE_HUANGJU, &source_id),
        source: SOURCE_HUANGJU.to_string(),
        source_id: source_id.clone(),
        title: truncate_go(&title, 256),
        name: truncate_go(&title, 256),
        desc: truncate_go(&description, 12000),
        intro: truncate_go(&description, 12000),
        cover: Some(string_node(&cover)),
        cover_url: Some(string_node(&cover)),
        cover_url_snake: None,
        image: None,
        image_url: None,
        image_url_snake: None,
        img: None,
        pic: None,
        picture: None,
        poster: None,
        thumb: None,
        thumbnail: None,
        total_episode: Some(number_node(episodes)),
        total_episode_snake: None,
        chapter_count: None,
        chapter_count_snake: None,
        episode_count: Some(number_node(episodes)),
        episode_count_snake: None,
        total: None,
        episodes: None,
        duration: None,
        channel_name: "剧果".to_string(),
        category,
        category_name: String::new(),
        category_name_snake: String::new(),
        type_name: String::new(),
        type_name_snake: String::new(),
        sort_name: String::new(),
        sort_name_snake: String::new(),
        remark: String::new(),
        score,
        views: String::new(),
        heat: String::new(),
        online_date: String::new(),
        area: String::new(),
        year: String::new(),
        tags: if tags.is_empty() { None } else { Some(tags) },
        actors: None,
        release_status: status,
        content_kind: String::new(),
        sort_metadata: None,
    })
}

/// Go: huangjuExpiration —— 正整数秒/毫秒双阈值，否则 RFC3339Nano（失败归零）。
/// 返回 (epoch 秒, 纳秒, 偏移秒)。time.Unix/UnixMilli 按本地时区（沙箱 UTC+8）。
fn huangju_expiration(value: &Node) -> (i64, u32, i32) {
    let text = native_text(value);
    if let Ok(stamp) = text.parse::<i64>()
        && stamp > 0
        && stamp <= 253402300799000
    {
        if stamp > 100000000000 {
            // time.UnixMilli：秒向下取整，纳秒取余
            let secs = stamp.div_euclid(1000);
            let nanos = (stamp.rem_euclid(1000) * 1_000_000) as u32;
            return (secs, nanos, LOCAL_OFFSET);
        }
        return (stamp, 0, LOCAL_OFFSET);
    }
    match parse_rfc3339(&text) {
        Ok((secs, nanos, offset)) => (secs, nanos, offset),
        Err(_) => (ZERO_TIME_SECS, 0, 0),
    }
}

/// 沙箱本地时区偏移（UTC+8），time.Unix/UnixMilli 按本地时区序列化。
const LOCAL_OFFSET: i32 = 8 * 3600;

fn time_is_zero(t: (i64, u32, i32)) -> bool {
    t.0 == ZERO_TIME_SECS && t.1 == 0
}

/// 时间比较：先归一到 UTC 瞬间（秒 + 纳秒）。
fn time_instant(t: (i64, u32, i32)) -> (i64, u32) {
    let (mut secs, nanos, offset) = t;
    secs -= offset as i64;
    (secs, nanos)
}

fn time_before(a: (i64, u32, i32), b: (i64, u32, i32)) -> bool {
    let (sa, na) = time_instant(a);
    let (sb, nb) = time_instant(b);
    (sa, na) < (sb, nb)
}

fn format_time(t: (i64, u32, i32)) -> String {
    // Go json.Marshal(time.Time)：年份超出 [0,9999] 报错，包装层忽略错误返回空串
    let local = t.0 + t.2 as i64;
    let (y, _, _) = civil_from_days(local.div_euclid(86400));
    if !(0..=9999).contains(&y) {
        return String::new();
    }
    format_rfc3339(t.0, t.1, t.2)
}

// ---------- Set-Cookie 解析（go1.27 net/http ParseSetCookie 对齐） ----------

/// textproto.TrimString：去首尾 ASCII 空白（空格/制表/换行/回车）。
fn trim_string(s: &str) -> &str {
    s.trim_matches(|c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r')
}

/// httpguts token 字符：字母数字或 !#$%&'*+-.^_`|~。
fn is_token(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'!' | b'#'
                    | b'$'
                    | b'%'
                    | b'&'
                    | b'\''
                    | b'*'
                    | b'+'
                    | b'-'
                    | b'.'
                    | b'^'
                    | b'_'
                    | b'`'
                    | b'|'
                    | b'~'
            )
    })
}

/// validCookieValueByte：0x20..0x7F 且非 " ; \。
fn valid_cookie_value_byte(b: u8) -> bool {
    (0x20..0x7f).contains(&b) && b != b'"' && b != b';' && b != b'\\'
}

/// parseCookieValue：可选双引号剥离 + 逐字节校验。
fn parse_cookie_value(raw: &str, allow_double_quote: bool) -> Option<&str> {
    let mut s = raw;
    if allow_double_quote && s.len() > 1 && s.starts_with('"') && s.ends_with('"') {
        s = &s[1..s.len() - 1];
    }
    if !s.bytes().all(valid_cookie_value_byte) {
        return None;
    }
    Some(s)
}

/// Go: time.Parse(time.RFC1123, val) 与 "Mon, 02-Jan-2006 15:04:05 MST" 双布局。
/// 时区缩写一律按 0 偏移（GMT/UTC 与未知缩写在 Go 中均归零；沙箱本地为 UTC）。
/// 返回 (epoch 秒, 纳秒, 偏移秒)。
fn parse_cookie_expires(val: &str) -> Option<(i64, u32, i32)> {
    parse_rfc1123(val, false).or_else(|| parse_rfc1123(val, true))
}

/// RFC1123 布局解析："Mon, 02 Jan 2006 15:04:05 MST"（dash=true 时日期段用 '-'）。
fn parse_rfc1123(val: &str, dash: bool) -> Option<(i64, u32, i32)> {
    // Mon, DD Mon YYYY HH:MM:SS ZONE
    let b = val.as_bytes();
    if b.len() < 26 {
        return None;
    }
    // "Mon, " 前缀（星期缩写任意 3 字母 + ", "）
    if b[3] != b',' || b[4] != b' ' {
        return None;
    }
    let sep: u8 = if dash { b'-' } else { b' ' };
    let digits = |s: &[u8]| s.iter().all(|c| c.is_ascii_digit());
    if !digits(&b[5..7]) || b[7] != sep {
        return None;
    }
    let day: u32 = val[5..7].parse().ok()?;
    // 月份缩写
    let mon_str = &val[8..11];
    if b[11] != sep {
        return None;
    }
    let month: u32 = match mon_str {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    // 年份：两个布局均为 4 位（"2006"）
    if !digits(&b[12..16]) || b[16] != b' ' {
        return None;
    }
    let year: i64 = val[12..16].parse().ok()?;
    if !digits(&b[17..19])
        || b[19] != b':'
        || !digits(&b[20..22])
        || b[22] != b':'
        || !digits(&b[23..25])
    {
        return None;
    }
    let hour: u32 = val[17..19].parse().ok()?;
    let min: u32 = val[20..22].parse().ok()?;
    let sec: u32 = val[23..25].parse().ok()?;
    if hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    // 时区缩写：MST 布局（GMT/UTC/未知缩写均按 0 偏移；数字偏移不匹配此布局）
    let zone = &val[26..];
    if zone.is_empty() || !zone.bytes().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    // Go time.Parse 对月份日期按当月天数校验（含闰年）
    if day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some((
        days * 86400 + hour as i64 * 3600 + min as i64 * 60 + sec as i64,
        0,
        0,
    ))
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// civil_from_days 的逆变换（go-compat gotime 只给正向）。
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp as i64 + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Set-Cookie 解析结果。
struct ParsedCookie {
    name: String,
    value: String,
    expires: Option<(i64, u32, i32)>,
    max_age: i64,
}

/// Go: http.ParseSetCookie —— 失败返回 None（调用方跳过该条）。
fn parse_set_cookie(line: &str) -> Option<ParsedCookie> {
    let trimmed_line = trim_string(line);
    let parts: Vec<&str> = trimmed_line.split(';').collect();
    if parts.len() == 1 && parts[0].is_empty() {
        return None;
    }
    let first = trim_string(parts[0]);
    let (name_raw, value_raw) = first.split_once('=')?;
    let name = trim_string(name_raw);
    if !is_token(name) {
        return None;
    }
    let value = parse_cookie_value(value_raw, true)?;
    let mut cookie = ParsedCookie {
        name: name.to_string(),
        value: value.to_string(),
        expires: None,
        max_age: 0,
    };
    for part in parts.iter().skip(1) {
        let part = trim_string(part);
        if part.is_empty() {
            continue;
        }
        let (attr_raw, val_raw) = match part.split_once('=') {
            Some((a, v)) => (a, v),
            None => (part, ""),
        };
        // ascii.ToLower：非 ASCII 属性直接跳过
        if !attr_raw.is_ascii() {
            continue;
        }
        let attr = attr_raw.to_ascii_lowercase();
        let Some(val) = parse_cookie_value(val_raw, false) else {
            continue;
        };
        match attr.as_str() {
            "max-age" => {
                let Ok(mut secs) = val.parse::<i64>() else {
                    continue;
                };
                if secs != 0 && val.starts_with('0') {
                    continue;
                }
                if secs <= 0 {
                    secs = -1;
                }
                cookie.max_age = secs;
            }
            "expires" => match parse_cookie_expires(val) {
                Some(t) => cookie.expires = Some(t),
                None => {
                    cookie.expires = None;
                    continue;
                }
            },
            _ => {}
        }
    }
    Some(cookie)
}

/// Go: huangjuSignedCookie —— \s 按 Go RE2 语义展开为 [\t\n\f\r ]。
const SIGNED_COOKIE_PATTERN: &str =
    r#"(?:^|[,;\s])CloudFront-(Policy|Signature|Key-Pair-Id)\s*=\s*([^;,\s"']+)"#;

/// Go: providerMediaOrigin —— scheme/host 小写，去默认端口。
fn provider_media_origin(address: &GoUrl) -> String {
    let scheme = go_to_lower(&address.scheme);
    let host = go_to_lower(&go_lossy(&address.host));
    let port = go_port(address);
    let host = if (scheme == "https" && port == "443") || (scheme == "http" && port == "80") {
        host.strip_suffix(&format!(":{}", port))
            .unwrap_or(&host)
            .to_string()
    } else {
        host
    };
    format!("{}://{}", scheme, host)
}

/// Go url.URL.Port()：冒号后端口段（IPv6 取方括号外）。
fn go_port(u: &GoUrl) -> String {
    let host = go_lossy(&u.host);
    if host.starts_with('[') {
        if let Some(idx) = host.find("]:") {
            return host[idx + 2..].to_string();
        }
        return String::new();
    }
    match host.rfind(':') {
        Some(idx) => host[idx + 1..].to_string(),
        None => String::new(),
    }
}

/// Go: huangjuMediaCredentials（时钟注入版，对齐包装层 huangjuMediaCredentialsAt）。
/// headers 为 http.Header 的 JSON 形态；返回凭证 JSON。
fn huangju_media_credentials(
    headers: &[(String, Node)],
    address: &str,
    site: &str,
    expiration: &Node,
    now: (i64, u32, i32),
) -> Result<String, String> {
    let mut cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut expires = huangju_expiration(expiration);
    // response.Cookies()：逐条 ParseSetCookie
    for (name, values) in headers {
        if name != "Set-Cookie" {
            continue;
        }
        if let Node {
            kind: Kind::Array,
            arr,
            ..
        } = values
        {
            for entry in arr {
                if entry.kind != Kind::String {
                    continue;
                }
                if let Some(cookie) = parse_set_cookie(&entry.str_val) {
                    match cookie.name.as_str() {
                        "CloudFront-Policy" | "CloudFront-Signature" | "CloudFront-Key-Pair-Id" => {
                            cookies.insert(cookie.name.clone(), cookie.value.clone());
                            if let Some(exp) = cookie.expires
                                && !time_is_zero(exp)
                                && (time_is_zero(expires) || time_before(exp, expires))
                            {
                                expires = exp;
                            }
                            if cookie.max_age != 0 {
                                let capped = cookie.max_age.min(86400 * 365);
                                let candidate = (now.0 + capped, now.1, now.2);
                                if !time_is_zero(candidate)
                                    && (time_is_zero(expires) || time_before(candidate, expires))
                                {
                                    expires = candidate;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    // 正则回扫：原始 Set-Cookie 头逐条匹配（后写覆盖解析结果）
    let re = regex::Regex::new(SIGNED_COOKIE_PATTERN).unwrap();
    for (name, values) in headers {
        if name != "Set-Cookie" {
            continue;
        }
        if let Node {
            kind: Kind::Array,
            arr,
            ..
        } = values
        {
            for entry in arr {
                if entry.kind != Kind::String {
                    continue;
                }
                for cap in re.captures_iter(&entry.str_val) {
                    cookies.insert(format!("CloudFront-{}", &cap[1]), cap[2].to_string());
                }
            }
        }
    }
    let mut values: Vec<String> = Vec::new();
    for name in [
        "CloudFront-Policy",
        "CloudFront-Signature",
        "CloudFront-Key-Pair-Id",
    ] {
        let value = cookies.get(name).cloned().unwrap_or_default();
        let invalid = value.is_empty()
            || value.len() > 8192
            || value.contains([',', ';', '"', '\\'])
            || value.chars().any(|r| (r as u32) <= 32 || (r as u32) >= 127);
        if invalid {
            return Err("剧果未返回完整的媒体凭证，请重试".to_string());
        }
        values.push(format!("{}={}", name, value));
    }
    if !time_is_zero(expires) && !time_before(now, expires) {
        return Err("剧果媒体凭证已过期，请检查设备时间后重试".to_string());
    }
    let parsed = match url_parse(address) {
        Ok(p) => p,
        Err(_) => return Err("剧果播放地址无效".to_string()),
    };
    if !is_provider_http_media_url(address) || parsed.user.is_some() {
        return Err("剧果播放地址无效".to_string());
    }
    let origin = provider_media_origin(&parsed);
    let cookie = values.join("; ");
    let referer = format!("{}/", site);
    Ok(format!(
        "{{\"cookie\":{},\"origin\":{},\"referer\":{},\"userAgent\":{},\"expires\":{}}}",
        go_quote(&cookie),
        go_quote(&origin),
        go_quote(&referer),
        go_quote(HUANGJU_USER_AGENT),
        go_quote(&format_time(expires)),
    ))
}

// ---------- 导出入口 ----------

fn null_node() -> Node {
    Node {
        kind: Kind::Null,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

/// Port of `PortHuangjuValidID` (`core/portapi_huangju.go:21`).
pub fn port_huangju_valid_id(value: String) -> Result<bool, String> {
    Ok(valid_huangju_id(&value))
}

/// Port of `PortHuangjuInteger` (`core/portapi_huangju.go:26`).
pub fn port_huangju_integer(value_json: String, maximum: i64) -> Result<String, String> {
    let value = parse_first(value_json.as_bytes()).unwrap_or_else(|_| null_node());
    let (n, ok) = huangju_integer(&value, maximum);
    Ok(format!("{{\"n\":{},\"ok\":{}}}", n, ok))
}

/// Port of `PortHuangjuCategoryNames` (`core/portapi_huangju.go:40`).
/// 包装层忽略解码错误（row 保持 nil）；names 为 nil 切片时序列化为 "null"。
pub fn port_huangju_category_names(row_json: String) -> Result<String, String> {
    let row = match parse_first(row_json.as_bytes()) {
        Ok(node) if node.kind == Kind::Object => node.obj,
        _ => Vec::new(),
    };
    let names = huangju_category_names(&row);
    if names.is_empty() {
        return Ok("null".to_string());
    }
    let items: Vec<String> = names.iter().map(|n| go_quote(n)).collect();
    Ok(format!("[{}]", items.join(",")))
}

/// Go json.Decoder.Decode 的错误口径：截断输入报 "unexpected EOF"
/// （Unmarshal 同场景报 "unexpected end of JSON input"）。
fn decode_first(data: &[u8]) -> Result<Node, String> {
    parse_first(data).map_err(|msg| msg.replace("unexpected end of JSON input", "unexpected EOF"))
}

/// 解码 rowJSON：空流/纯空白报 EOF（Decoder 语义）；null → 空表；
/// 类型不符 → Go v1 兼容错误；语法错误原样透出。
fn decode_row(row_json: &str) -> Result<Vec<(String, Node)>, String> {
    if row_json
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        return Err("EOF".to_string());
    }
    let node = decode_first(row_json.as_bytes())?;
    match node.kind {
        Kind::Object => Ok(node.obj),
        Kind::Null => Ok(Vec::new()),
        other => Err(format!(
            "json: cannot unmarshal {} into Go value of type map[string]interface {{}}",
            other.name()
        )),
    }
}

/// Port of `PortHuangjuDramaFromMap` (`core/portapi_huangju.go:50`).
pub fn port_huangju_drama_from_map(
    row_json: String,
    site: String,
    source_id: String,
) -> Result<String, String> {
    let row = decode_row(&row_json)?;
    let drama = huangju_drama_from_map(&row, &site, &source_id)?;
    Ok(marshal_drama(&drama))
}

/// Port of `PortHuangjuExpiration` (`core/portapi_huangju.go:67`).
/// 序列化失败（年份越界）时包装层返回空串（nil bytes）。
pub fn port_huangju_expiration(value_json: String) -> Result<String, String> {
    let value = parse_first(value_json.as_bytes()).unwrap_or_else(|_| null_node());
    let formatted = format_time(huangju_expiration(&value));
    if formatted.is_empty() {
        return Ok(String::new());
    }
    Ok(go_quote(&formatted))
}

/// 解码 headersJSON 为 http.Header（map[string][]string），错误消息按 Go 口径。
fn parse_headers(headers_json: &str) -> Result<Vec<(String, Node)>, String> {
    if headers_json
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        return Err("EOF".to_string());
    }
    let node = decode_first(headers_json.as_bytes())?;
    match node.kind {
        Kind::Object => {
            for (key, value) in &node.obj {
                match &value.kind {
                    Kind::Array => {
                        for (i, entry) in value.arr.iter().enumerate() {
                            if entry.kind != Kind::String && entry.kind != Kind::Null {
                                return Err(format!(
                                    "json: cannot unmarshal {} into Header.{}.{} of type string",
                                    entry.kind.name(),
                                    key,
                                    i
                                ));
                            }
                        }
                    }
                    Kind::Null => {}
                    other => {
                        return Err(format!(
                            "json: cannot unmarshal {} into Go struct field Header.{} of type []string",
                            other.name(),
                            key
                        ));
                    }
                }
            }
            Ok(node.obj)
        }
        Kind::Null => Ok(Vec::new()),
        other => Err(format!(
            "json: cannot unmarshal {} into Go value of type http.Header",
            other.name()
        )),
    }
}

/// Port of `PortHuangjuMediaCredentials` (`core/portapi_huangju.go:79`).
pub fn port_huangju_media_credentials(
    headers_json: String,
    address: String,
    site: String,
    expiration_json: String,
    now_json: String,
) -> Result<String, String> {
    let headers = parse_headers(&headers_json)?;
    let expiration = parse_first(expiration_json.as_bytes()).unwrap_or_else(|_| null_node());
    // 包装层用 time.Parse(time.RFC3339Nano, nowJSON)：错误消息布局含纳秒占位
    let now = parse_rfc3339(&now_json).map_err(|msg| {
        msg.replace(
            "2006-01-02T15:04:05Z07:00",
            "2006-01-02T15:04:05.999999999Z07:00",
        )
    })?;
    huangju_media_credentials(&headers, &address, &site, &expiration, now)
}
