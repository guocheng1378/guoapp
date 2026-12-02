//! The Rust port of `core/provider_sort_metadata.go`（热度与上线日期逻辑，
//! 拆分自 hongguoHeat / hongguoOnlineDate，依赖 normalizeDate 与东八区语义）。

#![forbid(unsafe_code)]

use chrono::{Duration, FixedOffset, NaiveDate, TimeZone};
use regex::Regex;
use std::sync::OnceLock;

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

/// Go: strconv.ParseFloat + value >= 0 + !IsInf + !IsNaN。
/// Go 的 ParseFloat 接受 "1e5"、".5"、"5."、"+3"、下划线分隔（仅 0x 前缀）等；
/// 这里对齐最常见形态：可选正负号、小数/指数。NaN/Inf 字面量 Go 也能解析
/// （"NaN"、"Inf"），但随后被 IsNaN/IsInf 拒绝，因此统一返回空串。
pub fn port_hongguo_heat_score(score: String) -> Result<String, String> {
    if score.is_empty() {
        return Ok(String::new());
    }
    if !is_valid_go_float_literal(&score) {
        return Ok(String::new());
    }
    match score.parse::<f64>() {
        Ok(v) if v >= 0.0 && v.is_finite() => Ok(score),
        _ => Ok(String::new()),
    }
}

/// 近似 Go ParseFloat 的字面量判定：十进制小数与科学计数法。
/// Go 还接受 "NaN"/"Inf"/十六进制浮点，但那些最终都会被范围检查拒绝，
/// 返回空串即可，无需区分。
fn is_valid_go_float_literal(s: &str) -> bool {
    let t = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .unwrap_or(s);
    if t.is_empty() {
        return false;
    }
    let has_digit = t.chars().any(|c| c.is_ascii_digit());
    let ok_chars = t
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E' || c == '+' || c == '-');
    has_digit && ok_chars
}

/// Go: hongguoHeat 的文本回退分支，原样返回。
pub fn port_hongguo_heat_text(text: String) -> Result<String, String> {
    Ok(text)
}

/// Go: hongguoLabelDate —— 标签分支。now_offset_sec 为相对
/// 2026-01-01 00:00:00 东八区的秒数偏移。
pub fn port_hongguo_label_date(label: String, now_offset_sec: i64) -> Result<String, String> {
    let base = FixedOffset::east_opt(8 * 60 * 60)
        .expect("valid cst offset")
        .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
        .single()
        .ok_or_else(String::new)?;
    // Go 的 time.Duration 加法会静默溢出回绕，chrono 的 TimeDelta::seconds
    // 构造本身就越界 panic；先夹住偏移量：超出 ±4 年的偏移不可能命中任何标签。
    let clamped = now_offset_sec.clamp(-126_227_808_000, 126_227_808_000);
    let day = match base.checked_add_signed(Duration::seconds(clamped)) {
        Some(t) => t,
        None => return Ok(String::new()),
    };
    match label.as_str() {
        "今日上新" => return Ok(day.format("%Y-%m-%d").to_string()),
        "昨日上新" => {
            let yesterday = day - Duration::days(1);
            return Ok(yesterday.format("%Y-%m-%d").to_string());
        }
        _ => {}
    }
    if label.ends_with("上新") {
        let date = normalize_date(&label);
        if let Ok(parsed) = NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
            // Go: time.Parse 成功即返回（normalizeDate 已保证年份范围）
            let _ = parsed;
            return Ok(date);
        }
    }
    Ok(String::new())
}
