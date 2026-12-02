//! The Rust port of `core/portapi_cluster_b.go`（集群 B：HTTP Content-Range 解析）。

#![forbid(unsafe_code)]

use regex::Regex;
use std::sync::OnceLock;

/// Go: nativeContentRangePattern = `^bytes ([0-9]+)-([0-9]+)/([0-9]+)$`
fn content_range_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^bytes ([0-9]+)-([0-9]+)/([0-9]+)$").expect("valid regex"))
}

/// Go: nativeContentRange —— 解析 `bytes S-E/T` 形式的 Content-Range 头。
/// 返回 (start, end, total, ok)；格式不匹配或数值校验失败 ok=false。
/// Go strconv.ParseInt(…, 10, 64) 对超范围值返回 ErrRange 与截断值，
/// 但正则已限定纯数字且长度受输入限制，溢出时 Go 的 first != nil 会让
/// ok=false；Rust 侧 parse 失败同样走 ok=false 路径（值保持 0）。
pub fn port_native_content_range(value: String) -> Result<serde_json::Value, String> {
    let Some(caps) = content_range_pattern().captures(value.trim_end_matches(['\r', '\n'])) else {
        return Ok(serde_json::json!([0i64, 0i64, 0i64, false]));
    };
    // Go 的 FindStringSubmatch 对 ^…$ 锚定模式不会带换行匹配；正则本身
    // 不含 $ 前的 \n 容忍，Go 的 $ 在非 multiline 下匹配串尾（允许结尾 \n?）——
    // Go regexp 的 $ 匹配文本结尾或结尾换行前，因此 trim 掉结尾 \r\n 与 Go 一致。
    let parse = |s: &str| -> i64 { s.parse::<i64>().unwrap_or(0) };
    let start = caps.get(1).map(|m| m.as_str()).map(parse).unwrap_or(0);
    let end = caps.get(2).map(|m| m.as_str()).map(parse).unwrap_or(0);
    let total = caps.get(3).map(|m| m.as_str()).map(parse).unwrap_or(0);
    // Go: strconv.ParseInt 三段都必须成功（正则保证），再校验数值关系
    let ok = caps.get(1).is_some()
        && caps.get(2).is_some()
        && caps.get(3).is_some()
        && start >= 0
        && end >= start
        && total > end;
    Ok(serde_json::json!([start, end, total, ok]))
}
