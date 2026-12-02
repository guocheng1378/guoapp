//! Rust port of `provider/portapi_webmedia.go`（含 webhtml.go 的 Absolute/EpisodeNumber）。
//!
//! 语义对齐说明（按 go1.27 源码逐行核对）：
//! - URL 语义手写对齐 Go net/url（Parse/ResolveReference/String/PathEscape），
//!   含 OmitHost、`///` 非权威、首段冒号报错、userinfo 校验与再转义、IPv6 字面量校验；
//! - ParseFloat 对齐 Go strconv（十进制/hex 浮点/inf/nan/下划线/ErrRange）；
//! - 正则用手写扫描等价实现（左most、贪婪回溯、大小写不敏感按 Go 规则）；
//! - 内部路径/片段按字节处理（%XX 可解出任意字节），出口均为合法 UTF-8。

#![forbid(unsafe_code)]

// Go 标准库对齐层（strconv/net/url/regexp 语义）在共享 crate go-compat 中，
// 见 ../go-compat/src/lib.rs 的说明；本文件只保留单元自身的端口函数。

use go_compat::*;

// ---------- 端口函数 ----------

/// PlayerURL：从网页播放器脚本里提取真实播放地址。
fn player_url(body: &str) -> String {
    if let Some(group1) = find_player_data(body)
        && let Some(url) = find_url_field(&group1, false)
    {
        return url;
    }
    if let Some(url) = find_dollar_url(body) {
        return url;
    }
    if let Some(url) = find_url_field(body, true) {
        return url;
    }
    if let Some(url) = find_bare_media_url(body) {
        return url;
    }
    String::new()
}

/// NormalizePlaybackURL：清理转义与标点，并解码部分站点的 unicode 目录名。
fn normalize_playback_url(raw: &str) -> String {
    let mut s = raw.replace("\\/", "/");
    s = s.trim().to_string();
    const CUTSET: [char; 6] = [',', '\\', '。', '，', ';', '；'];
    s = s.trim_matches(|c| CUTSET.contains(&c)).to_string();
    s = s.trim().to_string();
    if s.is_empty() {
        return s;
    }
    if s.contains("p.") || s.contains("c1.") {
        let parts: Vec<&str> = s.split('/').collect();
        if parts.len() >= 3 {
            let base = parts[..parts.len() - 2].join("/");
            let folder = parts[parts.len() - 2];
            let decoded = decode_unicode(folder);
            if decoded != folder {
                return format!(
                    "{}/{}/index.m3u8",
                    base,
                    escape(decoded.as_bytes(), Mode::PathSegment)
                );
            }
        }
    }
    s
}

/// M3U8Duration：统计 #EXTINF 行的总时长（纳秒），无法解析的行跳过。
fn m3u8_duration(raw: &str) -> i64 {
    let mut total: i64 = 0;
    for line in raw.split('\n') {
        let line = line.trim();
        if !line.starts_with("#EXTINF:") {
            continue;
        }
        let mut value = line["#EXTINF:".len()..].trim();
        if let Some(comma) = value.find(',') {
            value = value[..comma].trim();
        }
        match go_parse_f64(value) {
            Ok(seconds) => {
                if seconds.is_nan() || seconds.is_infinite() || seconds < 0.0 {
                    continue;
                }
                total = total.wrapping_add(go_f64_to_i64(seconds * 1e9));
            }
            Err(()) => continue,
        }
    }
    total
}

/// Absolute：把页面里的相对链接补全为绝对地址。
fn absolute(base: &str, reference: &str) -> String {
    let reference = reference.trim();
    if reference.is_empty() {
        return String::new();
    }
    if reference.starts_with("//") {
        return format!("https:{}", reference);
    }
    let address = match url_parse(reference) {
        Ok(u) => u,
        Err(()) => return String::new(),
    };
    if address.is_abs() {
        return address.to_url_string();
    }
    let origin = match url_parse(&format!("{}/", base.trim_end_matches('/'))) {
        Ok(u) => u,
        Err(()) => return String::new(),
    };
    resolve_reference(&origin, &address).to_url_string()
}

/// EpisodeNumber：从标题或序号文本里解析分集序数，解析不出时回退。
fn episode_number(raw: &str, fallback: i64) -> i64 {
    let raw = raw.trim();
    let number = episode_index(raw, 0);
    if number > 0 {
        return number;
    }
    if let Ok(n) = raw.parse::<i64>()
        && n > 0
    {
        return n;
    }
    if fallback > 0 {
        return fallback;
    }
    1
}

/// Port of `PortPlayerURL` (`provider/portapi_webmedia.go:13`).
pub fn port_player_url(body: String) -> Result<String, String> {
    Ok(player_url(&body))
}

/// Port of `PortNormalizePlaybackURL` (`provider/portapi_webmedia.go:16`).
pub fn port_normalize_playback_url(raw: String) -> Result<String, String> {
    Ok(normalize_playback_url(&raw))
}

/// Port of `PortDecodeUnicode` (`provider/portapi_webmedia.go:19`).
pub fn port_decode_unicode(value: String) -> Result<String, String> {
    Ok(decode_unicode(&value))
}

/// Port of `PortM3U8Duration` (`provider/portapi_webmedia.go:22`).
pub fn port_m3_u8_duration(raw: String) -> Result<i64, String> {
    Ok(m3u8_duration(&raw))
}

/// Port of `PortAbsolute` (`provider/portapi_webmedia.go:25`).
pub fn port_absolute(base: String, reference: String) -> Result<String, String> {
    Ok(absolute(&base, &reference))
}

/// Port of `PortEpisodeNumber` (`provider/portapi_webmedia.go:28`).
pub fn port_episode_number(raw: String, fallback: i64) -> Result<i64, String> {
    Ok(episode_number(&raw, fallback))
}
