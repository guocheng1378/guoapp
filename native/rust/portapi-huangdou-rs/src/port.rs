//! Rust port of `core/provider_huangdou.go` 纯函数集群（黄斗/黄豆短剧站源）：
//! 镜像池、主机名提取、候选轮换、试看判定、平台 key 派生（HMAC-SHA256）、
//! AES-CBC 加解密、响应解码（JSON 直出或 AES+gzip）、data/list 提取、atoi 兜底。
//! 网络方法与随机数函数（randomHex/uuidLike，仅运行时客户端用）按范围跳过。

use go_compat::gocrypto::{aes_encrypt_block, aes_expand_key, aes_inv_sbox, hex_encode};
use go_compat::gomap::{map_string, obj_get};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{unescape_html, url_parse};

/// providerMaxBodyBytes（provider_huangguo.go:39）。
const PROVIDER_MAX_BODY_BYTES: usize = 20 * 1024 * 1024;

// ---------- 镜像池 ----------

/// Port of `PortHuangdouQuickHosts`：快速探测池（17 个 host 双线路，JSON 数组输出）。
pub fn port_huangdou_quick_hosts() -> Result<String, String> {
    let hosts = [
        "ahgehbki.cc",
        "jpgrmkkn.cc",
        "ufufukpq.cc",
        "nhuhkizw.cc",
        "hddj01.com",
        "hddj02.com",
        "hddj03.com",
        "hddj08.com",
        "hddj09.com",
        "hddj22.com",
        "seiopcc.icu",
        "halobloom.cc",
        "mintgate.top",
        "vtqzwlyffd.cc",
        "bikhonslkt.cc",
        "mclkhiskya.cc",
        "momodrift.top",
    ];
    let items: Vec<String> = hosts.iter().map(|h| go_quote(h)).collect();
    Ok(format!("[{}]", items.join(",")))
}

// ---------- 字符串辅助（Go 语义，自既有单元复制） ----------

/// Go strings.TrimSpace（Unicode White_Space，与 Rust trim 一致）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go strings.ToLower：按 rune 简单映射（取全展开首字符对齐）。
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

/// Go utf8.DecodeRune：合法序列 → (rune, 字节数)；非法/截断 → (U+FFFD, 1)。
fn go_decode_rune(b: &[u8], i: usize) -> (char, usize) {
    let b0 = b[i];
    let (need, first_lo, first_hi) = match b0 {
        0x00..=0x7F => return (b0 as char, 1),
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

/// Go 逐字节 U+FFFD 语义（非 from_utf8_lossy 的最长序列替换）。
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

// ---------- hex（Go encoding/hex 错误文案） ----------

/// Go hex.DecodeString：先扫非法字节（首个非法即报，含末尾孤立字节），
/// 全合法但奇数长度报 ErrLength。
fn hex_decode_go(s: &str) -> Result<Vec<u8>, String> {
    let b = s.as_bytes();
    for &c in b {
        if !c.is_ascii_hexdigit() {
            return Err(hex_invalid_byte_msg(c));
        }
    }
    if b.len() % 2 == 1 {
        return Err("encoding/hex: odd length hex string".to_string());
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i + 1 < b.len() {
        let a = hex_val(b[i]);
        let c = hex_val(b[i + 1]);
        out.push((a << 4) | c);
        i += 2;
    }
    Ok(out)
}

fn hex_val(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => c - b'A' + 10,
    }
}

/// Go %#U 文案：U+XXXX，可打印 rune 附 'c'（仅 \ 与 " 转义，' 不转义）。
fn hex_invalid_byte_msg(b: u8) -> String {
    let mut s = format!("encoding/hex: invalid byte: U+{:04X}", b);
    let printable =
        (0x20..=0x7E).contains(&b) || (0xA1..=0xAC).contains(&b) || (0xAE..=0xFF).contains(&b);
    if printable {
        s.push_str(" '");
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            _ => s.push(b as char),
        }
        s.push('\'');
    }
    s
}

// ---------- 主机名与候选轮换 ----------

/// Go strings.EqualFold：按 rune SimpleFold（复制 dongpiandi 的实现）。
fn fold_norm(c: char) -> char {
    match c {
        'ſ' => 's',
        '\u{212A}' => 'k',
        '\u{212B}' => '\u{00E5}',
        '\u{00B5}' | '\u{039C}' => '\u{03BC}',
        other => other,
    }
}

fn go_equal_fold(a: &str, b: &str) -> bool {
    let mut ai = a.chars();
    let mut bi = b.chars();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return true,
            (Some(ca), Some(cb)) => {
                if ca == cb {
                    continue;
                }
                let (fa, fb) = (fold_norm(ca), fold_norm(cb));
                if fa == fb {
                    continue;
                }
                let la: String = fa.to_lowercase().collect();
                let lb: String = fb.to_lowercase().collect();
                if la.chars().count() == 1 && lb.chars().count() == 1 && la == lb {
                    continue;
                }
                return false;
            }
            _ => return false,
        }
    }
}

/// Go: huangdouHostName —— 从 c.host（可能带 scheme 或端口）提取主机名。
fn huangdou_host_name(raw: &str) -> String {
    let trimmed = go_trim(raw);
    if trimmed.is_empty() {
        return String::new();
    }
    if !trimmed.contains("://") {
        return trimmed.trim_end_matches('/').to_string();
    }
    match url_parse(trimmed) {
        Err(_) => String::new(),
        Ok(u) => go_lossy(&u.host),
    }
}

/// Port of `PortHuangdouHostName`。
pub fn port_huangdou_host_name(raw: String) -> Result<String, String> {
    Ok(huangdou_host_name(&raw))
}

/// Go: huangdouProbeCandidates —— 排除与 current 同主机名（EqualFold）的镜像。
fn huangdou_probe_candidates(current: &str) -> Vec<String> {
    let tried = huangdou_host_name(current);
    let mut candidates = Vec::new();
    for host in [
        "ahgehbki.cc",
        "jpgrmkkn.cc",
        "ufufukpq.cc",
        "nhuhkizw.cc",
        "hddj01.com",
        "hddj02.com",
        "hddj03.com",
        "hddj08.com",
        "hddj09.com",
        "hddj22.com",
        "seiopcc.icu",
        "halobloom.cc",
        "mintgate.top",
        "vtqzwlyffd.cc",
        "bikhonslkt.cc",
        "mclkhiskya.cc",
        "momodrift.top",
    ] {
        if !tried.is_empty() && go_equal_fold(host, &tried) {
            continue;
        }
        candidates.push(host.to_string());
    }
    candidates
}

/// Port of `PortHuangdouProbeCandidates`（JSON 数组输出）。
pub fn port_huangdou_probe_candidates(current: String) -> Result<String, String> {
    let items: Vec<String> = huangdou_probe_candidates(&current)
        .iter()
        .map(|h| go_quote(h))
        .collect();
    Ok(format!("[{}]", items.join(",")))
}

// ---------- resolveProviderURL（自 beabox 单元复制） ----------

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

// ---------- 试看判定 ----------

/// Port of `PortHuangdouPreviewOnly`：data 以 JSON 串传入（非法按空 map）。
pub fn port_huangdou_preview_only(
    data_json: String,
    media: String,
    host: String,
) -> Result<bool, String> {
    let data = parse(data_json.as_bytes())
        .ok()
        .filter(|n| n.kind == Kind::Object);
    // switch strings.ToLower(mapString(data, "is_preview", "isPreview"))
    let flag = go_to_lower(&map_string(data.as_ref(), &["is_preview", "isPreview"]));
    if flag == "true" || flag == "1" || flag == "y" {
        return Ok(true);
    }
    let preview = map_string(data.as_ref(), &["preview_m3u8", "preview_url"]);
    if !preview.is_empty()
        && (media.is_empty()
            || resolve_provider_url(&format!("{}/", host), &media)
                == resolve_provider_url(&format!("{}/", host), &preview))
    {
        return Ok(true);
    }
    let parsed = match url_parse(&media) {
        Err(_) => return Ok(false),
        Ok(u) => u,
    };
    let path = go_to_lower(&go_lossy(&parsed.path));
    Ok(path == "preview.mp4"
        || path == "preview.m3u8"
        || path.ends_with("/preview.mp4")
        || path.ends_with("/preview.m3u8"))
}

// ---------- HMAC-SHA256（key 派生） ----------

/// SHA-256 纯 Rust 实现（对齐 crypto/sha256，自 liveepg 单元复制）。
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
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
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
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

/// HMAC-SHA256（crypto/hmac 语义）。
fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(msg);
    let ih = sha256(&inner);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&ih);
    sha256(&outer)
}

/// Port of `PortHuangdouKeyWith`：HMAC-SHA256(requestId, platformKey)，hex 输出。
/// Go 包装层把 hex 解码错误转成 "ERR:"+err 普通返回（非 panic），此处对齐。
pub fn port_huangdou_key_with(rid: String, platform_key: String) -> Result<String, String> {
    // Go: strings.ReplaceAll(rid, "-", "") 后 hex 解码
    let clean = rid.replace('-', "");
    let b = match hex_decode_go(&clean) {
        Ok(b) => b,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let mac = hmac_sha256(platform_key.as_bytes(), &b);
    Ok(hex_encode(&mac))
}

// ---------- AES-CBC（16/24/32 位密钥，pkcs7） ----------

/// AES 错误分级：Panic 级对齐 Go panic（IV 长度），Err 级为普通返回错误。
#[derive(Debug)]
enum AesFail {
    Panic(String),
    Err(String),
}

/// GF(2^8) 乘法。
fn gmul(a: u8, b: u8) -> u8 {
    let mut a = a;
    let mut b = b;
    let mut p = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

/// InvShiftRows：行 1/2/3 循环右移 1/2/3（状态按列主序 s[r + 4c]）。
/// 注意方向与正向 ShiftRows 相反：s'[r][c] = s[r][(c + 4 - r) % 4]。
fn inv_shift_rows(s: &mut [u8; 16]) {
    let t = *s;
    for r in 1..4 {
        for c in 0..4 {
            s[r + 4 * c] = t[r + 4 * ((c + 4 - r) % 4)];
        }
    }
}

/// InvSubBytes。
fn inv_sub_bytes(s: &mut [u8; 16], box_: &[u8; 256]) {
    for b in s.iter_mut() {
        *b = box_[*b as usize];
    }
}

fn add_round_key(s: &mut [u8; 16], rk: &[u8; 16]) {
    for i in 0..16 {
        s[i] ^= rk[i];
    }
}

/// InvMixColumns：列乘 [0e 0b 0d 09] 矩阵。
fn inv_mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let a0 = s[4 * c];
        let a1 = s[4 * c + 1];
        let a2 = s[4 * c + 2];
        let a3 = s[4 * c + 3];
        s[4 * c] = gmul(a0, 0x0e) ^ gmul(a1, 0x0b) ^ gmul(a2, 0x0d) ^ gmul(a3, 0x09);
        s[4 * c + 1] = gmul(a0, 0x09) ^ gmul(a1, 0x0e) ^ gmul(a2, 0x0b) ^ gmul(a3, 0x0d);
        s[4 * c + 2] = gmul(a0, 0x0d) ^ gmul(a1, 0x09) ^ gmul(a2, 0x0e) ^ gmul(a3, 0x0b);
        s[4 * c + 3] = gmul(a0, 0x0b) ^ gmul(a1, 0x0d) ^ gmul(a2, 0x09) ^ gmul(a3, 0x0e);
    }
}

/// 通用 AES 解密单块（逆 cipher，FIPS-197 5.3），支持 128/192/256 位轮密钥。
fn aes_decrypt_block_generic(rk: &[[u8; 16]], block: &mut [u8; 16]) {
    let sbox = aes_inv_sbox();
    let nr = rk.len() - 1;
    add_round_key(block, &rk[nr]);
    for round in (1..nr).rev() {
        inv_shift_rows(block);
        inv_sub_bytes(block, &sbox);
        add_round_key(block, &rk[round]);
        inv_mix_columns(block);
    }
    inv_shift_rows(block);
    inv_sub_bytes(block, &sbox);
    add_round_key(block, &rk[0]);
}

/// Go: pkcs7Pad（provider_legacy.go:117）——恒补 1..=blockSize 字节。
fn pkcs7_pad(src: &[u8], block_size: usize) -> Vec<u8> {
    let pad = block_size - src.len() % block_size;
    let mut out = src.to_vec();
    out.extend(std::iter::repeat_n(pad as u8, pad));
    out
}

/// Go: pkcs7Unpad（provider_legacy.go:122）。
fn pkcs7_unpad(src: &[u8], block_size: usize) -> Result<Vec<u8>, String> {
    if src.is_empty() || !src.len().is_multiple_of(block_size) {
        return Err("invalid pkcs7 length".to_string());
    }
    let pad = src[src.len() - 1] as usize;
    if pad == 0 || pad > block_size || pad > src.len() {
        return Err("invalid pkcs7 padding".to_string());
    }
    if src[src.len() - pad..].iter().any(|&v| v as usize != pad) {
        return Err("invalid pkcs7 padding bytes".to_string());
    }
    Ok(src[..src.len() - pad].to_vec())
}

/// Go: aesCBCEncrypt（provider_huangdou.go:551）。
fn aes_cbc_encrypt(plain: &[u8], key: &[u8], iv: &[u8]) -> Result<Vec<u8>, AesFail> {
    if iv.len() != 16 {
        // Go cipher.NewCBCEncrypter panic 文案
        return Err(AesFail::Panic(
            "crypto/cipher: IV length must equal block size".to_string(),
        ));
    }
    let rk = match key.len() {
        16 | 24 | 32 => aes_expand_key(key),
        _ => {
            return Err(AesFail::Err(format!(
                "crypto/aes: invalid key size {}",
                key.len()
            )));
        }
    };
    let padded = pkcs7_pad(plain, 16);
    let mut out = padded;
    let mut feedback = [0u8; 16];
    feedback.copy_from_slice(iv);
    for block in out.as_chunks_mut::<16>().0 {
        let mut b: [u8; 16] = *block;
        for i in 0..16 {
            b[i] ^= feedback[i];
        }
        aes_encrypt_block(&rk, &mut b);
        *block = b;
        feedback = b;
    }
    Ok(out)
}

/// Go: aesCBCDecrypt（provider_huangdou.go:562）。
fn aes_cbc_decrypt(cipher_text: &[u8], key: &[u8], iv: &[u8]) -> Result<Vec<u8>, AesFail> {
    if iv.len() != 16 {
        return Err(AesFail::Panic(
            "crypto/cipher: IV length must equal block size".to_string(),
        ));
    }
    let rk = match key.len() {
        16 | 24 | 32 => aes_expand_key(key),
        _ => {
            return Err(AesFail::Err(format!(
                "crypto/aes: invalid key size {}",
                key.len()
            )));
        }
    };
    if !cipher_text.len().is_multiple_of(16) {
        return Err(AesFail::Err(
            "huangdou ciphertext is not block aligned".to_string(),
        ));
    }
    let mut out = cipher_text.to_vec();
    let mut feedback = [0u8; 16];
    feedback.copy_from_slice(iv);
    for block in out.as_chunks_mut::<16>().0 {
        let cipher = *block; // 下一块反馈用原密文
        let mut b: [u8; 16] = *block;
        aes_decrypt_block_generic(&rk, &mut b);
        for i in 0..16 {
            b[i] ^= feedback[i];
        }
        *block = b;
        feedback = cipher;
    }
    pkcs7_unpad(&out, 16).map_err(AesFail::Err)
}

/// Port of `PortHuangdouAESCBC`：hex 进出；Panic 级错误由 harness 对齐 Go panic。
pub fn port_huangdou_aescbc(
    data_hex: String,
    key_hex: String,
    iv_hex: String,
    encrypt: bool,
) -> Result<String, String> {
    // Go 包装层 hex 解码错误转 "ERR:"+err 普通返回（非 panic）
    let data = match hex_decode_go(&data_hex) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let key = match hex_decode_go(&key_hex) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let iv = match hex_decode_go(&iv_hex) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let out = if encrypt {
        aes_cbc_encrypt(&data, &key, &iv)
    } else {
        aes_cbc_decrypt(&data, &key, &iv)
    };
    match out {
        Err(AesFail::Panic(msg)) => Err(msg),
        Err(AesFail::Err(msg)) => Ok(format!("ERR:{msg}")),
        Ok(bytes) => Ok(hex_encode(&bytes)),
    }
}

// ---------- CRC32（gzip 校验用） ----------

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for i in 0..256u32 {
        let mut c = i;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB88320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        table[i as usize] = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

// ---------- DEFLATE / gzip 解码 ----------

/// Huffman 码表（zlib puff 算法的规范码构建）。
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

struct BitReader<'a> {
    src: &'a [u8],
    bitpos: usize,
    total_bits: usize,
}

impl<'a> BitReader<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            bitpos: 0,
            total_bits: src.len() * 8,
        }
    }
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            let bp = self.bitpos + i as usize;
            if bp >= self.total_bits {
                return Err("unexpected EOF".to_string());
            }
            v |= (((self.src[bp / 8] >> (bp % 8)) & 1) as u32) << i;
        }
        self.bitpos += n as usize;
        Ok(v)
    }
    fn decode(&mut self, h: &Huffman) -> Result<u16, String> {
        // puff：逐位走规范码
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=15usize {
            code |= self.bits(1)? as i32;
            let count = h.counts[len] as i32;
            if code - first < count {
                return Ok(h.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("flate: corrupt input".to_string())
    }
}

fn build_huffman(lengths: &[u8]) -> Huffman {
    let mut counts = [0u16; 16];
    for &l in lengths {
        counts[l as usize] += 1;
    }
    counts[0] = 0;
    let mut offs = [0u16; 16];
    for len in 1..15 {
        offs[len + 1] = offs[len] + counts[len];
    }
    let mut symbols = vec![0u16; lengths.len()];
    for (sym, &l) in lengths.iter().enumerate() {
        if l != 0 {
            symbols[offs[l as usize] as usize] = sym as u16;
            offs[l as usize] += 1;
        }
    }
    Huffman { counts, symbols }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// DEFLATE 解码（RFC 1951），输出上限 max_out 字节（到限即停，不校验余下）。
fn inflate(src: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), String> {
    let mut br = BitReader::new(src);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let final_block = br.bits(1)? == 1;
        let btype = br.bits(2)?;
        match btype {
            0 => {
                // stored：对齐字节边界后 LEN/NLEN + 原文
                br.bitpos += (8 - br.bitpos % 8) % 8;
                let bp = br.bitpos;
                if bp + 32 > br.total_bits {
                    return Err("unexpected EOF".to_string());
                }
                let len = u16::from_le_bytes([src[bp / 8], src[bp / 8 + 1]]) as usize;
                let nlen = u16::from_le_bytes([src[bp / 8 + 2], src[bp / 8 + 3]]);
                if len != !nlen as usize {
                    return Err(format!("flate: corrupt input before offset {}", bp / 8));
                }
                br.bitpos = bp + 32;
                // 数据在 LEN/NLEN 之后（字节边界已对齐到 bp+32）
                let data_start = (bp + 32) / 8;
                if data_start + len > src.len() {
                    return Err("unexpected EOF".to_string());
                }
                out.extend_from_slice(&src[data_start..data_start + len]);
                br.bitpos += len * 8;
            }
            1 | 2 => {
                let (lit, dist) = if btype == 1 {
                    // 固定 Huffman
                    let mut lit_lengths = [0u8; 288];
                    for (i, l) in lit_lengths.iter_mut().enumerate() {
                        *l = match i {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        };
                    }
                    (build_huffman(&lit_lengths), build_huffman(&[5u8; 30]))
                } else {
                    read_dynamic_tables(&mut br)?
                };
                loop {
                    if out.len() >= max_out {
                        return Ok((out, br.bitpos.div_ceil(8)));
                    }
                    let sym = br.decode(&lit)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let idx = (sym - 257) as usize;
                            let length =
                                LEN_BASE[idx] as usize + br.bits(LEN_EXTRA[idx] as u32)? as usize;
                            let dsym = br.decode(&dist)? as usize;
                            if dsym >= 30 {
                                return Err("flate: corrupt input".to_string());
                            }
                            let distance = DIST_BASE[dsym] as usize
                                + br.bits(DIST_EXTRA[dsym] as u32)? as usize;
                            if distance > out.len() {
                                return Err("flate: corrupt input".to_string());
                            }
                            for _ in 0..length {
                                if out.len() >= max_out {
                                    return Ok((out, br.bitpos.div_ceil(8)));
                                }
                                let b = out[out.len() - distance];
                                out.push(b);
                            }
                        }
                        _ => return Err("flate: corrupt input".to_string()),
                    }
                }
            }
            _ => return Err("flate: corrupt input".to_string()),
        }
        if final_block {
            break;
        }
        if out.len() >= max_out {
            break;
        }
    }
    Ok((out, br.bitpos.div_ceil(8)))
}

/// 动态 Huffman 表读取（HLIT/HDIST/HCLEN + 码长序列）。
fn read_dynamic_tables(br: &mut BitReader) -> Result<(Huffman, Huffman), String> {
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    // RFC 1951：HCLEN 4 位，码长数 = HCLEN + 4（上限 19，超出按 Go corrupt 处理）
    let hclen = br.bits(4)? as usize + 4;
    if hclen > 19 {
        return Err("flate: corrupt input".to_string());
    }
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen {
        cl_lengths[ORDER[i]] = br.bits(3)? as u8;
    }
    let cl_table = build_huffman(&cl_lengths);
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < lengths.len() {
        let sym = br.decode(&cl_table)?;
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err("flate: corrupt input".to_string());
                }
                let prev = lengths[i - 1];
                let rep = 3 + br.bits(2)? as usize;
                for _ in 0..rep {
                    if i >= lengths.len() {
                        return Err("flate: corrupt input".to_string());
                    }
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 => {
                let rep = 3 + br.bits(3)? as usize;
                i += rep;
                if i > lengths.len() {
                    return Err("flate: corrupt input".to_string());
                }
            }
            18 => {
                let rep = 11 + br.bits(7)? as usize;
                i += rep;
                if i > lengths.len() {
                    return Err("flate: corrupt input".to_string());
                }
            }
            _ => return Err("flate: corrupt input".to_string()),
        }
    }
    Ok((
        build_huffman(&lengths[..hlit]),
        build_huffman(&lengths[hlit..]),
    ))
}

/// gzip 解码（RFC 1952）：单/多成员，错误文案对齐 compress/gzip 与 compress/flate。
fn gzip_decode(input: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    loop {
        // 成员头：magic 已由调用方确认（1f 8b）
        pos += 2; // magic
        if pos >= input.len() {
            return Err("unexpected EOF".to_string());
        }
        if input[pos] != 8 {
            return Err("gzip: invalid header".to_string());
        }
        pos += 1; // CM
        if pos >= input.len() {
            return Err("unexpected EOF".to_string());
        }
        let flg = input[pos];
        pos += 1;
        // mtime(4) + xfl(1) + os(1)
        if pos + 6 > input.len() {
            return Err("unexpected EOF".to_string());
        }
        pos += 6;
        if flg & 0x04 != 0 {
            // FEXTRA
            if pos + 2 > input.len() {
                return Err("unexpected EOF".to_string());
            }
            let xlen = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
            pos += 2;
            if pos + xlen > input.len() {
                return Err("unexpected EOF".to_string());
            }
            pos += xlen;
        }
        if flg & 0x08 != 0 {
            // FNAME：null 结尾
            loop {
                if pos >= input.len() {
                    return Err("unexpected EOF".to_string());
                }
                let c = input[pos];
                pos += 1;
                if c == 0 {
                    break;
                }
            }
        }
        if flg & 0x10 != 0 {
            // FCOMMENT：null 结尾
            loop {
                if pos >= input.len() {
                    return Err("unexpected EOF".to_string());
                }
                let c = input[pos];
                pos += 1;
                if c == 0 {
                    break;
                }
            }
        }
        if flg & 0x02 != 0 {
            // FHCRC：header CRC16（crc32 低 16 位）
            if pos + 2 > input.len() {
                return Err("unexpected EOF".to_string());
            }
            let sum = crc32(&input[..pos]) as u16;
            let stored = u16::from_le_bytes([input[pos], input[pos + 1]]);
            pos += 2;
            if sum != stored {
                return Err("gzip: invalid header".to_string());
            }
        }
        // deflate 主体
        let (member_out, end_pos) = inflate(&input[pos..], max_out - out.len())?;
        out.extend_from_slice(&member_out);
        pos += end_pos;
        // footer：CRC32 + ISIZE
        if pos + 8 > input.len() {
            return Err("unexpected EOF".to_string());
        }
        let crc_stored = u32::from_le_bytes(input[pos..pos + 4].try_into().unwrap());
        let isize_stored = u32::from_le_bytes(input[pos + 4..pos + 8].try_into().unwrap());
        pos += 8;
        if crc32(&member_out) != crc_stored || (member_out.len() as u32) != isize_stored {
            return Err("gzip: invalid checksum".to_string());
        }
        // 多成员：紧跟下一个 1f 8b 才继续
        if pos + 2 > input.len() || input[pos] != 0x1f || input[pos + 1] != 0x8b {
            break;
        }
    }
    Ok(out)
}

// ---------- JSON 序列化（Go json.Marshal 口径） ----------

/// Go json.Marshal(any)：map 键排序（去重取最后）、json.Number 字面量、HTML 转义。
fn marshal_node(n: &Node) -> String {
    match n.kind {
        Kind::Null => "null".to_string(),
        Kind::Bool => if n.bool_val { "true" } else { "false" }.to_string(),
        Kind::Number => n.lit.clone(),
        Kind::String => go_quote(&n.str_val),
        Kind::Array => {
            let items: Vec<String> = n.arr.iter().map(marshal_node).collect();
            format!("[{}]", items.join(","))
        }
        Kind::Object => {
            // Go map 解码重复键后者覆盖；键按字节序排序
            let mut keys: Vec<&String> = Vec::with_capacity(n.obj.len());
            for (k, _) in &n.obj {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
            keys.sort();
            let items: Vec<String> = keys
                .iter()
                .map(|k| {
                    // 取该键最后一次出现的值
                    let mut last: Option<&Node> = None;
                    for (k2, v2) in &n.obj {
                        if k2 == *k {
                            last = Some(v2);
                        }
                    }
                    format!("{}:{}", go_quote(k), marshal_node(last.unwrap()))
                })
                .collect();
            format!("{{{}}}", items.join(","))
        }
    }
}

// ---------- 响应解码 ----------

/// Go: huangdouDecode（provider_huangdou.go:505）——JSON 直出或 AES+gzip。
fn huangdou_decode(blob: &[u8], key: &[u8]) -> Result<Node, String> {
    if blob.len() > PROVIDER_MAX_BODY_BYTES {
        return Err("黄豆响应过大".to_string());
    }
    if let Ok(node) = parse(blob) {
        return Ok(node);
    }
    if blob.len() < 32 {
        return Err("huangdou response too short".to_string());
    }
    let plain = match aes_cbc_decrypt(&blob[16..], key, &blob[..16]) {
        Ok(p) => p,
        Err(AesFail::Panic(msg)) => return Err(msg),
        Err(AesFail::Err(msg)) => return Err(msg),
    };
    let plain = if plain.len() >= 2 && plain[0] == 0x1f && plain[1] == 0x8b {
        gzip_decode(&plain, PROVIDER_MAX_BODY_BYTES + 1)?
    } else {
        plain
    };
    if plain.len() > PROVIDER_MAX_BODY_BYTES {
        return Err("黄豆解压后响应过大".to_string());
    }
    parse(&plain).map_err(|_| "黄豆响应格式异常".to_string())
}

/// Port of `PortHuangdouDecode`：blob/key hex 传入，输出 Go json.Marshal 口径。
pub fn port_huangdou_decode(blob_hex: String, key_hex: String) -> Result<String, String> {
    // Go 包装层所有错误（hex 解码 / huangdouDecode / json.Marshal）都转
    // "ERR:"+err 普通返回（非 panic）
    let blob = match hex_decode_go(&blob_hex) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let key = match hex_decode_go(&key_hex) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let decoded = match huangdou_decode(&blob, &key) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    Ok(marshal_node(&decoded))
}

// ---------- data / list 提取 ----------

/// Port of `PortHuangdouDataMap`：m["data"] 为对象则取之，否则整个 m（非对象 → null）。
pub fn port_huangdou_data_map(v_json: String) -> Result<String, String> {
    match parse(v_json.as_bytes()) {
        Ok(node) if node.kind == Kind::Object => {
            let data = obj_get(&node, "data").filter(|d| d.kind == Kind::Object);
            Ok(match data {
                Some(d) => marshal_node(d),
                None => marshal_node(&node),
            })
        }
        _ => Ok("null".to_string()),
    }
}

/// Go: huangdouList —— 数组取对象元素；对象递归 list/items/data（非空才收）。
fn huangdou_list(v: &Node) -> Option<Vec<&Node>> {
    match v.kind {
        Kind::Array => Some(v.arr.iter().filter(|n| n.kind == Kind::Object).collect()),
        Kind::Object => {
            for key in ["list", "items", "data"] {
                if let Some(child) = obj_get(v, key)
                    && let Some(list) = huangdou_list(child)
                    && !list.is_empty()
                {
                    return Some(list);
                }
            }
            None
        }
        _ => None,
    }
}

/// Port of `PortHuangdouList`：nil → "null"，空数组 → "[]"。
pub fn port_huangdou_list(v_json: String) -> Result<String, String> {
    match parse(v_json.as_bytes()) {
        Ok(node) => match huangdou_list(&node) {
            Some(list) => {
                let items: Vec<String> = list.iter().map(|n| marshal_node(n)).collect();
                Ok(format!("[{}]", items.join(",")))
            }
            None => Ok("null".to_string()),
        },
        Err(_) => Ok("null".to_string()),
    }
}

// ---------- atoi 兜底 ----------

/// Port of `PortHuangdouAtoiDefault`：strconv.Atoi 失败（含溢出）落 fallback。
pub fn port_huangdou_atoi_default(s: String, fallback: i64) -> Result<i64, String> {
    let t = go_trim(&s);
    let (neg, digits) = match t.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return Ok(fallback);
    }
    // 手工解析 i64（溢出按 Go Atoi 报错 → fallback）
    let mut acc: i64 = 0;
    for c in digits.bytes() {
        let d = (c - b'0') as i64;
        acc = match acc.checked_mul(10).and_then(|v| v.checked_add(d)) {
            Some(v) => v,
            None => return Ok(fallback),
        };
    }
    Ok(if neg { -acc } else { acc })
}
