//! The Rust port of `core/portapi_download_hls.go` 的三个导出。
//!
//! 行为对齐 Go：nativeHLSAttributes 的正则用 regex crate（Go regexp 与
//! Rust regex 同为 RE2 语义、leftmost-first）；Atoi 按 strconv 语义
//! （语法错误 0、溢出钳制）；sha256 对齐 crypto/sha256。

#![forbid(unsafe_code)]

use go_compat::json::go_quote;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Go: nativeDownloadAttributes 正则。
fn attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"([A-Z0-9-]+)=("[^"]*"|[^,]*)"#).unwrap())
}

/// Go strconv.Atoi：语法错误 0、范围错误钳制 ±i64::MAX（错误被调用方忽略）。
fn go_atoi(s: &str) -> i64 {
    let bytes = s.as_bytes();
    let (digits, negative) = match bytes.first() {
        Some(b'+') => (&bytes[1..], false),
        Some(b'-') => (&bytes[1..], true),
        Some(_) => (bytes, false),
        None => return 0,
    };
    if digits.is_empty() {
        return 0;
    }
    let mut acc: i64 = 0;
    let mut overflow = false;
    for &b in digits {
        if !b.is_ascii_digit() {
            return 0;
        }
        acc = match acc
            .checked_mul(10)
            .and_then(|v| v.checked_add((b - b'0') as i64))
        {
            Some(v) => v,
            None => {
                overflow = true;
                acc
            }
        };
    }
    if overflow {
        return if negative { i64::MIN } else { i64::MAX };
    }
    if negative { -acc } else { acc }
}

/// Go: nativeHLSAttributes —— 标签属性表（JSON 输出，键字节序排序）。
pub fn port_native_hls_attributes(line: String) -> Result<String, String> {
    let mut result: Vec<(String, String)> = Vec::new();
    for caps in attr_re().captures_iter(&line) {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
        let raw = caps.get(2).map(|m| m.as_str()).unwrap_or("").to_string();
        let value = raw.trim_matches('"').to_string();
        match result.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => result.push((key, value)),
        }
    }
    // Go json.Marshal(map[string]string)：键按字节序排序 + HTML 转义。
    result.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let parts: Vec<String> = result
        .iter()
        .map(|(k, v)| format!("{}:{}", go_quote(k), go_quote(v)))
        .collect();
    Ok(format!("{{{}}}", parts.join(",")))
}

/// Go: strings.Split(s, "x") 的段数判断 + Atoi（错误忽略）。
fn resolution_height(resolution: &str) -> i64 {
    let parts: Vec<&str> = resolution.split('x').collect();
    if parts.len() == 2 {
        go_atoi(parts[1])
    } else {
        0
    }
}

/// Go: nativeHLSSelect —— 主选清单挑选（JSON 信封 {"lines","height","ok"}）。
pub fn port_native_hls_select(lines: Option<Vec<String>>, quality: i64) -> Result<String, String> {
    // Go 侧 ok=false 原样返回入参切片：nil → "null"、空切片 → "[]"，
    // 故保留 Option 供 marshal 区分；处理用 Vec 以 None→空 展开。
    let lines_orig = lines.clone();
    let lines = lines.unwrap_or_default();
    struct Variant {
        line: usize,
        uri: usize,
        height: i64,
        bandwidth: i64,
        attributes: HashMap<String, String>,
    }
    let mut variants: Vec<Variant> = Vec::new();
    let mut excluded: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.trim().starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let attributes = parse_attributes(line);
        let height = resolution_height(
            attributes
                .get("RESOLUTION")
                .map(String::as_str)
                .unwrap_or(""),
        );
        let bandwidth = go_atoi(
            attributes
                .get("BANDWIDTH")
                .map(String::as_str)
                .unwrap_or(""),
        );
        for (next, next_line) in lines.iter().enumerate().skip(index + 1) {
            let text = next_line.trim();
            if text.is_empty() || text.starts_with('#') {
                continue;
            }
            variants.push(Variant {
                line: index,
                uri: next,
                height,
                bandwidth,
                attributes: attributes.clone(),
            });
            excluded.insert(index);
            excluded.insert(next);
            break;
        }
    }
    if variants.is_empty() {
        return Ok(marshal_select(lines_orig.as_deref(), 0, false));
    }
    let mut best = &variants[0];
    for candidate in &variants[1..] {
        let exact = quality > 0 && candidate.height == quality;
        let best_exact = quality > 0 && best.height == quality;
        if (exact && !best_exact)
            || (exact == best_exact
                && (candidate.height > best.height
                    || (candidate.height == best.height && candidate.bandwidth > best.bandwidth)))
        {
            best = candidate;
        }
    }
    excluded.remove(&best.line);
    excluded.remove(&best.uri);
    let mut groups: HashMap<String, usize> = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.trim().starts_with("#EXT-X-MEDIA:") {
            continue;
        }
        let attributes = parse_attributes(line);
        let kind = attributes.get("TYPE").cloned().unwrap_or_default();
        if attributes.get("GROUP-ID").cloned().unwrap_or_default()
            != best.attributes.get(&kind).cloned().unwrap_or_default()
        {
            continue;
        }
        if !groups.contains_key(&kind)
            || attributes.get("DEFAULT").map(String::as_str) == Some("YES")
        {
            groups.insert(kind, index);
        }
    }
    let mut output: Vec<String> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let text = line.trim();
        if excluded.contains(&index)
            || text.starts_with("#EXT-X-I-FRAME-STREAM-INF:")
            || text.starts_with("#EXT-X-SESSION-DATA:")
        {
            continue;
        }
        if text.starts_with("#EXT-X-MEDIA:") {
            let kind = parse_attributes(line)
                .get("TYPE")
                .cloned()
                .unwrap_or_default();
            match groups.get(&kind) {
                Some(selected) if *selected == index => {}
                _ => continue,
            }
        }
        output.push(line.clone());
    }
    Ok(marshal_select(Some(&output), best.height, true))
}

/// 复刻 nativeHLSAttributes（内部用，返回 map 语义：重复键后者覆盖）。
fn parse_attributes(line: &str) -> HashMap<String, String> {
    let mut result: HashMap<String, String> = HashMap::new();
    for caps in attr_re().captures_iter(line) {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
        let raw = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        result.insert(key, raw.trim_matches('"').to_string());
    }
    result
}

/// 包装层 JSON 信封：{"lines":[...],"height":n,"ok":bool}；None（Go nil）→ null。
fn marshal_select(lines: Option<&[String]>, height: i64, ok: bool) -> String {
    let arr = match lines {
        None => "null".to_string(),
        Some(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|l| go_quote(l))
                .collect::<Vec<_>>()
                .join(",")
        ),
    };
    format!("{{\"lines\":{arr},\"height\":{height},\"ok\":{ok}}}")
}

/// Go: nativeDownloadAssetName —— sha256 前 16 字节小写 hex + 扩展名。
pub fn port_native_download_asset_name(
    address: String,
    extension: String,
) -> Result<String, String> {
    let digest = sha256(address.as_bytes());
    let mut hex = String::with_capacity(32);
    for b in &digest[..16] {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(format!("{hex}{extension}"))
}

/// SHA-256 纯 Rust 实现（对齐 crypto/sha256，复制自 liveepg 单元）。
fn sha256(data: &[u8]) -> [u8; 32] {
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
    let _ = K;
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
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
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
