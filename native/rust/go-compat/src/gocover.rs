//! Go 封面地址解析对齐（ui_server.go coverPathFromAny + net/url Query 语义）。

use crate::json::{Kind, Node};
use crate::stdlib::{GoUrl, url_parse};

/// Go url.Query().Get(key)：ParseQuery 忽略坏对（坏转义跳过），取首个值；
/// QueryUnescape 把 '+' 解成空格。
pub fn query_get(raw_query: &str, key: &str) -> Option<String> {
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        let (Ok(k), Ok(v)) = (query_unescape(k), query_unescape(v)) else {
            continue;
        };
        if k == key {
            return Some(v);
        }
    }
    None
}

/// Go url.QueryUnescape：'+' → ' '，%XX 解码；坏转义报错。
pub fn query_unescape(s: &str) -> Result<String, ()> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= b.len() {
                    return Err(());
                }
                let hi = hex_val(b[i + 1]).ok_or(())?;
                let lo = hex_val(b[i + 2]).ok_or(())?;
                out.push(hi * 16 + lo);
                i += 3;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Go: coverPathFromAny —— 字符串归一（// 前缀补 https:、/api/ui/image 代理
/// 取 url 参数、绝对地址原样序列化、其余去前导斜杠），对象/数组递归找键。
pub fn cover_path_from_any(v: Option<&Node>) -> String {
    let Some(x) = v else {
        return String::new();
    };
    match x.kind {
        Kind::Null => String::new(),
        Kind::String => {
            let s = x.str_val.trim();
            if s.is_empty() {
                return String::new();
            }
            if s.starts_with("//") {
                return format!("https:{s}");
            }
            if s.starts_with("/api/ui/image")
                && let Ok(u) = url_parse(s)
                && let Some(raw) = query_get(&u.raw_query, "url")
            {
                let raw = raw.trim();
                if !raw.is_empty() {
                    return raw.to_string();
                }
            }
            if let Ok(u) = url_parse(s)
                && u.is_abs()
            {
                return u.to_url_string();
            }
            s.trim_start_matches('/').to_string()
        }
        Kind::Object => {
            for key in [
                "url",
                "src",
                "path",
                "cover",
                "coverUrl",
                "cover_url",
                "image",
                "pic",
                "poster",
            ] {
                let child = x.obj.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v);
                let s = cover_path_from_any(child);
                if !s.is_empty() {
                    return s;
                }
            }
            String::new()
        }
        Kind::Array => {
            for value in &x.arr {
                let address = cover_path_from_any(Some(value));
                if !address.is_empty() {
                    return address;
                }
            }
            String::new()
        }
        _ => String::new(),
    }
}

/// Go URL.Hostname()：IPv6 去方括号，其余去最后一个 ':' 后的端口。
pub fn url_hostname(u: &GoUrl) -> String {
    let host = String::from_utf8_lossy(&u.host).to_string();
    if host.starts_with('[') {
        return host
            .trim_end_matches(|c| c != ']')
            .trim_matches(['[', ']'])
            .to_string();
    }
    match host.rfind(':') {
        Some(i) => host[..i].to_string(),
        None => host,
    }
}

/// Go: validNativeCoverURL —— http(s)、有主机名、无用户信息。
pub fn valid_native_cover_url(u: &GoUrl) -> bool {
    (u.scheme == "https" || u.scheme == "http") && !url_hostname(u).is_empty() && u.user.is_none()
}
