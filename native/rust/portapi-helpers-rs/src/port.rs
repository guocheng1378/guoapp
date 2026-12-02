//! Rust port of `provider/helpers.go`（纯函数集群）。
//!
//! 语义对齐说明：
//! - JSON 入参按 Go `encoding/json` 解码（数字一律 float64）；
//! - 返回 JSON 的函数按 Go `json.Marshal` 序列化（map 键排序、HTML 转义、
//!   float 用 Go 的最短表示，指数格式 e+21 / e-7）；
//! - URL 语义手写对齐 Go net/url（Parse/ResolveReference/String），
//!   不用 WHATWG 的 url crate；
//! - Go panic 的输入（Truncate 负长度）返回 Err。

use md5::{Digest, Md5};
use serde_json::Value;

// ---------- Go encoding/json 对齐工具 ----------

/// Go float64 → int（amd64 语义：越界/NaN 得 i64::MIN）。
fn go_f64_to_i64(f: f64) -> i64 {
    if f.is_nan() || f >= 9_223_372_036_854_775_808.0 || f < -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    f as i64
}

/// Go json.Marshal 的 float 表示：常规用最短 'f'，极大/极小用 'e'（e+21 / e-7）。
fn go_float_json(f: f64) -> Option<String> {
    if f.is_nan() || f.is_infinite() {
        return None; // Go: UnsupportedValueError → 包装层返回 ""
    }
    let abs = f.abs();
    if abs != 0.0 && (abs < 1e-6 || abs >= 1e21) {
        // Rust {:e} → "1e21" / "1.5e-7"；Go → "1e+21" / "1.5e-7"
        let s = format!("{:e}", f);
        let (mant, exp) = s.split_once('e')?;
        let exp: i32 = exp.parse().ok()?;
        let exp_str = if exp >= 0 {
            format!("e+{}", exp)
        } else {
            format!("e-{}", -exp)
        };
        Some(format!("{}{}", mant, exp_str))
    } else {
        Some(format!("{}", f))
    }
}

/// Go json.Marshal 的字符串转义（含 HTML 转义 < > &）。
fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go json.Marshal 的 Value 序列化（map 键按字节序排序，serde_json 默认 BTreeMap 已保证）。
fn go_json(v: &Value) -> Option<String> {
    match v {
        Value::Null => Some("null".to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => go_float_json(n.as_f64()?),
        Value::String(s) => Some(go_quote(s)),
        Value::Array(items) => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(go_json(item)?);
            }
            Some(format!("[{}]", parts.join(",")))
        }
        Value::Object(map) => {
            let mut parts = Vec::with_capacity(map.len());
            for (k, val) in map {
                parts.push(format!("{}:{}", go_quote(k), go_json(val)?));
            }
            Some(format!("{{{}}}", parts.join(",")))
        }
    }
}

/// Go strings.TrimSpace。
fn go_trim(s: &str) -> &str {
    s.trim()
}

// ---------- provider/helpers.go 移植 ----------

/// NativeText：从任意 JSON 值提取文本。
fn native_text(value: &Value) -> String {
    match value {
        Value::String(s) => go_trim(s).to_string(),
        Value::Object(map) => {
            for key in ["url", "src", "cover", "image", "pic"] {
                if let Some(v) = map.get(key) {
                    let text = native_text(v);
                    if !text.is_empty() {
                        return text;
                    }
                }
            }
            String::new()
        }
        Value::Array(items) => {
            for entry in items {
                let text = native_text(entry);
                if !text.is_empty() {
                    return text;
                }
            }
            String::new()
        }
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            go_f64_to_i64(f).to_string()
        }
        _ => String::new(),
    }
}

/// ParseNumber：Atoi，失败后剥「集」「全集」再试。
fn parse_number(value: &str) -> Result<i64, String> {
    let trimmed = go_trim(value);
    if let Ok(n) = trimmed.parse::<i64>() {
        return Ok(n);
    }
    let t1 = trimmed.strip_suffix("集").unwrap_or(trimmed);
    let t2 = t1.strip_suffix("全集").unwrap_or(t1);
    let t2 = go_trim(t2);
    t2.parse::<i64>().map_err(|_| "不是数字".to_string())
}

fn find_string(node: &Value, keys: &[String]) -> String {
    for key in keys {
        if let Some(v) = node.get(key) {
            let text = native_text(v);
            if !text.is_empty() {
                return text;
            }
        }
    }
    String::new()
}

fn find_int(node: &Value, keys: &[String]) -> i64 {
    for key in keys {
        if let Some(v) = node.get(key) {
            match v {
                Value::Number(n) => {
                    return go_f64_to_i64(n.as_f64().unwrap_or(0.0));
                }
                Value::String(s) => {
                    if let Ok(n) = parse_number(s) {
                        return n;
                    }
                }
                _ => {}
            }
        }
    }
    0
}

fn find_map<'a>(node: &'a Value, keys: &[String]) -> Option<&'a Value> {
    for key in keys {
        if let Some(v) = node.get(key)
            && v.is_object()
        {
            return Some(v);
        }
    }
    None
}

fn find_list<'a>(node: &'a Value, keys: &[String]) -> Option<&'a Value> {
    for key in keys {
        if let Some(v) = node.get(key)
            && v.is_array()
        {
            return Some(v);
        }
    }
    None
}

fn map_list(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.iter().filter(|e| e.is_object()).cloned().collect(),
        _ => Vec::new(),
    }
}

fn string_list(value: &Value) -> Option<Vec<String>> {
    let items = value.as_array()?;
    let mut out = Vec::new();
    for entry in items {
        match entry {
            Value::String(s) => {
                let t = go_trim(s);
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
            Value::Object(_) => {
                let text = find_string(
                    entry,
                    &[
                        "name".to_string(),
                        "title".to_string(),
                        "class_name".to_string(),
                    ],
                );
                if !text.is_empty() {
                    out.push(text);
                }
            }
            _ => {}
        }
    }
    Some(out)
}

fn find_bool(node: &Value, keys: &[String]) -> bool {
    for key in keys {
        if let Some(v) = node.get(key) {
            match v {
                Value::Bool(b) => return *b,
                Value::String(s) => return s == "true" || s == "1",
                Value::Number(n) => {
                    return n.as_f64().map(|f| f != 0.0).unwrap_or(false);
                }
                _ => {}
            }
        }
    }
    false
}

/// Go 正则 <[^>]{1,80}> 的等价扫描替换。
fn strip_plain_tags(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // 找下一个 '>'
            if let Some(j) = text[i + 1..].find('>') {
                let gap = j; // '<' 与 '>' 之间的字符数
                if (1..=80).contains(&gap) {
                    i = i + 1 + j + 1;
                    continue;
                }
            }
        }
        let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&text[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// Go strings.NewReplacer 的单趟替换（按模式顺序，最左优先）。
fn replace_entities(text: &str) -> String {
    const PATTERNS: [(&str, &str); 6] = [
        ("&nbsp;", " "),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
    ];
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let mut matched = false;
        for (pat, rep) in PATTERNS {
            if text[i..].starts_with(pat) {
                out.push_str(rep);
                i += pat.len();
                matched = true;
                break;
            }
        }
        if !matched {
            let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            out.push_str(&text[i..i + ch_len]);
            i += ch_len;
        }
    }
    out
}

/// PlainText：去标签 + 实体替换 + 空白归一。
fn plain_text(raw: &str) -> String {
    let text = go_trim(raw);
    if !text.contains('<') {
        return text.to_string();
    }
    let stripped = strip_plain_tags(text);
    let unescaped = replace_entities(&stripped);
    unescaped.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------- Go net/url 对齐 ----------

#[derive(Debug, Clone, Default)]
struct GoUrl {
    scheme: String,
    opaque: String,
    has_user: bool,
    host: String,
    path: String, // 解码后
    raw_query: String,
    force_query: bool,
    fragment: String, // 解码后
    has_fragment: bool,
}

/// 路径/片段的 %XX 解码（'+' 不转空格）。非法转义 → Err。
fn unescape_component(s: &str) -> Result<String, ()> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let h = bytes.get(i + 1..i + 3).ok_or(())?;
            let hex = std::str::from_utf8(h).map_err(|_| ())?;
            let byte = u8::from_str_radix(hex, 16).map_err(|_| ())?;
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

fn is_unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~')
}

/// Go escape(s, encodePath)。
fn escape_path(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        if is_unreserved(b)
            || matches!(
                b,
                b'$' | b'&'
                    | b'+'
                    | b','
                    | b'/'
                    | b':'
                    | b';'
                    | b'='
                    | b'@'
                    | b'!'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Go escape(s, encodeFragment)。
fn escape_fragment(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        if is_unreserved(b)
            || matches!(
                b,
                b'$' | b'&'
                    | b'+'
                    | b','
                    | b'/'
                    | b':'
                    | b';'
                    | b'='
                    | b'?'
                    | b'@'
                    | b'!'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Go escape(s, encodeHost)。
fn escape_host(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        if is_unreserved(b)
            || matches!(
                b,
                b'!' | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'['
                    | b']'
                    | b'<'
                    | b'>'
                    | b'"'
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Go url.Parse 的宽松对齐：覆盖本单元录制用例涉及的形态。
fn parse_go_url(raw: &str) -> Result<GoUrl, ()> {
    // Go: 控制字符（<0x20 或 0x7f）直接报错
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(());
    }
    // 片段
    let (rest, fragment, has_fragment) = match raw.find('#') {
        Some(pos) => (&raw[..pos], unescape_component(&raw[pos + 1..])?, true),
        None => (raw, String::new(), false),
    };
    // 查询（ForceQuery：以 '?' 结尾且内部无其他 '?'）
    let (rest, raw_query, force_query) =
        if rest.ends_with('?') && !rest[..rest.len() - 1].contains('?') {
            (rest[..rest.len() - 1].to_string(), String::new(), true)
        } else if let Some(pos) = rest.find('?') {
            (rest[..pos].to_string(), rest[pos + 1..].to_string(), false)
        } else {
            (rest.to_string(), String::new(), false)
        };
    // scheme
    let mut scheme = String::new();
    let mut rest_str = rest.as_str();
    if rest
        .as_bytes()
        .first()
        .map(|b| b.is_ascii_alphabetic())
        .unwrap_or(false)
        && let Some(colon) = rest.find(':')
    {
        let candidate = &rest[..colon];
        if candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
        {
            scheme = candidate.to_ascii_lowercase();
            rest_str = &rest[colon + 1..];
        }
    }
    let mut url = GoUrl {
        scheme,
        force_query,
        raw_query,
        fragment,
        has_fragment,
        ..Default::default()
    };
    if let Some(after) = rest_str.strip_prefix("//") {
        // authority 形式
        let end = after.find('/').unwrap_or(after.len());
        let authority = &after[..end];
        let path_raw = &after[end..];
        let hostpart = match authority.rfind('@') {
            Some(at) => {
                url.has_user = true;
                &authority[at + 1..]
            }
            None => authority,
        };
        url.host = parse_host(hostpart)?;
        url.path = unescape_component(path_raw)?;
    } else if !url.scheme.is_empty() {
        // opaque
        url.opaque = rest_str.to_string();
    } else {
        // 纯路径
        url.path = unescape_component(rest_str)?;
    }
    Ok(url)
}

/// Go parseHost：端口校验 + IPv6 括号。
fn parse_host(hostpart: &str) -> Result<String, ()> {
    if hostpart.is_empty() {
        return Ok(String::new());
    }
    if let Some(stripped) = hostpart.strip_prefix('[') {
        let close = stripped.find(']').ok_or(())?;
        let inner = &stripped[..close];
        if inner.is_empty()
            || !inner
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return Err(());
        }
        let after = &stripped[close + 1..];
        validate_port(after)?;
        return Ok(hostpart.to_string());
    }
    match hostpart.rfind(':') {
        Some(pos) => {
            let port = &hostpart[pos..];
            validate_port(port)?;
            Ok(hostpart.to_string())
        }
        None => Ok(hostpart.to_string()),
    }
}

fn validate_port(port: &str) -> Result<(), ()> {
    let digits = port.strip_prefix(':').ok_or(())?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    Ok(())
}

impl GoUrl {
    fn hostname(&self) -> String {
        let host = &self.host;
        if let Some(stripped) = host.strip_prefix('[')
            && let Some(close) = stripped.find(']')
        {
            return stripped[..close].to_string();
        }
        match host.rfind(':') {
            Some(pos) => {
                let port = &host[pos..];
                if port.len() == 1 || port[1..].bytes().all(|b| b.is_ascii_digit()) {
                    host[..pos].to_string()
                } else {
                    host.clone()
                }
            }
            None => host.clone(),
        }
    }

    fn is_abs(&self) -> bool {
        !self.scheme.is_empty()
    }

    /// Go url.URL.String()（user 仅在 redact 场景传入 "redacted"）。
    fn to_string_with(&self, user_replacement: Option<&str>) -> String {
        let mut out = String::new();
        if !self.scheme.is_empty() {
            out.push_str(&self.scheme);
            out.push(':');
        }
        if !self.opaque.is_empty() {
            out.push_str(&self.opaque);
        } else if !self.scheme.is_empty() || !self.host.is_empty() || self.has_user {
            if !self.host.is_empty() || self.has_user {
                out.push_str("//");
            }
            if self.has_user {
                out.push_str(user_replacement.unwrap_or("redacted"));
                out.push('@');
            }
            if !self.host.is_empty() {
                out.push_str(&escape_host(&self.host));
            }
            let p = escape_path(&self.path);
            if !p.is_empty() && !p.starts_with('/') && !self.host.is_empty() {
                out.push('/');
            }
            out.push_str(&p);
        } else {
            out.push_str(&escape_path(&self.path));
        }
        if self.force_query || !self.raw_query.is_empty() {
            out.push('?');
            out.push_str(&self.raw_query);
        }
        if self.has_fragment && !self.fragment.is_empty() {
            out.push('#');
            out.push_str(&escape_fragment(&self.fragment));
        }
        out
    }
}

/// Go resolvePath（对转义路径操作）+ RFC 3986 去点段。
fn resolve_path(base_esc: &str, ref_esc: &str) -> String {
    let full: String = if ref_esc.is_empty() {
        base_esc.to_string()
    } else if !ref_esc.starts_with('/') {
        let i = base_esc.rfind('/').map(|p| p + 1).unwrap_or(0);
        format!("{}{}", &base_esc[..i], ref_esc)
    } else {
        ref_esc.to_string()
    };
    if full.is_empty() {
        return String::new();
    }
    remove_dot_segments(&full)
}

/// RFC 3986 5.2.4 remove_dot_segments（保留结尾斜杠）。
fn remove_dot_segments(path: &str) -> String {
    let mut output: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "." => continue,
            ".." => {
                output.pop();
            }
            s => output.push(s),
        }
    }
    let mut joined = output.join("/");
    if (path.ends_with('/') || path.ends_with("/.") || path.ends_with("/.."))
        && !joined.ends_with('/')
    {
        joined.push('/');
    }
    if path.starts_with('/') && !joined.starts_with('/') {
        joined.insert(0, '/');
    }
    joined
}

/// Go url.URL.ResolveReference（按 go1.27 net/url 源码逐行对齐）。
fn resolve_reference(base: &GoUrl, r: &GoUrl) -> GoUrl {
    let mut out = r.clone();
    if r.scheme.is_empty() {
        out.scheme = base.scheme.clone();
    }
    if !r.scheme.is_empty() || !r.host.is_empty() || r.has_user {
        // absoluteURI / net_path：路径取 ref 并去点段（setPath：解码回 Path）
        out.path = unescape_component(&resolve_path(&escape_path(&r.path), "")).unwrap_or_default();
        return out;
    }
    if !r.opaque.is_empty() {
        out.has_user = false;
        out.host = String::new();
        out.path = String::new();
        return out;
    }
    if r.path.is_empty() && !r.force_query && r.raw_query.is_empty() {
        // same-document：查询取 base；片段 ref 为空时也继承 base（不提前返回）
        out.raw_query = base.raw_query.clone();
        if r.fragment.is_empty() {
            out.fragment = base.fragment.clone();
            out.has_fragment = base.has_fragment;
        }
    }
    if r.path.is_empty() && !base.opaque.is_empty() {
        out.opaque = base.opaque.clone();
        out.has_user = false;
        out.host = String::new();
        out.path = String::new();
        return out;
    }
    // abs_path / rel_path：继承 base 的 host 与 user
    out.host = base.host.clone();
    out.has_user = base.has_user;
    out.path = unescape_component(&resolve_path(
        &escape_path(&base.path),
        &escape_path(&r.path),
    ))
    .unwrap_or_default();
    out
}

fn valid_cover_url(u: &GoUrl) -> bool {
    (u.scheme == "https" || u.scheme == "http") && !u.hostname().is_empty() && !u.has_user
}

/// Go 正则 (?i)(?:https?|socks5h?)://[^\s"'<>]+ 的等价扫描。
fn find_public_urls(s: &str) -> Vec<(usize, usize)> {
    let bytes = s.as_bytes();
    let prefixes = ["http://", "https://", "socks5://", "socks5h://"];
    let mut matches = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let mut matched = false;
        for p in prefixes {
            let p_bytes = p.as_bytes();
            if i + p_bytes.len() <= bytes.len()
                && bytes[i..i + p_bytes.len()].eq_ignore_ascii_case(p_bytes)
            {
                let mut end = i + p_bytes.len();
                while end < bytes.len() {
                    let b = bytes[end];
                    if matches!(
                        b,
                        b'\t' | b'\n' | b'\x0c' | b'\r' | b' ' | b'"' | b'\'' | b'<' | b'>'
                    ) {
                        break;
                    }
                    end += 1;
                }
                matches.push((i, end));
                i = end;
                matched = true;
                break;
            }
        }
        if !matched {
            i += 1;
        }
    }
    matches
}

/// RedactErrorString：把匹配到的 URL 中的用户信息/查询/片段打码。
pub fn redact_error_string(s: &str) -> String {
    let mut out = String::new();
    let mut pos = 0;
    for (start, end) in find_public_urls(s) {
        out.push_str(&s[pos..start]);
        let raw = &s[start..end];
        out.push_str(&redact_one(raw));
        pos = end;
    }
    out.push_str(&s[pos..]);
    out
}

fn redact_one(raw: &str) -> String {
    match parse_go_url(raw) {
        Err(()) => "[无效 URL 已隐藏]".to_string(),
        Ok(mut u) => {
            if u.host.is_empty() {
                return raw.to_string();
            }
            if !u.raw_query.is_empty() {
                u.raw_query = "[redacted]".to_string();
            }
            if !u.fragment.is_empty() {
                u.fragment = "redacted".to_string();
            }
            u.to_string_with(Some("redacted"))
        }
    }
}

/// CoverAddress：从任意 JSON 值解析封面地址。
fn cover_address(value: &Value, page_url: &str) -> String {
    match value {
        Value::Array(items) => {
            for item in items {
                let address = cover_address(item, page_url);
                if !address.is_empty() {
                    return address;
                }
            }
            String::new()
        }
        Value::Object(map) => {
            for key in ["url", "contentUrl", "thumbnailUrl"] {
                if let Some(v) = map.get(key) {
                    let address = cover_address(v, page_url);
                    if !address.is_empty() {
                        return address;
                    }
                }
            }
            String::new()
        }
        Value::String(item) => {
            let trimmed = go_trim(item);
            if trimmed.is_empty() {
                return String::new();
            }
            let address = match parse_go_url(trimmed) {
                Ok(a) => a,
                Err(()) => return String::new(),
            };
            let address = match parse_go_url(page_url) {
                Ok(base) if base.is_abs() => resolve_reference(&base, &address),
                _ => address,
            };
            if valid_cover_url(&address) {
                address.to_string_with(None)
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

// ---------- rust-anything 导出入口 ----------

pub fn port_native_text(value_json: String) -> Result<String, String> {
    let value: Value = match serde_json::from_str(&value_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    Ok(native_text(&value))
}

pub fn port_first_non_empty(values: Vec<String>) -> Result<String, String> {
    for v in &values {
        let t = go_trim(v);
        if !t.is_empty() {
            return Ok(t.to_string());
        }
    }
    Ok(String::new())
}

pub fn port_truncate(s: String, n: i64) -> Result<String, String> {
    let t = go_trim(&s);
    let runes: Vec<char> = t.chars().collect();
    if runes.len() as i64 <= n {
        return Ok(t.to_string());
    }
    if n < 0 {
        // Go: r[:n] panic → Err
        return Err(format!("runtime error: slice bounds out of range [:{}]", n));
    }
    Ok(runes[..n as usize].iter().collect::<String>() + "...")
}

pub fn port_redact_error_string(s: String) -> Result<String, String> {
    Ok(redact_error_string(&s))
}

pub fn port_find_string(node_json: String, keys: Vec<String>) -> Result<String, String> {
    let node: Value = match serde_json::from_str(&node_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    Ok(find_string(&node, &keys))
}

pub fn port_find_int(node_json: String, keys: Vec<String>) -> Result<i64, String> {
    let node: Value = match serde_json::from_str(&node_json) {
        Ok(v) => v,
        Err(_) => return Ok(0),
    };
    Ok(find_int(&node, &keys))
}

pub fn port_parse_number(value: String) -> Result<i64, String> {
    parse_number(&value)
}

pub fn port_find_map(node_json: String, keys: Vec<String>) -> Result<String, String> {
    let node: Value = match serde_json::from_str(&node_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    match find_map(&node, &keys) {
        Some(found) => match go_json(found) {
            Some(s) => Ok(s),
            None => Ok(String::new()),
        },
        None => Ok(String::new()),
    }
}

pub fn port_find_list(node_json: String, keys: Vec<String>) -> Result<String, String> {
    let node: Value = match serde_json::from_str(&node_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    match find_list(&node, &keys) {
        Some(found) => match go_json(found) {
            Some(s) => Ok(s),
            None => Ok(String::new()),
        },
        None => Ok(String::new()),
    }
}

pub fn port_map_list(value_json: String) -> Result<String, String> {
    let value: Value = match serde_json::from_str(&value_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    if !value.is_array() {
        // Go: MapList(非数组) → nil → ""
        return Ok(String::new());
    }
    // Go: 数组输入返回非 nil 空切片 → 空数组也序列化为 "[]"
    let rows = map_list(&value);
    match go_json(&Value::Array(rows)) {
        Some(s) => Ok(s),
        None => Ok(String::new()),
    }
}

pub fn port_string_list(value_json: String) -> Result<Option<Vec<String>>, String> {
    let value: Value = match serde_json::from_str(&value_json) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    Ok(string_list(&value))
}

pub fn port_cover_address(value_json: String, page_url: String) -> Result<String, String> {
    let value: Value = match serde_json::from_str(&value_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    Ok(cover_address(&value, &page_url))
}

pub fn port_cover(base: String, node_json: String, keys: Vec<String>) -> Result<String, String> {
    let node: Value = match serde_json::from_str(&node_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    for key in &keys {
        if let Some(v) = node.get(key) {
            let address = cover_address(v, &base);
            if !address.is_empty() {
                return Ok(address);
            }
        }
    }
    Ok(String::new())
}

pub fn port_release_status(raw: String, total: i64, current: i64) -> Result<String, String> {
    let r = go_trim(&raw).to_lowercase();
    match r.as_str() {
        "over" | "finished" | "completed" | "2" | "已完结" | "完结" => {
            return Ok("finished".to_string());
        }
        "ongoing" | "serializing" | "1" | "连载中" | "更新中" => {
            return Ok("ongoing".to_string());
        }
        _ => {}
    }
    if total > 0 && current >= total {
        return Ok("finished".to_string());
    }
    if current > 0 {
        return Ok("ongoing".to_string());
    }
    Ok(String::new())
}

pub fn port_plain_text(raw: String) -> Result<String, String> {
    Ok(plain_text(&raw))
}

pub fn port_drama_id(source: String, source_id: String) -> Result<String, String> {
    Ok(format!("{}:{}", source, go_trim(&source_id)))
}

pub fn port_chapter_id(
    source: String,
    source_id: String,
    chapter_key: String,
) -> Result<String, String> {
    Ok(format!(
        "{}:{}:{}",
        source,
        go_trim(&source_id),
        go_trim(&chapter_key)
    ))
}

pub fn port_find_bool(node_json: String, keys: Vec<String>) -> Result<bool, String> {
    let node: Value = match serde_json::from_str(&node_json) {
        Ok(v) => v,
        Err(_) => return Ok(false),
    };
    Ok(find_bool(&node, &keys))
}

pub fn port_md5(value: String) -> Result<String, String> {
    let mut hasher = Md5::new();
    hasher.update(value.as_bytes());
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{:02x}", b)).collect())
}

pub fn port_views_text(count: i64) -> Result<String, String> {
    if count <= 0 {
        return Ok(String::new());
    }
    if count >= 10000 {
        return Ok(format!("{:.1}万次播放", count as f64 / 10000.0));
    }
    Ok(format!("{}次播放", count))
}

pub fn port_is_numeric_id(value: String) -> Result<bool, String> {
    let t = go_trim(&value);
    let bytes = t.as_bytes();
    if bytes.is_empty() || bytes.len() > 18 {
        return Ok(false);
    }
    if !bytes[0].is_ascii_digit() || bytes[0] == b'0' {
        return Ok(false);
    }
    Ok(bytes[1..].iter().all(|b| b.is_ascii_digit()))
}

pub fn port_looks_like_media(address: String) -> Result<bool, String> {
    let lower = address.to_lowercase();
    Ok(lower.contains(".m3u8") || lower.contains(".mp4") || lower.contains(".flv"))
}

pub fn port_http_media_url(raw: String) -> Result<bool, String> {
    let t = go_trim(&raw);
    match parse_go_url(t) {
        Ok(u) => Ok((u.scheme == "http" || u.scheme == "https")
            && !u.hostname().is_empty()
            && !u.has_user),
        Err(()) => Ok(false),
    }
}
