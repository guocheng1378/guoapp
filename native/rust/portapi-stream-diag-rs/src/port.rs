//! `core/app_stream_diagnostics.go` 诊断纯函数集群的 Rust 移植（第 59 单元）。
//!
//! 覆盖：nativeStreamID / nativeStreamTarget / nativeStreamError / nativePlaylistKind。
//! 范围说明：nativeLog/nativeLogError 是服务器方法（依赖 downloader 记录器），
//! nativeDiagnosticBody 是 io 包装，按范围跳过；mime.ParseMediaType 仅在跳过路径使用。
//! nativeStreamError 的错误分类链在包装层用真实 Go 错误值驱动（含 %w 包装变体），
//! Rust 侧以等价的错误值枚举 + 解包链逐行对齐 errors.Is/As 顺序。

#![forbid(unsafe_code)]

use go_compat::gocrypto::hex_encode;
use serde_json::{Value, json};

// ---------- SHA-256（对齐 crypto/sha256，自 lan 单元复制） ----------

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
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (t, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[t * 4],
                chunk[t * 4 + 1],
                chunk[t * 4 + 2],
                chunk[t * 4 + 3],
            ]);
        }
        for t in 16..64 {
            let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
            let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
            w[t] = w[t - 16]
                .wrapping_add(s0)
                .wrapping_add(w[t - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for t in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[t])
                .wrapping_add(w[t]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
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

// ---------- nativeStreamID ----------

/// nativeStreamID：sha256 前 6 字节的小写 hex（12 字符）。
fn native_stream_id(value: &[u8]) -> String {
    let digest = sha256(value);
    hex_encode(&digest[..6])
}

// ---------- nativeStreamTarget ----------

/// Go u.Hostname()：splitHostPort——最后一个冒号若构成合法可选端口则剥离
/// 端口；方括号 IPv6 去括号（cover 单元同款，net/url RFC 3986 口径）。
fn url_hostname(host: &[u8]) -> String {
    let host_str = String::from_utf8_lossy(host).to_string();
    let mut host = host_str.as_str();
    if let Some(colon) = host.rfind(':') {
        let port = &host[colon..];
        // validOptionalPort：空串或 ":数字*"
        let valid = port == ":" || port[1..].bytes().all(|b| b.is_ascii_digit());
        if valid {
            host = &host[..colon];
        }
    }
    if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
        host = &host[1..host.len() - 1];
    }
    host.to_string()
}

/// Go provider.Truncate：TrimSpace 后按 rune 截断，超出补 "..."。
fn truncate(s: &str, n: usize) -> String {
    let trimmed = s.trim();
    let runes: Vec<char> = trimmed.chars().collect();
    if runes.len() <= n {
        return trimmed.to_string();
    }
    let head: String = runes[..n].iter().collect();
    format!("{head}...")
}

/// nativeStreamTarget：url.Parse 后取主机名，路径段长于 48 字节换成短哈希，
/// 拼回后截断到 512 rune。解析失败返回 ("", "invalid")。
fn native_stream_target(address: &str) -> (String, String) {
    let Ok(parsed) = go_compat::stdlib::url_parse(address) else {
        return (String::new(), "invalid".to_string());
    };
    // EscapedPath 按字节切分（Go string 可含任意字节）
    let path = parsed.escaped_path();
    let mut parts: Vec<Vec<u8>> = path.split(|&b| b == b'/').map(|p| p.to_vec()).collect();
    for part in parts.iter_mut() {
        if part.len() > 48 {
            *part = format!("[redacted-{}]", native_stream_id(part)).into_bytes();
        }
    }
    let joined: Vec<u8> = parts.join(&b'/');
    let joined = String::from_utf8_lossy(&joined);
    (url_hostname(&parsed.host), truncate(&joined, 512))
}

// ---------- nativeStreamError ----------

/// 包装层预置的 Go 错误值枚举：与 PortStreamError 的 kind 一一对应。
/// Wrapped 对应 fmt.Errorf("%w") 的解包链。
#[derive(Clone, Debug, PartialEq)]
enum GoErr {
    Canceled,
    Deadline,
    Tls,
    Dns,
    OpDial,
    OpRead,
    TimeoutErr,
    UnexpectedEof,
    Generic,
    Wrapped(Box<GoErr>),
}

impl GoErr {
    /// errors.Is/As 的 Unwrap 链展开。
    fn chain(&self) -> Vec<&GoErr> {
        let mut out = vec![self];
        let mut cur = self;
        while let GoErr::Wrapped(inner) = cur {
            out.push(inner.as_ref());
            cur = inner.as_ref();
        }
        out
    }
}

/// nativeStreamError：按 Go 分类顺序归并错误类别。
/// 顺序：Is(Canceled) → Is(Deadline) → As(tls) → As(DNSError) →
/// As(OpError) 且 Op=="dial" → As(net.Error) 且 Timeout() → Is(UnexpectedEOF) → io_error。
fn native_stream_error(err: Option<&GoErr>) -> String {
    let Some(err) = err else {
        return "none".to_string();
    };
    let chain = err.chain();
    // errors.Is：链上任意一层命中
    if chain.iter().any(|e| **e == GoErr::Canceled) {
        return "canceled".to_string();
    }
    if chain.iter().any(|e| **e == GoErr::Deadline) {
        return "deadline".to_string();
    }
    // errors.As：链上第一处命中对应类型
    for e in &chain {
        if matches!(e, GoErr::Tls) {
            return "tls".to_string();
        }
    }
    for e in &chain {
        if matches!(e, GoErr::Dns) {
            return "dns".to_string();
        }
    }
    for e in &chain {
        if matches!(e, GoErr::OpDial) {
            return "connect".to_string();
        }
        // OpError 也实现 net.Error，但零值 Timeout() 为 false，继续走后续分支
        if matches!(e, GoErr::OpRead) {
            break;
        }
    }
    for e in &chain {
        if matches!(e, GoErr::TimeoutErr) {
            return "timeout".to_string();
        }
    }
    if chain.iter().any(|e| **e == GoErr::UnexpectedEof) {
        return "unexpected_eof".to_string();
    }
    "io_error".to_string()
}

/// 包装层 kind → 预置错误值（与 Go 侧构造一一对应）。
fn preset_error(kind: &str) -> Option<GoErr> {
    match kind {
        "nil" => None,
        "canceled" => Some(GoErr::Canceled),
        "deadline" => Some(GoErr::Deadline),
        "tls" => Some(GoErr::Tls),
        "dns" => Some(GoErr::Dns),
        "dial" => Some(GoErr::OpDial),
        "op_read" => Some(GoErr::OpRead),
        "timeout" => Some(GoErr::TimeoutErr),
        "unexpected_eof" => Some(GoErr::UnexpectedEof),
        "io" => Some(GoErr::Generic),
        "wrapped_canceled" => Some(GoErr::Wrapped(Box::new(GoErr::Canceled))),
        "wrapped_tls" => Some(GoErr::Wrapped(Box::new(GoErr::Tls))),
        "wrapped_dns" => Some(GoErr::Wrapped(Box::new(GoErr::Dns))),
        "wrapped_timeout" => Some(GoErr::Wrapped(Box::new(GoErr::TimeoutErr))),
        "wrapped_eof" => Some(GoErr::Wrapped(Box::new(GoErr::UnexpectedEof))),
        // default: errors.New(kind)，非预置类型
        _ => Some(GoErr::Generic),
    }
}

// ---------- nativePlaylistKind ----------

/// nativePlaylistKind：含主清单标记即 master，否则 media。
fn native_playlist_kind(body: &str) -> String {
    if body.contains("#EXT-X-STREAM-INF:") || body.contains("#EXT-X-I-FRAME-STREAM-INF:") {
        return "master_playlist".to_string();
    }
    "media_playlist".to_string()
}

// ---------- 端口函数（rust-anything 桥接入口） ----------

/// PortStreamID：nativeStreamID 录制包装。
pub fn port_stream_id(value: String) -> Result<Value, String> {
    Ok(json!(native_stream_id(value.as_bytes())))
}

/// PortStreamTarget：nativeStreamTarget 录制包装，两段以 \x1f 分隔拼成字符串
/// （Go 包装为 json.Marshal{Host,Path} 对象，但线格式声明是 string——
/// 桥接层按字符串传输，Rust 侧输出 Go json.Marshal 的字面文本）。
pub fn port_stream_target(address: String) -> Result<Value, String> {
    let (host, path) = native_stream_target(&address);
    // Go json.Marshal(struct{Host,Path string})：字段序 Host,Path，HTML 转义口径
    Ok(json!(format!(
        "{{\"Host\":{},\"Path\":{}}}",
        go_quote(&host),
        go_quote(&path)
    )))
}

/// Go encoding/json 字符串转义（HTML 转义口径：< > & 转义为 \u003c 等）。
fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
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
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// PortStreamError：nativeStreamError 录制包装（入参选择预置错误类型）。
pub fn port_stream_error(kind: String) -> Result<Value, String> {
    Ok(json!(native_stream_error(preset_error(&kind).as_ref())))
}

/// PortPlaylistKind：nativePlaylistKind 录制包装。
pub fn port_playlist_kind(body: String) -> Result<Value, String> {
    Ok(json!(native_playlist_kind(&body)))
}
