//! The Rust port of `core/portapi_sort.go`（含依赖 normalizeDate 与 reDateText）。

#![forbid(unsafe_code)]

use chrono::{DateTime, Datelike, FixedOffset};
use regex::Regex;
use std::sync::OnceLock;

fn cst() -> FixedOffset {
    FixedOffset::east_opt(8 * 60 * 60).expect("valid cst offset")
}

/// Go: reDateText = `\d{4}-\d{1,2}-\d{1,2}`
fn re_date_text() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\d{4}-\d{1,2}-\d{1,2}").expect("valid regex"))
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

/// Go 的 RFC3339 解析允许小写 t/z；chrono 只认大写，先归一化再交给 chrono。
fn parse_rfc3339_nano(value: &str) -> Option<DateTime<FixedOffset>> {
    let mut out = value.to_string();
    if out.len() > 10 && out.as_bytes()[10] == b't' {
        out.replace_range(10..11, "T");
    }
    if out.ends_with('z') {
        let len = out.len();
        out.replace_range(len - 1..len, "Z");
    }
    DateTime::parse_from_rfc3339(&out).ok()
}

/// Go: providerReleaseDate —— 优先按 RFC3339 解析并转东八区，再走
/// normalizeDate 兜底，最后校验年份范围。
pub fn port_provider_release_date(value: String) -> Result<String, String> {
    let mut value = value.trim().to_string();
    if let Some(stamp) = parse_rfc3339_nano(&value) {
        value = stamp.with_timezone(&cst()).format("%Y-%m-%d").to_string();
    }
    let date = normalize_date(&value);
    match chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
        Ok(d) if (2000..=2100).contains(&d.year()) => Ok(date),
        _ => Ok(String::new()),
    }
}

/// Go: providerTimestampDate —— 秒/毫秒时间戳转东八区日期，年份越界返回空。
pub fn port_provider_timestamp_date(value: String) -> Result<String, String> {
    let Ok(mut stamp) = value.trim().parse::<i64>() else {
        return Ok(String::new());
    };
    if stamp <= 0 {
        return Ok(String::new());
    }
    if stamp > 100_000_000_000 {
        stamp /= 1000;
    }
    let Some(date) = DateTime::from_timestamp(stamp, 0) else {
        return Ok(String::new());
    };
    let date = date.with_timezone(&cst());
    if (2000..=2100).contains(&date.year()) {
        Ok(date.format("%Y-%m-%d").to_string())
    } else {
        Ok(String::new())
    }
}
