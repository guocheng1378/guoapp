//! The Rust port of `core/provider_beabox.go`（笔盒 beabox.cc API 站源纯函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核对）：
//! - 包装层按 UseNumber 解码（对齐 beaboxDecrypt 解密路径）：数字一律保留字面量
//!   （json.Number 语义）；明文结构路径的 float64 差异仅出现在非整数/超大数值；
//! - beaboxDecrypt：hex 解码（Go hex.DecodeString 奇数长/非法字符报错）→
//!   AES-128-CBC 解密（go-compat gocrypto，FIPS-197 C.1 向量验证）→
//!   PKCS 式填充剥离（padding>0 且 <=16 才剥）→ Decoder.Decode 语义
//!   （parse_first：只取首个值，尾随数据不报错）；
//! - json.Number 序列化输出字面量（Go json.Marshal(json.Number) 语义），
//!   不走 marshal_any 的 float 重排；map 键去重后按字节序排序；
//! - beaboxPlayURL：优先键确定性命中后返回；其余键 Go map 随机序、
//!   Rust 按键字典序（多键同时有效时 Go 本身不确定）；
//! - normalizeProviderMediaURL / resolveProviderURL 双重 Unescape+Trim 按源码
//!   逐行移植；strconv.Unquote 转义族自写（\xHH/\NNN/\uNNNN/\UNNNNNNNN）；
//! - OnlineDate：time.Unix(sec,0).Format("2006-01-02") 按本地时区（沙箱 UTC+8）。

#![forbid(unsafe_code)]

use go_compat::gocrypto::aes128_cbc_decrypt;
use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::gotime::civil_from_days;
use go_compat::json::{Kind, Node, go_quote, parse_first};
use go_compat::stdlib::{GoUrl, unescape_html, url_parse};
use std::collections::BTreeMap;

// ---------- 基础辅助 ----------

const GATEWAY_URL: &str = "https://beabox.cc";
// bridge 生成对齐常量（beabox 纯函数未直接使用，保留对齐语义）。
#[allow(dead_code)]
const PAGE_SIZE: i64 = 20;
/// 沙箱本地时区偏移（UTC+8），time.Unix(...).Format 按本地时区取日期。
const LOCAL_OFFSET: i64 = 8 * 3600;
/// beaboxResponseKey：前端 bundle 硬编码的 AES-128 密钥。
const RESPONSE_KEY: [u8; 16] = [
    0xf6, 0x32, 0x2f, 0xa1, 0xc0, 0x64, 0x37, 0x0e, 0xa4, 0x0c, 0x8c, 0xdc, 0x20, 0x64, 0x9f, 0x8e,
];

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

/// Go: provider.DramaID / ChapterID。
fn drama_id(source: &str, source_id: &str) -> String {
    format!("{}:{}", source, go_trim(source_id))
}

#[allow(dead_code)]
fn chapter_id(source: &str, source_id: &str, chapter_key: &str) -> String {
    format!("{}:{}:{}", source, go_trim(source_id), go_trim(chapter_key))
}

/// Go: rawEpisode —— n<=0 归 1 的整数字面量 RawMessage（beabox 未直接使用，保留对齐语义）。
#[allow(dead_code)]
fn raw_episode(n: i64) -> String {
    if n <= 0 {
        return "1".to_string();
    }
    n.to_string()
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

// ---------- JSON 值辅助（UseNumber 语义：数字保留字面量） ----------

fn node_str(node: &Node) -> Option<&str> {
    if node.kind == Kind::String {
        Some(&node.str_val)
    } else {
        None
    }
}

fn obj_get<'a>(obj: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Go: mapString —— 依次取键；string（TrimSpace 非空）/bool/float64/int/json.Number。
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

/// Go: firstPresent —— 首个存在且非 nil 且 nativeText 非空的值。
fn first_present<'a>(values: &'a [(String, Node)], keys: &[&str]) -> Option<&'a Node> {
    for key in keys {
        if let Some(v) = obj_get(values, key)
            && v.kind != Kind::Null
            && !native_text(v).is_empty()
        {
            return Some(v);
        }
    }
    None
}

/// Go: webProviderInteger —— Atoi(nativeText(value))，0<=n<=maximum 才 ok。
fn web_provider_integer(value: &Node, maximum: i64) -> (i64, bool) {
    let text = native_text(value);
    match text.parse::<i64>() {
        Ok(n) => (n, n >= 0 && n <= maximum),
        Err(_) => (0, false),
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
                address = go_compat::stdlib::resolve_reference(&base, &address);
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

/// Go strconv.Unquote 的双引号字符串分支（转义族自写；失败返回 None）。
fn go_unquote(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'"' || bytes[bytes.len() - 1] != b'"' {
        return None;
    }
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 1;
    while i < bytes.len() - 1 {
        let c = bytes[i];
        if c >= 0x80 {
            // 多字节字符原样通过（Go Unquote 允许非 ASCII 字面字符）
            let (ch, n) = go_decode_rune(bytes, i);
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            i += n;
            continue;
        }
        match c {
            b'"' => return None, // 未转义的内部引号
            b'\n' => return None,
            b'\\' => {
                i += 1;
                if i >= bytes.len() - 1 {
                    return None;
                }
                let e = bytes[i];
                i += 1;
                match e {
                    b'a' => out.push(0x07),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0C),
                    b'n' => out.push(0x0A),
                    b'r' => out.push(0x0D),
                    b't' => out.push(0x09),
                    b'v' => out.push(0x0B),
                    b'\\' => out.push(b'\\'),
                    b'\'' => out.push(b'\''),
                    b'"' => out.push(b'"'),
                    b'x' => {
                        if i + 2 > bytes.len() - 1 {
                            return None;
                        }
                        let h = hex_val(bytes[i]).ok()?;
                        let l = hex_val(bytes[i + 1]).ok()?;
                        out.push((h << 4) | l);
                        i += 2;
                    }
                    b'u' => {
                        if i + 4 > bytes.len() - 1 {
                            return None;
                        }
                        let mut r = 0u32;
                        for k in 0..4 {
                            r = (r << 4) | hex_val(bytes[i + k]).ok()? as u32;
                        }
                        let ch = char::from_u32(r)?;
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        i += 4;
                    }
                    b'U' => {
                        if i + 8 > bytes.len() - 1 {
                            return None;
                        }
                        let mut r = 0u32;
                        for k in 0..8 {
                            r = (r << 4) | hex_val(bytes[i + k]).ok()? as u32;
                        }
                        let ch = char::from_u32(r)?;
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        i += 8;
                    }
                    b'0'..=b'7' => {
                        // Go：\nnn 恰好 3 位八进制
                        if i + 3 > bytes.len() - 1 {
                            return None;
                        }
                        let mut r = 0u32;
                        for k in 0..3 {
                            let d = bytes[i + k];
                            if !(b'0'..=b'7').contains(&d) {
                                return None;
                            }
                            r = (r << 3) | (d - b'0') as u32;
                        }
                        if r > 255 {
                            return None;
                        }
                        out.push(r as u8);
                        i += 3;
                    }
                    _ => return None,
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
        if i > bytes.len() {
            return None;
        }
    }
    Some(go_lossy(&out))
}

fn hex_val(c: u8) -> Result<u8, ()> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(()),
    }
}

/// Go: resolveProviderURL —— 相对地址解析，http 一律升 https。
fn resolve_provider_url(base_url: &str, reference: &str) -> String {
    let reference = go_trim(&unescape_html(reference)).to_string();
    if reference.is_empty() {
        return String::new();
    }
    let reference = reference.replace("\\/", "/");
    if reference.starts_with("//") {
        return format!("https:{}", reference);
    }
    let Ok(u) = url_parse(&reference) else {
        return reference;
    };
    if u.is_abs() {
        let mut u = u;
        if u.scheme == "http" {
            u.scheme = "https".to_string();
        }
        return u.to_url_string();
    }
    let Ok(base) = url_parse(base_url) else {
        return reference;
    };
    let mut resolved = go_compat::stdlib::resolve_reference(&base, &u);
    if resolved.scheme == "http" {
        resolved.scheme = "https".to_string();
    }
    resolved.to_url_string()
}

/// Go: normalizeProviderMediaURL —— 清洗后解析，仅认 .m3u8/.mp4。
fn normalize_provider_media_url(page_url: &str, raw: &str) -> String {
    let mut raw = go_trim(&unescape_html(raw)).to_string();
    raw = raw
        .trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n' | '"' | '\''))
        .to_string();
    if raw.is_empty() {
        return String::new();
    }
    // Go: strconv.Unquote("\"" + ReplaceAll(raw, "\"", "\\\"") + "\"")
    let quoted = format!("\"{}\"", raw.replace('"', "\\\""));
    if let Some(unquoted) = go_unquote(&quoted) {
        raw = unquoted;
    }
    let raw = raw.replace("\\/", "/");
    let resolved = resolve_provider_url(page_url, &raw);
    let lowered = go_to_lower(&resolved);
    if !lowered.contains(".m3u8") && !lowered.contains(".mp4") {
        return String::new();
    }
    resolved
}

// ---------- base64（Go decodeQuantum 语义，自第 27 单元复制） ----------

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Go base64 解码：Std（带 padding）与 RawStd（无 padding）；\r\n 全程跳过。
fn b64_decode(s: &str, raw: bool) -> Result<Vec<u8>, ()> {
    let chars: Vec<u8> = s.bytes().filter(|&b| b != b'\r' && b != b'\n').collect();
    let n = chars.len();
    let mut out = Vec::with_capacity(n / 4 * 3 + 3);
    let mut i = 0usize;
    while i < n {
        let rem = n - i;
        if rem >= 4 {
            let q = &chars[i..i + 4];
            let eq = q.iter().position(|&c| c == b'=');
            match eq {
                None => {
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    let v2 = b64_val(q[2]).ok_or(())?;
                    let v3 = b64_val(q[3]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                    out.push((v2 << 6) | v3);
                    i += 4;
                }
                Some(2) => {
                    if raw || q[3] != b'=' || i + 4 != n {
                        return Err(());
                    }
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    i += 4;
                }
                Some(3) => {
                    if raw || i + 4 != n {
                        return Err(());
                    }
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    let v2 = b64_val(q[2]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                    i += 4;
                }
                Some(_) => return Err(()),
            }
        } else {
            if !raw {
                return Err(());
            }
            match rem {
                1 => return Err(()),
                2 => {
                    let v0 = b64_val(chars[i]).ok_or(())?;
                    let v1 = b64_val(chars[i + 1]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                }
                3 => {
                    let v0 = b64_val(chars[i]).ok_or(())?;
                    let v1 = b64_val(chars[i + 1]).ok_or(())?;
                    let v2 = b64_val(chars[i + 2]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                }
                _ => unreachable!(),
            }
            i = n;
        }
    }
    Ok(out)
}

/// Go hex.DecodeString：奇数长度或非法字符报错（返回 Err 对齐）。
fn hex_decode_go(s: &[u8]) -> Result<Vec<u8>, ()> {
    if !s.len().is_multiple_of(2) {
        return Err(());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let mut i = 0;
    while i < s.len() {
        let a = hex_val(s[i])?;
        let b = hex_val(s[i + 1])?;
        out.push((a << 4) | b);
        i += 2;
    }
    Ok(out)
}

// ---------- 纯函数移植 ----------

/// Go: beaboxXorDecode —— base64 解码 → XOR → JSON 域名列表校验。
fn beabox_xor_decode(encoded: &str, key: &str) -> Result<Vec<String>, String> {
    let raw = match b64_decode(encoded, false) {
        Ok(r) => r,
        Err(_) => match b64_decode(go_trim_right(encoded, "="), true) {
            Ok(r) => r,
            Err(_) => return Err("笔盒域名网关解码失败".to_string()),
        },
    };
    if key.is_empty() {
        return Err("笔盒域名网关缺少密钥".to_string());
    }
    let key_bytes = key.as_bytes();
    let out: Vec<u8> = raw
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ key_bytes[i % key_bytes.len()])
        .collect();
    let Ok(decoded) = parse_first(&out) else {
        return Err("笔盒域名网关格式无效".to_string());
    };
    if decoded.kind != Kind::Array {
        return Err("笔盒域名网关格式无效".to_string());
    }
    let domains: Vec<String> = decoded
        .arr
        .iter()
        .map(|n| node_str(n).map(|s| s.to_string()))
        .collect::<Option<Vec<_>>>()
        .ok_or("笔盒域名网关格式无效")?;
    if domains.is_empty() || domains.len() > 200 {
        return Err("笔盒域名网关格式无效".to_string());
    }
    let mut valid: Vec<String> = Vec::with_capacity(domains.len());
    for domain in &domains {
        let domain = go_to_lower(go_trim(domain));
        if domain.is_empty()
            || domain.len() > 200
            || domain
                .bytes()
                .any(|b| matches!(b, b'/' | b'\\' | b' ' | 0x00 | b'\r' | b'\n'))
        {
            continue;
        }
        valid.push(domain);
    }
    if valid.is_empty() {
        return Err("笔盒域名网关无有效域名".to_string());
    }
    Ok(valid)
}

/// Go strings.TrimRight(s, cutset)。
fn go_trim_right<'a>(s: &'a str, cutset: &str) -> &'a str {
    s.trim_end_matches(|c| cutset.contains(c))
}

/// Go json.Marshal(any)（UseNumber 解码树）：数字输出字面量，map 去重排序。
fn marshal_value(node: &Node) -> String {
    match node.kind {
        Kind::Null => "null".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => node.lit.clone(),
        Kind::String => go_quote(&node.str_val),
        Kind::Array => {
            let items: Vec<String> = node.arr.iter().map(marshal_value).collect();
            format!("[{}]", items.join(","))
        }
        Kind::Object => {
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = marshal_value(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{}:{}", go_quote(&k), v))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

/// Go: beaboxDecrypt —— hex → AES-128-CBC 解密 → 填充剥离 → JSON 解码。
fn beabox_decrypt(hex_payload: &str) -> Result<Node, String> {
    let raw = hex_decode_go(go_trim(hex_payload).as_bytes())
        .map_err(|_| "笔盒响应密文格式无效".to_string())?;
    if raw.len() < 32 || raw.len() % 16 != 0 {
        return Err("笔盒响应密文格式无效".to_string());
    }
    let iv: [u8; 16] = raw[..16].try_into().unwrap();
    let mut out = raw[16..].to_vec();
    aes128_cbc_decrypt(&RESPONSE_KEY, &iv, &mut out);
    if let Some(&padding) = out.last()
        && padding > 0
        && padding <= 16
        && out.len() >= padding as usize
    {
        out.truncate(out.len() - padding as usize);
    }
    // Go json.Decoder.Decode：只取首个值，尾随数据不报错；空输入 EOF 报错。
    parse_first(&out).map_err(|_| "笔盒响应解析失败".to_string())
}

/// Go: beaboxDramaFromRow —— 行数据 → Drama。
fn beabox_drama_from_row(row: &[(String, Node)], site: &str) -> Result<Drama, String> {
    let id = map_string(row, &["vodId"]);
    let title = map_string(row, &["vodName"]);
    if id.is_empty() || id.len() > 40 || title.is_empty() {
        return Err("笔盒条目资料不完整".to_string());
    }
    let cover_value = first_present(row, &["vodPic", "vodThumb", "vodPreview"]);
    let cover = match cover_value {
        Some(v) => cover_address(v, &format!("{}/", site)),
        None => String::new(),
    };
    let mut tags: Vec<String> = Vec::new();
    if let Some(classes) = obj_get(row, "vodClass")
        && classes.kind == Kind::Array
    {
        for value in &classes.arr {
            let tag = native_text(value);
            let tag = go_trim(&tag);
            if tag.is_empty()
                || tag.chars().count() > 24
                || tags.iter().any(|t| t == tag)
                || tags.len() >= 16
            {
                continue;
            }
            tags.push(tag.to_string());
        }
    }
    let desc = map_string(row, &["vodContent", "vodBlurb"]);
    let mut drama = Drama {
        vip: None,
        id: drama_id("beabox", &id),
        source: "beabox".to_string(),
        source_id: id.clone(),
        title: truncate_go(&title, 512),
        name: truncate_go(&title, 512),
        desc: truncate_go(&desc, 12000),
        intro: truncate_go(&desc, 12000),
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
        total_episode: None,
        total_episode_snake: None,
        chapter_count: None,
        chapter_count_snake: None,
        episode_count: None,
        episode_count_snake: None,
        total: None,
        episodes: None,
        duration: None,
        channel_name: "笔盒".to_string(),
        category: String::new(),
        category_name: if tags.is_empty() {
            "成人".to_string()
        } else {
            tags[0].clone()
        },
        category_name_snake: String::new(),
        type_name: String::new(),
        type_name_snake: String::new(),
        sort_name: String::new(),
        sort_name_snake: String::new(),
        remark: String::new(),
        score: String::new(),
        views: String::new(),
        heat: String::new(),
        online_date: String::new(),
        area: String::new(),
        year: String::new(),
        tags: if tags.is_empty() { None } else { Some(tags) },
        actors: None,
        release_status: String::new(),
        content_kind: String::new(),
        sort_metadata: None,
    };
    if let Some(v) = obj_get(row, "vodDuration") {
        let (seconds, ok) = web_provider_integer(v, 8640000);
        if ok && seconds > 0 {
            drama.remark = format!("{} 分钟", seconds / 60);
        }
    }
    if let Some(v) = obj_get(row, "vodTime") {
        let (unix, ok) = web_provider_integer(v, 2000000000);
        if ok && unix > 0 {
            drama.online_date = go_date_from_unix(unix);
        }
    }
    let heat_value = first_present(row, &["heatValue", "vodUp"]);
    if let Some(v) = heat_value {
        let (heat, ok) = web_provider_integer(v, 1000000000);
        if ok && heat > 0 {
            drama.heat = heat.to_string();
        }
    }
    Ok(drama)
}

/// Go time.Unix(sec, 0).Format("2006-01-02")（本地时区 UTC+8）。
fn go_date_from_unix(secs: i64) -> String {
    let days = (secs + LOCAL_OFFSET).div_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

/// Go: beaboxRows —— 对象按 data/list/items/records 取行，数组直接用。
fn beabox_rows(decoded: &Node) -> Option<(Vec<Node>, i64)> {
    if decoded.kind == Kind::Object {
        for key in ["data", "list", "items", "records"] {
            if let Some(rows) = obj_get(&decoded.obj, key)
                && rows.kind == Kind::Array
            {
                let (total, _) = match obj_get(&decoded.obj, "total") {
                    Some(v) => web_provider_integer(v, 1000000000),
                    None => (0, false),
                };
                return Some((rows.arr.clone(), total));
            }
        }
    }
    if decoded.kind == Kind::Array {
        return Some((decoded.arr.clone(), decoded.arr.len() as i64));
    }
    None
}

/// Go: beaboxPlayURL —— 优先键命中后返回，其余键按字典序兜底。
fn beabox_play_url(row: &[(String, Node)]) -> String {
    let Some(sources) = obj_get(row, "vodPlaySource") else {
        return String::new();
    };
    if sources.kind != Kind::Object {
        return String::new();
    }
    let extract = |list_value: &Node| -> String {
        if list_value.kind != Kind::Array {
            return String::new();
        }
        for value in &list_value.arr {
            let entry: Vec<(String, Node)> = if value.kind == Kind::Object {
                value.obj.clone()
            } else {
                Vec::new()
            };
            let candidate = first_non_empty(&[
                map_string(&entry, &["playUrl"]),
                map_string(&entry, &["url"]),
            ]);
            let address = normalize_provider_media_url(&format!("{}/", GATEWAY_URL), &candidate);
            if is_provider_http_media_url(&address) {
                return address;
            }
        }
        String::new()
    };
    for key in ["dplayer", "default", "hls", "m3u8", "beabox-app"] {
        if let Some(list_value) = obj_get(&sources.obj, key) {
            let address = extract(list_value);
            if !address.is_empty() {
                return address;
            }
        }
    }
    // Go map 随机序；Rust 按键字典序（多键同时有效时 Go 本身不确定）。
    let mut keys: BTreeMap<&str, &Node> = BTreeMap::new();
    for (k, v) in &sources.obj {
        keys.insert(k.as_str(), v);
    }
    for (key, list_value) in keys {
        if matches!(key, "dplayer" | "default" | "hls" | "m3u8" | "beabox-app") {
            continue;
        }
        let address = extract(list_value);
        if !address.is_empty() {
            return address;
        }
    }
    String::new()
}

/// Go: provider.FirstNonEmpty —— 首个 TrimSpace 非空值。
fn first_non_empty(values: &[String]) -> String {
    for v in values {
        let t = go_trim(v);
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

// ---------- 端口函数 ----------

/// Port of `PortBeaboxXorDecode` (`core/portapi_beabox.go:14`).
pub fn port_beabox_xor_decode(encoded: String, key: String) -> Result<String, String> {
    let domains = beabox_xor_decode(&encoded, &key)?;
    Ok(format!(
        "[{}]",
        domains
            .iter()
            .map(|d| go_quote(d))
            .collect::<Vec<_>>()
            .join(",")
    ))
}

/// Port of `PortBeaboxDecrypt` (`core/portapi_beabox.go:24`).
pub fn port_beabox_decrypt(hex_payload: String) -> Result<String, String> {
    let decoded = beabox_decrypt(&hex_payload)?;
    Ok(marshal_value(&decoded))
}

/// Port of `PortBeaboxDramaFromRow` (`core/portapi_beabox.go:34`).
pub fn port_beabox_drama_from_row(row_json: String, site: String) -> Result<String, String> {
    // Go json.Decoder.Decode：空流/纯空白报 EOF（与 Unmarshal 的 unexpected end 不同）
    if row_json
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        return Err("EOF".to_string());
    }
    let row = parse_first(row_json.as_bytes())?;
    match row.kind {
        // Go: null 解码到 map 不报错，得到 nil map → id 为空必报资料不完整
        Kind::Null => beabox_drama_from_row(&[], &site).map(|_| String::new()),
        Kind::Object => {
            let drama = beabox_drama_from_row(&row.obj, &site)?;
            Ok(marshal_drama(&drama))
        }
        // Go: Decode 到 map[string]any，非对象报错（文案经 Go 探针实测对齐）
        _ => Err(row_type_error(&row)),
    }
}

/// Go json.Decode 到 map 的错型文案（顶层非对象）。
fn row_type_error(row: &Node) -> String {
    let type_name = match row.kind {
        Kind::Array => "array",
        Kind::String => "string",
        Kind::Number => "number",
        Kind::Bool => "bool",
        _ => "null",
    };
    format!(
        "json: cannot unmarshal {} into Go value of type map[string]interface {{}}",
        type_name
    )
}

/// Port of `PortBeaboxRows` (`core/portapi_beabox.go:50`).
pub fn port_beabox_rows(decoded_json: String) -> Result<String, String> {
    let decoded = parse_first(decoded_json.as_bytes()).unwrap_or(Node {
        kind: Kind::Null,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    });
    let (rows, total, ok) = match beabox_rows(&decoded) {
        Some((rows, total)) => (rows, total, true),
        None => (Vec::new(), 0, false),
    };
    let rendered: Vec<String> = rows.iter().map(marshal_value).collect();
    Ok(format!(
        "{{\"ok\":{},\"total\":{},\"rows\":{}}}",
        ok,
        total,
        if ok {
            format!("[{}]", rendered.join(","))
        } else {
            "null".to_string()
        }
    ))
}

/// Port of `PortBeaboxPlayURL` (`core/portapi_beabox.go:65`).
pub fn port_beabox_play_url(row_json: String) -> Result<String, String> {
    let row = parse_first(row_json.as_bytes()).unwrap_or(Node {
        kind: Kind::Null,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    });
    if row.kind != Kind::Object {
        return Ok(String::new());
    }
    Ok(beabox_play_url(&row.obj))
}

/// Port of `PortBeaboxValidCategory` (`core/portapi_beabox.go:74`).
pub fn port_beabox_valid_category(category: String) -> Result<bool, String> {
    Ok(category.is_empty() || category == "latest" || category == "all")
}
