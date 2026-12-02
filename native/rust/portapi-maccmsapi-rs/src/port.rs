//! The Rust port of `sources/maccmsapi/maccmsapi.go`（maccms 纯解析函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码 + 沙箱真实 Go 运行逐项验证）：
//! - vodText 的 float64 走 FormatFloat('f',-1) 十进制展开（1e21→"1000000000000000000000"，
//!   -0→"-0"）；bool/nil/容器→""；
//! - vodIDString 的 float64 走 Itoa(int)（截断 + 溢出回绕，1e21→i64::MIN）；nil→"<nil>"、
//!   bool→"true"、slice→"[1]"、map→"map[x:1]"（fmt %v：浮点 'g' 最短格式、键排序）；
//! - flexInt：float64 截断回绕；字符串 Sscanf("%d")（"42abc"→42、"1e2"→1、"abc"→0、
//!   溢出→0）；null/bool/容器→0 不报错；
//! - vodTimeOnlineDate：time.Unix 用本地时区 Asia/Shanghai（Go 内部 sec+unixToInternal+
//!   offset 按 int64 回绕后按 u64 取日期）；"2024-5-1" 前缀解析失败（严格两位），
//!   月/日范围与闰年按 Go time.Parse 校验；
//! - vodDurationSeconds："1:2:3:4"→0、"1:-5"→0、"  45 : 12  "→2712、"1e2"→100、
//!   "0x10"→0（ParseFloat 拒绝无 p 指数的 hex）、"1e400"→ErrRange→0；
//! - stripHTMLTags：regexp `<[^>]+>`（`<>` 空标签不剥，`< b >` 会剥）+ html.UnescapeString
//!   全表（对齐层在共享 crate go-compat::htmlent）+ U+00A0 归一；
//! - response 结构体解码：string 字段类型不匹配报错（PortDramas 返回 "[]"），
//!   flexInt 字段不报错；JSON 顶层 null → 零值结构体；
//! - JSON 入参按 Go encoding/json 解码：数字溢出（1e400）解码失败 → 包装返回 ""/[]。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::gotime::civil_from_days;
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{go_f64_to_i64, go_parse_f64, unescape_html};
use regex::Regex;
use std::sync::OnceLock;

// ---------- fmt / strconv 对齐 ----------

/// Go strconv.FormatFloat(f,'g',-1,64)（fmt %v 的浮点格式）：
/// 最短数字，exp < -4 或 exp >= 6 用 'e'（指数至少两位），否则定点展开。
fn go_g_format(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "+Inf" } else { "-Inf" }.to_string();
    }
    let neg = f.is_sign_negative();
    let s = format!("{:e}", f.abs());
    let (mant, exp_str) = s.split_once('e').expect("LowerExp format");
    let exp: i32 = exp_str.parse().expect("exponent");
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let body = if !(-4..6).contains(&exp) {
        let e = if exp >= 0 {
            format!("e+{exp:02}")
        } else {
            format!("e-{:02}", -exp)
        };
        format!("{mant}{e}")
    } else {
        let dp = exp + 1; // 小数点位置（相对数字串起点）
        let nd = digits.len() as i32;
        if dp <= 0 {
            format!("0.{}{}", "0".repeat((-dp) as usize), digits)
        } else if dp >= nd {
            format!("{}{}", digits, "0".repeat((dp - nd) as usize))
        } else {
            format!("{}.{}", &digits[..dp as usize], &digits[dp as usize..])
        }
    };
    if neg { format!("-{body}") } else { body }
}

/// Go strconv.ParseInt(s,10,64)：可选 +/-、纯数字；溢出/语法错 → None（调用方走字符串分支）。
fn parse_int64(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let (neg, rest) = match bytes[0] {
        b'+' => (false, &bytes[1..]),
        b'-' => (true, &bytes[1..]),
        _ => (false, bytes),
    };
    if rest.is_empty() {
        return None;
    }
    let mut acc: i64 = 0;
    for &c in rest {
        if !c.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?;
        let d = (c - b'0') as i64;
        acc = if neg {
            acc.checked_sub(d)?
        } else {
            acc.checked_add(d)?
        };
    }
    Some(acc)
}

// ---------- 时间对齐 ----------

/// Go time.Unix(secs,0).Format("2006-01-02")，本地时区 Asia/Shanghai(+8h 固定偏移)。
/// Go 内部：sec += unixToInternal(62135596800) + offset(28800)，int64 回绕后按 u64 取日期。
fn format_unix_date_local(secs: i64) -> String {
    let abs = secs.wrapping_add(62135596800 + 28800) as u64;
    let days = (abs / 86400) as i64; // u64 值域内必为正
    let (y, m, d) = civil_from_days(days - 719162);
    if (0..=9999).contains(&y) {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!("{y}-{m:02}-{d:02}")
    }
}

/// Go time.Parse("2006-01-02", s)：严格 4-2-2 位数字，月 1-12、日按当月天数（含闰年）校验。
/// 入参按字节切（Go s[:10] 语义），非 ASCII 直接判失败。
fn parse_go_date(b: &[u8]) -> Option<String> {
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    if !b[..4].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let year: i64 = b[..4]
        .iter()
        .fold(0i64, |acc, &c| acc * 10 + (c - b'0') as i64);
    let two = |r: &[u8]| -> Option<i64> {
        if r.len() == 2 && r.iter().all(|c| c.is_ascii_digit()) {
            Some(((r[0] - b'0') * 10 + (r[1] - b'0')) as i64)
        } else {
            None
        }
    };
    let month = two(&b[5..7])?;
    let day = two(&b[8..10])?;
    if !(1..=12).contains(&month) {
        return None; // month out of range
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=days_in_month[(month - 1) as usize]).contains(&day) {
        return None; // day out of range
    }
    Some(String::from_utf8_lossy(b).into_owned())
}

// ---------- 解析辅助 ----------

fn strip_tags_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("valid regex"))
}

/// RawMessage 语义的字符串化：Trim(`"`) 后 TrimSpace。
fn raw_to_trimmed(raw: &[u8]) -> String {
    let s = std::str::from_utf8(raw).unwrap_or("");
    s.trim_matches('"').trim().to_string()
}

/// Go json.Unmarshal 到 any 时数字溢出（1e400 → float64 失败）→ 整体解码错误。
fn has_infinite_number(node: &Node) -> bool {
    match node.kind {
        Kind::Number => node.num.is_infinite(),
        Kind::Array => node.arr.iter().any(has_infinite_number),
        Kind::Object => node.obj.iter().any(|(_, v)| has_infinite_number(v)),
        _ => false,
    }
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

fn number_node(f: f64) -> Node {
    Node {
        kind: Kind::Number,
        start: 0,
        end: 0,
        bool_val: false,
        num: f,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

// ---------- maccmsapi 解析函数移植 ----------

/// Go: vodActors —— 逗号/顿号/斜杠/竖线分隔，空格兜底；只保留前 8 位主演。
fn vod_actors(raw: &str) -> Option<Vec<String>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for name in raw.split([',', '\u{ff0c}', '\u{3001}', '/', '|']) {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        out.push(name.to_string());
        if out.len() >= 8 {
            break;
        }
    }
    if out.is_empty() {
        return None; // Go: var out []string 未追加 → nil → json "null"
    }
    Some(out)
}

/// Go: vodTimeOnlineDate —— unix 秒（数字）或 "2006-01-02 15:04:05" 字符串；非法返回空串。
fn vod_time_online_date(raw: &[u8]) -> String {
    let s = raw_to_trimmed(raw);
    if s.is_empty() || s == "null" {
        return String::new();
    }
    if let Some(secs) = parse_int64(&s) {
        // 小于 1e9 的时间戳（1973 前后）视为无效，避免 4 位年份被误当秒。
        if secs < 1_000_000_000 {
            return String::new();
        }
        return format_unix_date_local(secs);
    }
    if s.len() >= 10
        && let Some(date) = parse_go_date(&s.as_bytes()[..10])
    {
        return date;
    }
    String::new()
}

/// Go: vodDurationSeconds —— 数字秒、"45:12"（分:秒）、"1:05:30"（时:分:秒）；无法识别返回 0。
fn vod_duration_seconds(raw: &[u8]) -> f64 {
    let s = raw_to_trimmed(raw);
    if s.is_empty() || s == "null" {
        return 0.0;
    }
    if let Ok(secs) = go_parse_f64(&s) {
        return secs;
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return 0.0;
    }
    let mut total = 0.0f64;
    for part in parts {
        let value = match go_parse_f64(part.trim()) {
            Ok(v) => v,
            Err(()) => return 0.0,
        };
        if value < 0.0 {
            return 0.0;
        }
        total = total * 60.0 + value;
    }
    total
}

/// Go: vodText —— 松散类型字段统一为字符串；零值返回空串。
fn vod_text(node: &Node) -> String {
    match node.kind {
        Kind::String => node.str_val.trim().to_string(),
        Kind::Number => format!("{}", node.num), // FormatFloat('f',-1)：Rust Display 同为十进制最短
        _ => String::new(),
    }
}

/// fmt %v（递归）：浮点 'g' 最短格式、数组空格连接、map 键排序。
fn sprintf_v(node: &Node) -> String {
    match node.kind {
        Kind::Null => "<nil>".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => go_g_format(node.num),
        Kind::String => node.str_val.clone(),
        Kind::Array => format!(
            "[{}]",
            node.arr.iter().map(sprintf_v).collect::<Vec<_>>().join(" ")
        ),
        Kind::Object => {
            // Go map[string]any：重复键后者覆盖，按键字节序排序
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = sprintf_v(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            format!(
                "map[{}]",
                entries
                    .iter()
                    .map(|(k, v)| format!("{k}:{v}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        }
    }
}

/// Go: vodIDString —— float64→Itoa(int)（截断+回绕）、string 原样、其余 fmt %v。
fn vod_id_string(node: &Node) -> String {
    match node.kind {
        Kind::Number => go_f64_to_i64(node.num).to_string(),
        Kind::String => node.str_val.clone(),
        _ => sprintf_v(node),
    }
}

/// Go: stripHTMLTags —— 剥标签 + 解 HTML 实体 + U+00A0 归一。
fn strip_html_tags(s: &str) -> String {
    let s = strip_tags_re().replace_all(s, "").into_owned();
    let s = unescape_html(&s);
    s.replace('\u{00a0}', " ")
}

/// Go: firstMediaURL —— $/# 切分后取第二个非空段（即首个 URL）。
fn first_media_url(play: &str) -> String {
    let mut index = 0;
    for part in play.split(['$', '#']) {
        if part.trim().is_empty() {
            continue;
        }
        if index % 2 == 1 {
            return part.trim().to_string();
        }
        index += 1;
    }
    String::new()
}

/// Go: url.QueryEscape —— 空格→+，字母数字与 -_.~ 保留，其余 %XX 大写。
fn query_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Go: searchURL。
fn search_url(base: &str, query: &str, page: i64) -> String {
    format!(
        "{}/api.php/provide/vod/?ac=list&wd={}&pg={}",
        base,
        query_escape(query),
        page.max(1)
    )
}

/// Go: catalogURL。
fn catalog_url(base: &str, type_id: &str, page: i64) -> String {
    if type_id.is_empty() {
        return format!("{}/api.php/provide/vod/?ac=list&pg={}", base, page);
    }
    format!(
        "{}/api.php/provide/vod/?ac=list&t={}&pg={}",
        base, type_id, page
    )
}

/// Go: provider.Truncate —— TrimSpace 后按 rune 截断，超长补「...」。
fn truncate(s: &str, n: usize) -> String {
    let s = s.trim();
    let runes: Vec<char> = s.chars().collect();
    if runes.len() <= n {
        return s.to_string();
    }
    let cut: String = runes[..n].iter().collect();
    format!("{cut}...")
}

/// Go: provider.DramaID —— source 不裁剪，sourceID TrimSpace。
fn drama_id(source: &str, source_id: &str) -> String {
    format!("{}:{}", source, source_id.trim())
}

/// Go: provider.ReleaseStatus —— 常见完结/连载别名归一；total/current 为 0 时只看别名。
fn release_status(raw: &str, total: i64, current: i64) -> String {
    match raw.trim().to_lowercase().as_str() {
        "over" | "finished" | "completed" | "2" | "已完结" | "完结" => {
            return "finished".to_string();
        }
        "ongoing" | "serializing" | "1" | "连载中" | "更新中" => {
            return "ongoing".to_string();
        }
        _ => {}
    }
    if total > 0 && current >= total {
        return "finished".to_string();
    }
    if current > 0 {
        return "ongoing".to_string();
    }
    String::new()
}

// ---------- response 结构体解码（Go encoding/json 语义） ----------

#[derive(Default)]
struct Vod {
    vod_id: Option<Node>,
    vod_name: String,
    type_id: Option<Node>,
    type_name: String,
    vod_pic: String,
    vod_content: String,
    vod_remarks: String,
    vod_actor: String,
    vod_time: Vec<u8>,
    vod_area: Option<Node>,
    vod_year: Option<Node>,
    vod_score: Option<Node>,
    vod_duration: Vec<u8>,
    vod_play_from: String,
    vod_play_url: String,
}

#[derive(Default)]
struct Response {
    list: Vec<Vod>,
}

/// string 字段：String 或 Null（其余类型 → Go UnmarshalTypeError）。
fn get_string(node: &Node) -> Result<String, ()> {
    match node.kind {
        Kind::String => Ok(node.str_val.clone()),
        Kind::Null => Ok(String::new()),
        _ => Err(()),
    }
}

fn decode_vod(data: &[u8], node: &Node) -> Result<Vod, ()> {
    let mut vod = Vod::default();
    match node.kind {
        Kind::Null => return Ok(vod),
        Kind::Object => {}
        _ => return Err(()),
    }
    for (k, v) in &node.obj {
        match k.as_str() {
            "vod_id" => vod.vod_id = Some(v.clone()),
            "vod_name" => vod.vod_name = get_string(v)?,
            "type_id" => vod.type_id = Some(v.clone()),
            "type_name" => vod.type_name = get_string(v)?,
            "vod_pic" => vod.vod_pic = get_string(v)?,
            "vod_content" => vod.vod_content = get_string(v)?,
            "vod_remarks" => vod.vod_remarks = get_string(v)?,
            "vod_actor" => vod.vod_actor = get_string(v)?,
            "vod_time" => vod.vod_time = v.raw(data).to_vec(),
            "vod_area" => vod.vod_area = Some(v.clone()),
            "vod_year" => vod.vod_year = Some(v.clone()),
            "vod_score" => vod.vod_score = Some(v.clone()),
            "vod_duration" => vod.vod_duration = v.raw(data).to_vec(),
            "vod_play_from" => vod.vod_play_from = get_string(v)?,
            "vod_play_url" => vod.vod_play_url = get_string(v)?,
            _ => {}
        }
    }
    Ok(vod)
}

/// response 解码：顶层 null → 零值；非对象 → 错误；string 字段查型，flexInt 不查型。
fn decode_response(data: &[u8], node: &Node) -> Result<Response, ()> {
    let mut resp = Response::default();
    match node.kind {
        Kind::Null => return Ok(resp),
        Kind::Object => {}
        _ => return Err(()),
    }
    for (k, v) in &node.obj {
        match k.as_str() {
            "msg" => {
                get_string(v)?;
            }
            "list" => match v.kind {
                Kind::Null => {}
                Kind::Array => {
                    let mut items = Vec::with_capacity(v.arr.len());
                    for e in &v.arr {
                        items.push(decode_vod(data, e)?);
                    }
                    resp.list = items;
                }
                _ => return Err(()),
            },
            _ => {}
        }
    }
    Ok(resp)
}

/// Go: dramasForSpec —— vod 列表归一化为完整 Drama（spec/channel 参数化形态）。
fn dramas_for_spec(decoded: &Response, spec_id: &str, channel: &str) -> String {
    let mut parts = Vec::with_capacity(decoded.list.len());
    for item in &decoded.list {
        let id = vod_id_string(item.vod_id.as_ref().unwrap_or(&Node {
            kind: Kind::Null,
            start: 0,
            end: 0,
            bool_val: false,
            num: 0.0,
            lit: String::new(),
            str_val: String::new(),
            arr: Vec::new(),
            obj: Vec::new(),
        }));
        if id.is_empty() {
            continue;
        }
        let intro = truncate(&strip_html_tags(&item.vod_content), 500);
        let remarks = item.vod_remarks.trim().to_string();
        let null_node = Node {
            kind: Kind::Null,
            start: 0,
            end: 0,
            bool_val: false,
            num: 0.0,
            lit: String::new(),
            str_val: String::new(),
            arr: Vec::new(),
            obj: Vec::new(),
        };
        let d = Drama {
            vip: None,
            id: drama_id(spec_id, &id),
            source: spec_id.to_string(),
            source_id: id.clone(),
            title: item.vod_name.trim().to_string(),
            name: item.vod_name.trim().to_string(),
            desc: intro.clone(),
            intro,
            cover: Some(string_node(&item.vod_pic)),
            cover_url: Some(string_node(&item.vod_pic)),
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
            total_episode: None,
            total_episode_snake: None,
            chapter_count: None,
            chapter_count_snake: None,
            episode_count: None,
            episode_count_snake: None,
            total: None,
            episodes: None,
            duration: Some(number_node(vod_duration_seconds(&item.vod_duration))),
            channel_name: channel.to_string(),
            category: String::new(),
            category_name: item.type_name.clone(),
            category_name_snake: String::new(),
            type_name: String::new(),
            type_name_snake: String::new(),
            sort_name: String::new(),
            sort_name_snake: String::new(),
            remark: remarks.clone(),
            score: vod_text(item.vod_score.as_ref().unwrap_or(&null_node)),
            views: String::new(),
            heat: String::new(),
            online_date: vod_time_online_date(&item.vod_time),
            area: vod_text(item.vod_area.as_ref().unwrap_or(&null_node)),
            year: vod_text(item.vod_year.as_ref().unwrap_or(&null_node)),
            tags: None,
            actors: vod_actors(&item.vod_actor),
            release_status: release_status(&remarks, 0, 0),
            content_kind: String::new(),
            sort_metadata: None,
        };
        parts.push(marshal_drama(&d));
    }
    format!("[{}]", parts.join(","))
}

// ---------- 端口函数 ----------

/// Port of `PortVodActors` (`sources/maccmsapi/portapi_maccmsapi.go:22`).
pub fn port_vod_actors(raw: String) -> Result<String, String> {
    Ok(match vod_actors(&raw) {
        None => "null".to_string(),
        Some(actors) => format!(
            "[{}]",
            actors
                .iter()
                .map(|a| go_quote(a))
                .collect::<Vec<_>>()
                .join(",")
        ),
    })
}

/// Port of `PortVodTimeOnlineDate` (`sources/maccmsapi/portapi_maccmsapi.go:28`).
pub fn port_vod_time_online_date(raw_json: String) -> Result<String, String> {
    Ok(vod_time_online_date(raw_json.as_bytes()))
}

/// Port of `PortVodDurationSeconds` (`sources/maccmsapi/portapi_maccmsapi.go:33`).
pub fn port_vod_duration_seconds(raw_json: String) -> Result<f64, String> {
    Ok(vod_duration_seconds(raw_json.as_bytes()))
}

/// Port of `PortVodText` (`sources/maccmsapi/portapi_maccmsapi.go:38`).
pub fn port_vod_text(value_json: String) -> Result<String, String> {
    let node = match parse(value_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    if has_infinite_number(&node) {
        return Ok(String::new()); // Go: float64 溢出 → UnmarshalTypeError → ""
    }
    Ok(vod_text(&node))
}

/// Port of `PortVodIDString` (`sources/maccmsapi/portapi_maccmsapi.go:47`).
pub fn port_vod_id_string(value_json: String) -> Result<String, String> {
    let node = match parse(value_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    if has_infinite_number(&node) {
        return Ok(String::new());
    }
    Ok(vod_id_string(&node))
}

/// Port of `PortStripHTMLTags` (`sources/maccmsapi/portapi_maccmsapi.go:56`).
pub fn port_strip_html_tags(s: String) -> Result<String, String> {
    Ok(strip_html_tags(&s))
}

/// Port of `PortFirstMediaURL` (`sources/maccmsapi/portapi_maccmsapi.go:59`).
pub fn port_first_media_url(play: String) -> Result<String, String> {
    Ok(first_media_url(&play))
}

/// Port of `PortSearchURL` (`sources/maccmsapi/portapi_maccmsapi.go:62`).
pub fn port_search_url(base: String, query: String, page: i64) -> Result<String, String> {
    Ok(search_url(&base, &query, page))
}

/// Port of `PortCatalogURL` (`sources/maccmsapi/portapi_maccmsapi.go:65`).
pub fn port_catalog_url(base: String, type_id: String, page: i64) -> Result<String, String> {
    Ok(catalog_url(&base, &type_id, page))
}

/// Port of `PortDramas` (`sources/maccmsapi/portapi_maccmsapi.go:70`).
pub fn port_dramas(
    decoded_json: String,
    spec_id: String,
    channel: String,
) -> Result<String, String> {
    let node = match parse(decoded_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("[]".to_string()),
    };
    let decoded = match decode_response(decoded_json.as_bytes(), &node) {
        Ok(r) => r,
        Err(_) => return Ok("[]".to_string()),
    };
    Ok(dramas_for_spec(&decoded, &spec_id, &channel))
}
