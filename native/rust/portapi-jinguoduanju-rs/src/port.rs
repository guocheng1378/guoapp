//! The Rust port of `core/provider_jinguoduanju_client.go`（禁果短剧客户端纯函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核实）：
//! - jinguoDuanjuContentSite：url.Parse（go-compat stdlib::url_parse）后要求
//!   scheme==https、无 userinfo、无 RawQuery、无 Fragment、Hostname 非空；
//!   EscapedPath 去掉首尾 '/' 后必须为空；host 经 strings.ToLower（Go 简单
//!   rune 映射）后命中白名单才返回 "https://"+host。注意 Go url.Parse 不改
//!   host 大小写，白名单比较与输出都基于小写化结果。
//! - jinguoDuanjuOrigin：url.Parse 后 scheme 与 Host 均非空才拼
//!   scheme://Host——Host 保留原大小写（Go 实测 "https://JGDJ.app/api" →
//!   "https://JGDJ.app"），含端口。
//! - jinguoDuanjuErrorMessage：json.Unmarshal（无 UseNumber → 数字变
//!   float64）到 map[string]any；顶层语法错误 / 非对象 / null（无操作得
//!   nil map）→ ""；mapString 依次找 message/msg/tip，string 去空白非空、
//!   bool 转 "true"/"false"、float64 走 int64 往返比较（NaN/Inf 按 amd64
//!   语义转 i64::MIN，比较失败落 FormatFloat('f',-1)）；消息为空、rune 数
//!   超 180 或含 \r\n → ""。
//! - 共享层 gomap::map_string 的数字分支是 UseNumber 字面量语义，与本单元
//!   的 float64 语义不同，故 crate 内自带 map_string_f64，不改共享层。

#![forbid(unsafe_code)]

use go_compat::gomap::obj_get;
use go_compat::json::{Kind, Node, parse};
use go_compat::stdlib::{GoUrl, go_f64_to_i64, url_parse};

/// Go: jinguoDuanjuContentHosts —— 内容站白名单。
const CONTENT_HOSTS: [&str; 5] = [
    "jinguoduanju.app",
    "www.jinguoduanju.app",
    "play.jinguoduanju.app",
    "jgdj.app",
    "www.jgdj.app",
];

/// Port of `PortJinguoDuanjuContentSite` (`core/portapi_jinguoduanju.go:6`).
pub fn port_jinguo_duanju_content_site(raw: String) -> Result<String, String> {
    Ok(jinguo_duanju_content_site(&raw))
}

/// Port of `PortJinguoDuanjuOrigin` (`core/portapi_jinguoduanju.go:11`).
pub fn port_jinguo_duanju_origin(api_base: String) -> Result<String, String> {
    Ok(jinguo_duanju_origin(&api_base))
}

/// Port of `PortJinguoDuanjuErrorMessage` (`core/portapi_jinguoduanju.go:16`).
pub fn port_jinguo_duanju_error_message(data: String) -> Result<String, String> {
    Ok(jinguo_duanju_error_message(data.as_bytes()))
}

/// Go: jinguoDuanjuContentSite —— 白名单内容站地址规范化。
fn jinguo_duanju_content_site(raw: &str) -> String {
    let u = match url_parse(raw.trim()) {
        Ok(u) => u,
        Err(()) => return String::new(),
    };
    if u.scheme != "https"
        || u.user.is_some()
        || !u.raw_query.is_empty()
        || !u.fragment.is_empty()
        || url_hostname(&u).is_empty()
    {
        return String::new();
    }
    // strings.Trim(EscapedPath, "/")：去首尾 '/' 后必须为空（仅根路径）。
    if !trim_char(&u.escaped_path(), b'/').is_empty() {
        return String::new();
    }
    let host = go_to_lower(&url_hostname(&u));
    for known in CONTENT_HOSTS {
        if host == *known {
            return format!("https://{host}");
        }
    }
    String::new()
}

/// Go: jinguoDuanjuOrigin —— 从接口地址取协议源头（Host 保留原大小写）。
fn jinguo_duanju_origin(api_base: &str) -> String {
    match url_parse(api_base) {
        Ok(u) if !u.scheme.is_empty() && !u.host.is_empty() => {
            format!("{}://{}", u.scheme, String::from_utf8_lossy(&u.host))
        }
        _ => String::new(),
    }
}

/// Go: jinguoDuanjuErrorMessage —— 从响应体提取单行短错误消息。
fn jinguo_duanju_error_message(data: &[u8]) -> String {
    // json.Unmarshal(data, &row)：语法错误 / 顶层非对象 → ""；null 无操作
    // 得 nil map → mapString 返回 ""。数字按 float64 解码，越界（±Inf）
    // 整体报错（maccmsapi 单元先例：1e400 在 Unmarshal 到 any 时整体失败）。
    let node = match parse(data) {
        Ok(n) => n,
        Err(_) => return String::new(),
    };
    if node.kind != Kind::Object || has_infinite_number(&node) {
        return String::new();
    }
    let message = map_string_f64(Some(&node), &["message", "msg", "tip"]);
    if message.is_empty()
        || message.chars().count() > 180
        || message.contains('\r')
        || message.contains('\n')
    {
        return String::new();
    }
    message
}

/// Go json.Unmarshal 到 any：任何位置的数字越界为 ±Inf 都使整体解码失败。
fn has_infinite_number(node: &Node) -> bool {
    if node.kind == Kind::Number && node.num.is_infinite() {
        return true;
    }
    if node.kind == Kind::Array {
        return node.arr.iter().any(has_infinite_number);
    }
    if node.kind == Kind::Object {
        return node.obj.iter().any(|(_, v)| has_infinite_number(v));
    }
    false
}

/// Go: mapString（float64 方言）—— 依次找第一个非空值：string 去空白非空
/// 返回；bool 转 "true"/"false"；float64 走 int64 往返比较后 FormatInt 或
/// FormatFloat('f',-1)；其余跳过。
fn map_string_f64(m: Option<&Node>, keys: &[&str]) -> String {
    let Some(node) = m else {
        return String::new();
    };
    if node.kind != Kind::Object {
        return String::new();
    }
    for key in keys {
        let Some(v) = obj_get(node, key) else {
            continue;
        };
        match v.kind {
            Kind::String => {
                let text = v.str_val.trim();
                if !text.is_empty() {
                    return text.to_string();
                }
            }
            Kind::Bool => {
                return if v.bool_val { "true" } else { "false" }.to_string();
            }
            Kind::Number => {
                let x = v.num;
                // Go: x == float64(int64(x)) —— int64 转换按 amd64 语义
                // （NaN/Inf/越界 → i64::MIN），比较失败落 FormatFloat。
                let as_i64 = go_f64_to_i64(x);
                if x == as_i64 as f64 {
                    return as_i64.to_string();
                }
                return format_float_f(x);
            }
            _ => {}
        }
    }
    String::new()
}

/// Go strconv.FormatFloat(f, 'f', -1, 64)：最短往返定点表示。
fn format_float_f(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f == f64::INFINITY {
        return "+Inf".to_string();
    }
    if f == f64::NEG_INFINITY {
        return "-Inf".to_string();
    }
    format!("{f}")
}

/// Go strings.ToLower：逐 rune 简单映射（İ→i 单字符，取展开首字符）。
fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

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

/// Go: URL.Hostname 的实现（splitHostPort）—— 最后一个合法端口冒号前截断，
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

/// Go strings.Trim(s, cutset)（cutset 为单字节 '/'）：去首尾该字节。
fn trim_char(s: &[u8], c: u8) -> &[u8] {
    let mut start = 0;
    let mut end = s.len();
    while start < end && s[start] == c {
        start += 1;
    }
    while end > start && s[end - 1] == c {
        end -= 1;
    }
    &s[start..end]
}
