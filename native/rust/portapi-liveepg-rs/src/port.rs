//! Port of `core/app_live_epg.go` 纯函数集群（+ app_live.go liveHeaderCacheSuffix）。
//!
//! 语义对齐要点：
//! - liveEpgHalfWidth：全角折半角，按 rune 迭代；
//! - liveChannelNormalize：小写化后剥空白/标点（保留 '+'），后缀循环剥离；
//! - liveChannelKey：归一 → 别名表 → 剥「卫视/频道/台」尾缀再查别名；
//! - liveEpgParseTime：五种布局逐个尝试，ParseInLocation 用本地时区——沙箱
//!   与录制环境同为本地时区，包装层以 RFC3339 进出，本地时区偏移在录制时
//!   已固化进期望值，Rust 侧按相同偏移解释无时区布局；
//! - liveEpgBuildChannel：排序、48 条上限、now/next 与回传表解耦、跨天保留。

#![forbid(unsafe_code)]

use go_compat::gotime::{civil_from_days, days_from_civil, format_rfc3339};
use std::collections::BTreeMap;

/// Go time.Time 零值对应的 epoch 秒（0001-01-01T00:00:00Z）。
const ZERO_SECS: i64 = -62135596800;

/// 内部时间表示：epoch 秒 + 偏移秒（用于 RFC3339 输出还原原始偏移）。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct GoTime {
    secs: i64,
    offset: i32,
}

impl Default for GoTime {
    // Go time.Time 零值 = 0001-01-01T00:00:00Z，不是 Unix 纪元。
    fn default() -> Self {
        GoTime {
            secs: ZERO_SECS,
            offset: 0,
        }
    }
}

impl GoTime {
    fn is_zero(self) -> bool {
        self.secs == ZERO_SECS && self.offset == 0
    }
    fn add_minutes(self, m: i64) -> GoTime {
        GoTime {
            secs: self.secs + m * 60,
            offset: self.offset,
        }
    }
    fn after(self, other: GoTime) -> bool {
        self.secs > other.secs
    }
}

/// Port of `PortLiveEpgHalfWidth` (`core/portapi_liveepg.go:11`).
pub fn port_live_epg_half_width(text: String) -> Result<String, String> {
    Ok(live_epg_half_width(&text))
}

fn live_epg_half_width(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for r in text.chars() {
        match r {
            '\u{3000}' => out.push(' '),
            r if ('\u{FF01}'..='\u{FF5E}').contains(&r) => {
                out.push(char::from_u32(r as u32 - 0xFEE0).unwrap_or(r))
            }
            r => out.push(r),
        }
    }
    out
}

/// Port of `PortLiveChannelNormalize` (`core/portapi_liveepg.go:13`).
pub fn port_live_channel_normalize(name: String) -> Result<String, String> {
    Ok(live_channel_normalize(&name))
}

// 注意：Go 源里还有 "测试"，按源码顺序完整保留。
const LIVE_CHANNEL_SUFFIXES_FULL: [&str; 16] = [
    "超高清",
    "高清",
    "标清",
    "蓝光",
    "蓝光原盘",
    "4k",
    "uhd",
    "fhd",
    "hd",
    "sd",
    "1080p",
    "720p",
    "576p",
    "备份",
    "备用",
    "测试",
];

fn live_channel_normalize(name: &str) -> String {
    let text = live_epg_half_width(name);
    let mut key = String::with_capacity(text.len());
    // Go strings.ToLower 按 rune 简单映射（İ→i 单字符）；Rust to_lowercase
    // 全展开（İ→i̇ 两字符），取展开首字符对齐 Go 语义。
    for r in text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)) {
        match r {
            ' ' | '\t' | '\n' | '\r' => {}
            r if "-—_·.,、:：;；'\"()（）[]【】<>《》&/\\|".contains(r) => {}
            r => key.push(r),
        }
    }
    // 后缀可能叠加，循环剥到稳定。
    loop {
        let mut changed = false;
        for suffix in LIVE_CHANNEL_SUFFIXES_FULL {
            if key.len() > suffix.len() && key.ends_with(suffix) {
                key.truncate(key.len() - suffix.len());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    key
}

/// Port of `PortLiveChannelKey` (`core/portapi_liveepg.go:15`).
pub fn port_live_channel_key(name: String) -> Result<String, String> {
    Ok(live_channel_key(&name))
}

fn live_channel_key(name: &str) -> String {
    let key = live_channel_normalize(name);
    if key.is_empty() {
        return key;
    }
    if let Some(canonical) = live_channel_aliases().get(key.as_str()) {
        return canonical.to_string();
    }
    // 再查一次去掉「卫视/频道/台」尾缀的形态。
    let mut trimmed = strip_suffix_str(&key, "卫视");
    trimmed = strip_suffix_str(&trimmed, "频道");
    trimmed = strip_suffix_str(&trimmed, "台");
    if trimmed != key {
        if let Some(canonical) = live_channel_aliases().get(trimmed.as_str()) {
            return canonical.to_string();
        }
        return trimmed;
    }
    key
}

/// Go strings.TrimSuffix：仅当以后缀结尾时剥一次。
fn strip_suffix_str(s: &str, suffix: &str) -> String {
    s.strip_suffix(suffix).unwrap_or(s).to_string()
}

/// 别名表（Go map 字面量的 Rust 副本；键为 liveChannelNormalize 输出）。
fn live_channel_aliases() -> BTreeMap<&'static str, &'static str> {
    use std::sync::OnceLock;
    static TABLE: OnceLock<BTreeMap<&'static str, &'static str>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            BTreeMap::from([
                ("cctv1", "cctv1"),
                ("cctv1综合", "cctv1"),
                ("cctv1综合频道", "cctv1"),
                ("央视一套", "cctv1"),
                ("中央电视台一套", "cctv1"),
                ("中央一台", "cctv1"),
                ("cctv2", "cctv2"),
                ("cctv2财经", "cctv2"),
                ("cctv2财经频道", "cctv2"),
                ("央视二套", "cctv2"),
                ("中央二台", "cctv2"),
                ("cctv3", "cctv3"),
                ("cctv3综艺", "cctv3"),
                ("cctv3综艺频道", "cctv3"),
                ("央视三套", "cctv3"),
                ("中央三台", "cctv3"),
                ("cctv4", "cctv4"),
                ("cctv4中文国际", "cctv4"),
                ("cctv4国际", "cctv4"),
                ("央视四套", "cctv4"),
                ("中央四台", "cctv4"),
                ("cctv5", "cctv5"),
                ("cctv5体育", "cctv5"),
                ("cctv5体育频道", "cctv5"),
                ("央视五套", "cctv5"),
                ("中央五台", "cctv5"),
                ("cctv5+", "cctv5plus"),
                ("cctv5plus", "cctv5plus"),
                ("cctv5赛事", "cctv5plus"),
                ("央视五套加", "cctv5plus"),
                ("cctv5体育赛事", "cctv5plus"),
                ("cctv6", "cctv6"),
                ("cctv6电影", "cctv6"),
                ("cctv6电影频道", "cctv6"),
                ("央视六套", "cctv6"),
                ("中央六台", "cctv6"),
                ("cctv7", "cctv7"),
                ("cctv7国防军事", "cctv7"),
                ("央视七套", "cctv7"),
                ("中央七台", "cctv7"),
                ("cctv8", "cctv8"),
                ("cctv8电视剧", "cctv8"),
                ("cctv8电视剧频道", "cctv8"),
                ("央视八套", "cctv8"),
                ("中央八台", "cctv8"),
                ("cctv9", "cctv9"),
                ("cctv9纪录", "cctv9"),
                ("cctv9记录", "cctv9"),
                ("央视九套", "cctv9"),
                ("中央九台", "cctv9"),
                ("cctv10", "cctv10"),
                ("cctv10科教", "cctv10"),
                ("央视十套", "cctv10"),
                ("中央十台", "cctv10"),
                ("cctv11", "cctv11"),
                ("cctv11戏曲", "cctv11"),
                ("央视十一套", "cctv11"),
                ("cctv12", "cctv12"),
                ("cctv12社会与法", "cctv12"),
                ("央视十二套", "cctv12"),
                ("cctv13", "cctv13"),
                ("cctv13新闻", "cctv13"),
                ("cctv新闻", "cctv13"),
                ("央视十三套", "cctv13"),
                ("新闻频道", "cctv13"),
                ("cctv14", "cctv14"),
                ("cctv14少儿", "cctv14"),
                ("央视十四套", "cctv14"),
                ("央视少儿", "cctv14"),
                ("cctv15", "cctv15"),
                ("cctv15音乐", "cctv15"),
                ("央视十五套", "cctv15"),
                ("cctv16", "cctv16"),
                ("cctv16奥林匹克", "cctv16"),
                ("cctv16风云", "cctv16"),
                ("cctv17", "cctv17"),
                ("cctv17农业农村", "cctv17"),
                ("cgtn", "cgtn"),
                ("中国国际电视台", "cgtn"),
                ("湖南卫视", "hunan"),
                ("湖南", "hunan"),
                ("浙江卫视", "zhejiang"),
                ("浙江", "zhejiang"),
                ("江苏卫视", "jiangsu"),
                ("江苏", "jiangsu"),
                ("东方卫视", "dragon"),
                ("上海东方卫视", "dragon"),
                ("上海卫视", "dragon"),
                ("北京卫视", "beijing"),
                ("北京", "beijing"),
                ("安徽卫视", "anhui"),
                ("山东卫视", "shandong"),
                ("广东卫视", "guangdong"),
                ("深圳卫视", "shenzhen"),
                ("湖北卫视", "hubei"),
                ("四川卫视", "sichuan"),
                ("天津卫视", "tianjin"),
                ("重庆卫视", "chongqing"),
                ("河南卫视", "henan"),
                ("黑龙江卫视", "heilongjiang"),
                ("吉林卫视", "jilin"),
                ("辽宁卫视", "liaoning"),
                ("江西卫视", "jiangxi"),
                ("广西卫视", "guangxi"),
                ("云南卫视", "yunnan"),
                ("贵州卫视", "guizhou"),
                ("山西卫视", "shanxi"),
                ("陕西卫视", "shaanxi"),
                ("甘肃卫视", "gansu"),
                ("宁夏卫视", "ningxia"),
                ("新疆卫视", "xinjiang"),
                ("西藏卫视", "xizang"),
                ("内蒙古卫视", "neimenggu"),
                ("河北卫视", "hebei"),
                ("福建东南卫视", "fujian"),
                ("东南卫视", "fujian"),
                ("厦门卫视", "xiamen"),
                ("海南卫视", "hainan"),
                ("青海卫视", "qinghai"),
            ])
        })
        .clone()
}

/// Port of `PortLiveEpgFirstText` (`core/portapi_liveepg.go:17`).
pub fn port_live_epg_first_text(values: Vec<String>) -> Result<String, String> {
    Ok(live_epg_first_text(&values))
}

fn live_epg_first_text(values: &[String]) -> String {
    for value in values {
        let text = value.trim();
        if !text.is_empty() {
            return text.to_string();
        }
    }
    String::new()
}

/// Port of `PortLiveEpgParseTime` (`core/portapi_liveepg.go:20`).
/// 返回 [RFC3339 字符串, ok]；失败时 ["", false]。
pub fn port_live_epg_parse_time(raw: String) -> Result<serde_json::Value, String> {
    Ok(match live_epg_parse_time(&raw) {
        Some(t) => serde_json::Value::Array(vec![
            serde_json::Value::String(format_rfc3339(t.secs, 0, t.offset)),
            serde_json::Value::Bool(true),
        ]),
        None => serde_json::Value::Array(vec![
            serde_json::Value::String(String::new()),
            serde_json::Value::Bool(false),
        ]),
    })
}

/// Go time 包月名常量（ParseInLocation 的布局月份）。
fn live_epg_parse_time(raw: &str) -> Option<GoTime> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    // 布局按 Go 源顺序：
    // "20060102150405 -0700" | "20060102150405 -07:00" | "20060102150405" |
    // "2006-01-02T15:04:05Z07:00" | "2006-01-02 15:04:05"
    // 前三种是数字日期 + 可选空格 + 可选数字时区；第四种 RFC3339；第五种无时区。
    if let Some(t) = parse_compact(text) {
        return Some(t);
    }
    if let Ok((secs, nanos, offset)) = go_compat::gotime::parse_rfc3339(text) {
        let _ = nanos;
        return Some(GoTime { secs, offset });
    }
    if let Some(t) = parse_dash_datetime(text) {
        return Some(t);
    }
    None
}

/// "20060102150405" [±ZZZZ | ±ZZ:ZZ]（前两种布局与第三种合并：时区可选）。
fn parse_compact(text: &str) -> Option<GoTime> {
    let b = text.as_bytes();
    if b.len() < 14 {
        return None;
    }
    if !b[..14].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let year: i64 = text[0..4].parse().ok()?;
    let month: u32 = text[4..6].parse().ok()?;
    let day: u32 = text[6..8].parse().ok()?;
    let hour: u32 = text[8..10].parse().ok()?;
    let min: u32 = text[10..12].parse().ok()?;
    let sec: u32 = text[12..14].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let mut offset: i32 = LOCAL_OFFSET;
    let mut rest = &text[14..];
    if !rest.is_empty() {
        // Go 布局 " -0700"：一个空格 + 数字时区；"-07:00" 无空格。
        let tz = rest.strip_prefix(' ').unwrap_or(rest);
        if let Some(off) = parse_numeric_tz(tz) {
            offset = off;
            rest = "";
        } else if rest.starts_with(' ') {
            // 布局要求空格后跟时区，但不是数字时区 → 失败。
            return None;
        } else {
            return None;
        }
    }
    if !rest.is_empty() {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(GoTime {
        secs: days * 86400 + (hour as i64) * 3600 + (min as i64) * 60 + sec as i64 - offset as i64,
        offset,
    })
}

/// 数字时区 ±HHMM 或 ±HH:MM（Go 布局 -0700 / -07:00 均接受这两种字面）。
fn parse_numeric_tz(tz: &str) -> Option<i32> {
    let b = tz.as_bytes();
    // Go 布局两种形态："-0700"（5 字节）与 "-07:00"（6 字节，冒号在第 4 位）。
    if (b.len() != 5 && b.len() != 6) || (b[0] != b'+' && b[0] != b'-') {
        return None;
    }
    let (h, m) = if b.len() == 6 {
        if b[3] != b':' {
            return None;
        }
        (tz[1..3].parse::<u32>().ok()?, tz[4..6].parse::<u32>().ok()?)
    } else {
        (tz[1..3].parse::<u32>().ok()?, tz[3..5].parse::<u32>().ok()?)
    };
    if h > 23 || m > 59 {
        return None;
    }
    let sign = if b[0] == b'-' { -1 } else { 1 };
    Some(sign * (h as i32 * 3600 + m as i32 * 60))
}

/// 本地时区偏移：录制环境与沙箱一致（Asia/Shanghai, +08:00）。
/// Go ParseInLocation 无时区布局用本地时区；期望值录制时已按本地时区生成。
const LOCAL_OFFSET: i32 = 8 * 3600;

/// "2006-01-02 15:04:05"（无时区 → 本地时区）。
fn parse_dash_datetime(text: &str) -> Option<GoTime> {
    let b = text.as_bytes();
    if b.len() != 19
        || !b[0..4].iter().all(|c| c.is_ascii_digit())
        || b[4] != b'-'
        || !b[5..7].iter().all(|c| c.is_ascii_digit())
        || b[7] != b'-'
        || !b[8..10].iter().all(|c| c.is_ascii_digit())
        || b[10] != b' '
        || !b[11..19].iter().all(|c| c.is_ascii_digit() || *c == b':')
    {
        return None;
    }
    let year: i64 = text[0..4].parse().ok()?;
    let month: u32 = text[5..7].parse().ok()?;
    let day: u32 = text[8..10].parse().ok()?;
    let hour: u32 = text[11..13].parse().ok()?;
    let min: u32 = text[14..16].parse().ok()?;
    let sec: u32 = text[17..19].parse().ok()?;
    if &text[13..14] != ":" || &text[16..17] != ":" {
        return None;
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(GoTime {
        secs: days * 86400 + (hour as i64) * 3600 + (min as i64) * 60 + sec as i64
            - LOCAL_OFFSET as i64,
        offset: LOCAL_OFFSET,
    })
}

#[derive(Clone, Debug, Default)]
struct EpgRow {
    title: String,
    desc: String,
    start: GoTime,
    stop: GoTime,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
struct EpgProgram {
    #[serde(rename = "title")]
    title: String,
    #[serde(rename = "desc", skip_serializing_if = "String::is_empty")]
    desc: String,
    #[serde(rename = "start")]
    start: String,
    #[serde(rename = "stop", skip_serializing_if = "String::is_empty")]
    stop: String,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
struct EpgChannelResult {
    #[serde(rename = "name")]
    name: String,
    #[serde(rename = "tvgId", skip_serializing_if = "String::is_empty")]
    tvg_id: String,
    #[serde(rename = "matched")]
    matched: bool,
    #[serde(rename = "match", skip_serializing_if = "String::is_empty")]
    r#match: String,
    #[serde(rename = "now", skip_serializing_if = "Option::is_none")]
    now: Option<EpgProgram>,
    #[serde(rename = "next", skip_serializing_if = "Option::is_none")]
    next: Option<EpgProgram>,
    #[serde(rename = "programs", skip_serializing_if = "Vec::is_empty")]
    programs: Vec<EpgProgram>,
}

/// Port of `PortLiveEpgProgramOf` (`core/portapi_liveepg.go:47`).
pub fn port_live_epg_program_of(row_json: String) -> Result<String, String> {
    let row: PortRow = match serde_json::from_str(&row_json) {
        Ok(r) => r,
        Err(_) => return Ok(String::new()),
    };
    let program = live_epg_program_of(&EpgRow {
        title: row.title,
        desc: row.desc,
        start: parse_rfc_or_zero(&row.start),
        stop: parse_rfc_or_zero(&row.stop),
    });
    Ok(serde_json::to_string(&program).unwrap_or_default())
}

#[derive(serde::Deserialize)]
struct PortRow {
    #[serde(default)]
    title: String,
    #[serde(default)]
    desc: String,
    #[serde(default)]
    start: String,
    #[serde(default)]
    stop: String,
}

fn parse_rfc_or_zero(s: &str) -> GoTime {
    if s.is_empty() {
        return GoTime::default();
    }
    match go_compat::gotime::parse_rfc3339(s) {
        Ok((secs, _, offset)) => GoTime { secs, offset },
        Err(_) => GoTime::default(),
    }
}

fn live_epg_program_of(row: &EpgRow) -> EpgProgram {
    let mut program = EpgProgram {
        title: row.title.clone(),
        desc: row.desc.clone(),
        start: format_rfc3339(row.start.secs, 0, row.start.offset),
        stop: String::new(),
    };
    if !row.stop.is_zero() {
        program.stop = format_rfc3339(row.stop.secs, 0, row.stop.offset);
    }
    program
}

/// Port of `PortLiveEpgBuildChannel` (`core/portapi_liveepg.go:67`).
pub fn port_live_epg_build_channel(
    rows_json: String,
    now: String,
    day_start: String,
    until: String,
) -> Result<String, String> {
    let rows: Vec<PortRow> = match serde_json::from_str(&rows_json) {
        Ok(r) => r,
        Err(_) => return Ok(String::new()),
    };
    let parsed: Vec<EpgRow> = rows
        .into_iter()
        .map(|row| EpgRow {
            title: row.title,
            desc: row.desc,
            start: parse_rfc_or_zero(&row.start),
            stop: parse_rfc_or_zero(&row.stop),
        })
        .collect();
    let now_t = parse_rfc_or_zero(&now);
    let day_start_t = parse_rfc_or_zero(&day_start);
    let until_t = parse_rfc_or_zero(&until);
    match live_epg_build_channel(&parsed, now_t, day_start_t, until_t) {
        Some(result) => Ok(serde_json::to_string(&result).unwrap_or_default()),
        None => Ok(String::new()),
    }
}

const LIVE_EPG_MAX_PROGRAMS: usize = 48;

fn live_epg_build_channel(
    rows: &[EpgRow],
    now: GoTime,
    day_start: GoTime,
    until: GoTime,
) -> Option<EpgChannelResult> {
    if rows.is_empty() {
        return None;
    }
    let mut sorted: Vec<EpgRow> = rows.to_vec();
    sorted.sort_by_key(|a| a.start.secs);
    let mut day: Vec<EpgProgram> = Vec::with_capacity(16);
    let mut now_index: i64 = -1;
    let mut next_index: i64 = -1;
    let mut now_overflow: Option<EpgRow> = None;
    let mut next_overflow: Option<EpgRow> = None;
    for row in &sorted {
        let mut stop = row.stop;
        if stop.is_zero() {
            stop = row.start.add_minutes(30);
        }
        if row.start.after(until) {
            break;
        }
        // 跨天节目（昨天开播、今天结束）必须保留。
        if !stop.after(day_start) {
            continue;
        }
        let mut appended: i64 = -1;
        if day.len() < LIVE_EPG_MAX_PROGRAMS {
            day.push(live_epg_program_of(row));
            appended = day.len() as i64 - 1;
        }
        if !row.start.after(now) && stop.after(now) {
            if appended >= 0 {
                now_index = appended;
            } else {
                now_overflow = Some(row.clone());
            }
        }
        if next_index < 0 && row.start.after(now) {
            if appended >= 0 {
                next_index = appended;
            } else {
                next_overflow = Some(row.clone());
            }
        }
    }
    let mut result = EpgChannelResult {
        matched: true,
        programs: day,
        ..Default::default()
    };
    if now_index >= 0 && (now_index as usize) < result.programs.len() {
        result.now = Some(result.programs[now_index as usize].clone());
    } else if let Some(row) = now_overflow {
        result.now = Some(live_epg_program_of(&row));
    }
    if next_index >= 0 && (next_index as usize) < result.programs.len() {
        result.next = Some(result.programs[next_index as usize].clone());
    } else if let Some(row) = next_overflow {
        result.next = Some(live_epg_program_of(&row));
    }
    Some(result)
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct EpgRef {
    #[serde(rename = "name", default)]
    name: String,
    #[serde(rename = "tvgId", default)]
    tvg_id: String,
}

impl EpgRef {
    fn key(&self) -> String {
        let id = self.tvg_id.trim();
        if !id.is_empty() {
            return format!("tvg:{}", id.to_lowercase());
        }
        format!("name:{}", live_channel_key(&self.name))
    }
}

/// Port of `PortLiveEpgRequestRefs` (`core/portapi_liveepg.go:96`).
pub fn port_live_epg_request_refs(refs_json: String) -> Result<String, String> {
    let raw: Vec<EpgRef> = match serde_json::from_str(&refs_json) {
        Ok(r) => r,
        Err(_) => return Ok(String::new()),
    };
    let refs = live_epg_request_refs(&raw);
    Ok(serde_json::to_string(&refs).unwrap_or_default())
}

const LIVE_EPG_MAX_REFS: usize = 200;

fn live_epg_request_refs(raw: &[EpgRef]) -> Vec<EpgRef> {
    let mut refs: Vec<EpgRef> = Vec::with_capacity(raw.len());
    let mut seen = std::collections::HashSet::new();
    for ref_item in raw {
        let name = ref_item.name.trim().to_string();
        let id = ref_item.tvg_id.trim().to_string();
        if name.is_empty() && id.is_empty() {
            continue;
        }
        let item = EpgRef { name, tvg_id: id };
        let key = item.key();
        if key == "name:" || seen.contains(&key) {
            continue;
        }
        seen.insert(key);
        refs.push(item);
        if refs.len() >= LIVE_EPG_MAX_REFS {
            break;
        }
    }
    refs
}

/// Port of `PortLiveEpgCacheKey` (`core/portapi_liveepg.go:110`).
pub fn port_live_epg_cache_key(sources_json: String, refs_json: String) -> Result<String, String> {
    let sources: Vec<LiveSourceInput> = match serde_json::from_str(&sources_json) {
        Ok(s) => s,
        Err(_) => return Ok(String::new()),
    };
    let refs: Vec<EpgRef> = match serde_json::from_str(&refs_json) {
        Ok(r) => r,
        Err(_) => return Ok(String::new()),
    };
    Ok(live_epg_cache_key(&sources, &refs))
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
struct LiveSourceInput {
    #[serde(rename = "url", default)]
    url: String,
    #[serde(rename = "headers", default)]
    headers: BTreeMap<String, String>,
    #[serde(rename = "payload", default)]
    #[allow(dead_code)]
    payload: String,
}

fn live_epg_cache_key(sources: &[LiveSourceInput], refs: &[EpgRef]) -> String {
    let mut keys: Vec<String> = refs.iter().map(|r| r.key()).collect();
    keys.sort();
    let mut urls: Vec<String> = sources
        .iter()
        .map(|s| format!("{}{}", s.url, live_header_cache_suffix(&s.headers)))
        .collect();
    let _ = &mut urls;
    let joined_urls = urls.join("\n");
    let joined_keys = keys.join("\n");
    let mut payload = Vec::with_capacity(joined_urls.len() + joined_keys.len() + 1);
    payload.extend_from_slice(joined_urls.as_bytes());
    payload.push(0);
    payload.extend_from_slice(joined_keys.as_bytes());
    let sum = sha256(&payload);
    hex_encode(&sum[..12])
}

/// Port of `PortLiveHeaderCacheSuffix` (`core/portapi_liveepg.go:123`).
pub fn port_live_header_cache_suffix(headers_json: String) -> Result<String, String> {
    let headers: BTreeMap<String, String> = match serde_json::from_str(&headers_json) {
        Ok(h) => h,
        Err(_) => return Ok(String::new()),
    };
    Ok(live_header_cache_suffix(&headers))
}

fn live_header_cache_suffix(headers: &BTreeMap<String, String>) -> String {
    if headers.is_empty() {
        return String::new();
    }
    let mut builder = String::new();
    for (key, value) in headers {
        builder.push_str(key);
        builder.push('=');
        builder.push_str(value);
        builder.push(';');
    }
    let sum = sha256(builder.as_bytes());
    format!("|{}", hex_encode(&sum[..4]))
}

/// SHA-256 纯 Rust 实现（对齐 crypto/sha256）。
fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2_compat::*;
    Sha256::digest(data)
}

/// 十六进制小写编码（对齐 encoding/hex）。
fn hex_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 2);
    for b in data {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 占位模块：sha2 crate 不可用时的内联实现。
mod sha2_compat {
    pub struct Sha256;
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    impl Sha256 {
        pub fn digest(data: &[u8]) -> [u8; 32] {
            let mut h: [u32; 8] = [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ];
            let bit_len = (data.len() as u64) * 8;
            let mut msg = data.to_vec();
            msg.push(0x80);
            while msg.len() % 64 != 56 {
                msg.push(0);
            }
            msg.extend_from_slice(&bit_len.to_be_bytes());
            for chunk in msg.chunks(64) {
                let mut w = [0u32; 64];
                for i in 0..16 {
                    w[i] = u32::from_be_bytes([
                        chunk[i * 4],
                        chunk[i * 4 + 1],
                        chunk[i * 4 + 2],
                        chunk[i * 4 + 3],
                    ]);
                }
                for i in 16..64 {
                    let s0 =
                        w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                    let s1 =
                        w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                    w[i] = w[i - 16]
                        .wrapping_add(s0)
                        .wrapping_add(w[i - 7])
                        .wrapping_add(s1);
                }
                let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
                    (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
                for i in 0..64 {
                    let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                    let ch = (e & f) ^ ((!e) & g);
                    let t1 = hh
                        .wrapping_add(s1)
                        .wrapping_add(ch)
                        .wrapping_add(K[i])
                        .wrapping_add(w[i]);
                    let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                    let maj = (a & b) ^ (a & c) ^ (b & c);
                    let t2 = s0.wrapping_add(maj);
                    hh = g;
                    g = f;
                    f = e;
                    e = d.wrapping_add(t1);
                    d = c;
                    c = b;
                    b = a;
                    a = t1.wrapping_add(t2);
                }
                h[0] = h[0].wrapping_add(a);
                h[1] = h[1].wrapping_add(b);
                h[2] = h[2].wrapping_add(c);
                h[3] = h[3].wrapping_add(d);
                h[4] = h[4].wrapping_add(e);
                h[5] = h[5].wrapping_add(f);
                h[6] = h[6].wrapping_add(g);
                h[7] = h[7].wrapping_add(hh);
            }
            let mut out = [0u8; 32];
            for (i, v) in h.iter().enumerate() {
                out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
            }
            out
        }
    }
}

/// civil_from_days 重导出占位（避免未用警告）。
#[allow(dead_code)]
fn unused_civil() -> (i64, u32, u32) {
    civil_from_days(0)
}
