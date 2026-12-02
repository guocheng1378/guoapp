#![forbid(unsafe_code)]

//! `core/app_webdav_backup.go` WebDAV 备份纯函数集群的 Rust 移植。
//! 语义逐行对齐 Go：回环判断（net.ParseIP + IsLoopback）、父目录逐级 URL
//! （url.Parse + path.Dir + 逐段拼接）、确定性封套加解密（PBKDF2-HMAC-SHA256
//! 200000 轮派生 32 字节密钥 + AES-256-GCM，AAD 为信封头）与信封头常量。

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use go_compat::stdlib::url_parse;
use pbkdf2::pbkdf2_hmac;
use serde_json::{Value, json};
use sha2::Sha256;

// ---------- Go 常量（app_webdav_backup.go） ----------

const WEBDAV_BACKUP_MAGIC: &[u8] = b"DJBK";
const WEBDAV_BACKUP_VERSION: u8 = 1;
const WEBDAV_SALT_LEN: usize = 16;
const WEBDAV_NONCE_LEN: usize = 12;
const WEBDAV_ITERATIONS: u32 = 200_000;

// ---------- base64（Go encoding/base64 StdEncoding 语义） ----------

/// Go base64 字符表值；非法字符返回 None。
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

/// Go base64.StdEncoding.DecodeString：跳过 \r\n；要求 padding 且整组。
fn b64_decode(s: &str) -> Result<Vec<u8>, ()> {
    let chars: Vec<u8> = s.bytes().filter(|&b| b != b'\r' && b != b'\n').collect();
    let n = chars.len();
    let mut out = Vec::with_capacity(n / 4 * 3 + 3);
    let mut i = 0usize;
    while i < n {
        let rem = n - i;
        if rem < 4 {
            return Err(()); // StdEncoding 尾组必须带 padding 凑满 4
        }
        let q = &chars[i..i + 4];
        match q.iter().position(|&c| c == b'=') {
            None => {
                let v0 = b64_val(q[0]).ok_or(())?;
                let v1 = b64_val(q[1]).ok_or(())?;
                let v2 = b64_val(q[2]).ok_or(())?;
                let v3 = b64_val(q[3]).ok_or(())?;
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
                out.push((v2 << 6) | v3);
            }
            Some(2) => {
                // "xx=="：2 字节组，padding 只能在末尾
                if q[3] != b'=' || i + 4 != n {
                    return Err(());
                }
                let v0 = b64_val(q[0]).ok_or(())?;
                let v1 = b64_val(q[1]).ok_or(())?;
                out.push((v0 << 2) | (v1 >> 4));
            }
            Some(3) => {
                // "xxx="：1 字节组
                if i + 4 != n {
                    return Err(());
                }
                let v0 = b64_val(q[0]).ok_or(())?;
                let v1 = b64_val(q[1]).ok_or(())?;
                let v2 = b64_val(q[2]).ok_or(())?;
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
            }
            Some(_) => return Err(()), // "=" 出现在第 2 位非法
        }
        i += 4;
    }
    Ok(out)
}

/// Go base64.StdEncoding.EncodeToString。
fn b64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

// ---------- hex（Go encoding/hex 语义） ----------

/// Go hex.DecodeString：成对解析，hex.Decode 收尾奇数长度报错。
fn hex_decode(s: &str) -> Result<Vec<u8>, ()> {
    fn v(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return Err(());
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks(2) {
        out.push((v(pair[0]).ok_or(())? << 4) | v(pair[1]).ok_or(())?);
    }
    Ok(out)
}

// ---------- net.ParseIP + IsLoopback（webdavLoopbackHost） ----------

/// Go net.parseIPv4Fields（点分四段，无前导零，每段 0-255）。
fn parse_ipv4_bytes(s: &[u8]) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut rest = s;
    for (idx, slot) in out.iter_mut().enumerate() {
        let mut off = 0usize;
        let mut acc: u32 = 0;
        while off < rest.len() && rest[off].is_ascii_digit() {
            acc = acc * 10 + (rest[off] - b'0') as u32;
            if acc > 255 {
                return None;
            }
            off += 1;
        }
        if off == 0 {
            return None; // 段至少一位
        }
        if off > 1 && rest[0] == b'0' {
            return None; // Go 1.17+ 拒绝前导零
        }
        *slot = acc as u8;
        rest = &rest[off..];
        if idx < 3 {
            if rest.is_empty() || rest[0] != b'.' {
                return None;
            }
            rest = &rest[1..];
        }
    }
    if !rest.is_empty() {
        return None;
    }
    Some(out)
}

/// Go net.parseIPv6：解析为 16 字节；不接受 zone（ParseIP 语义）。
fn parse_ipv6_bytes(s: &[u8]) -> Option<[u8; 16]> {
    let mut ip = [0u8; 16];
    let mut s = s;
    let mut ellipsis: i64 = -1; // "::" 展开位置（字节下标）
    let mut i = 0usize; // 已填充字节数
    if s.len() >= 2 && s[0] == b':' && s[1] == b':' {
        ellipsis = 0;
        s = &s[2..];
        if s.is_empty() {
            return Some(ip); // 未指定地址 ::
        }
    }
    while i < 16 {
        let mut off = 0usize;
        let mut acc: u32 = 0;
        while off < s.len() {
            let c = s[off];
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a' + 10) as u32,
                b'A'..=b'F' => (c - b'A' + 10) as u32,
                _ => break,
            };
            acc = (acc << 4) + d;
            if off > 3 || acc > 0xFFFF {
                return None; // 组最多 4 位十六进制
            }
            off += 1;
        }
        if off == 0 {
            return None; // 组至少一位
        }
        if off < s.len() && s[off] == b'.' {
            // 尾嵌 IPv4（严格点分四段）
            if ellipsis < 0 && i != 12 {
                return None;
            }
            if i + 4 > 16 {
                return None;
            }
            let v4 = parse_ipv4_bytes(s)?;
            ip[i..i + 4].copy_from_slice(&v4);
            i += 4;
            // parse_ipv4_bytes 校验整个剩余串，成功即全部消费
            // （与 Go parseIPv4Fields 返回消费长度后 s=s[off:] 置空一致）
            s = &[];
            break;
        }
        ip[i] = (acc >> 8) as u8;
        ip[i + 1] = acc as u8;
        i += 2;
        s = &s[off..];
        if s.is_empty() {
            break;
        }
        if s[0] != b':' {
            return None; // 组间只允许单个冒号
        }
        s = &s[1..];
        if s.is_empty() {
            return None; // 冒号后必须有内容
        }
        if s[0] == b':' {
            if ellipsis >= 0 {
                return None; // 多个 ::
            }
            ellipsis = i as i64;
            s = &s[1..];
            if s.is_empty() {
                break;
            }
        }
    }
    if !s.is_empty() {
        return None; // 残留未消费
    }
    if i < 16 {
        if ellipsis < 0 {
            return None; // 位数不足且无 ::
        }
        // :: 展开：把 ellipsis 之后的字节移到末尾，中间补零
        let n = i - ellipsis as usize;
        for k in 0..n {
            ip[16 - n + k] = ip[ellipsis as usize + k];
        }
        ip[ellipsis as usize..16 - n].fill(0);
    } else if ellipsis >= 0 {
        return None; // :: 必须至少展开一组零
    }
    Some(ip)
}

/// Go net.ParseIP + IsLoopback：IPv4 看 127/8，IPv6 看是否为 ::1；
/// IPv4 映射形式（::ffff:a.b.c.d）按 To4 判定。
fn parse_ip_is_loopback(host: &str) -> bool {
    let b = host.as_bytes();
    if let Some(v4) = parse_ipv4_bytes(b) {
        return v4[0] == 127;
    }
    if let Some(v6) = parse_ipv6_bytes(b) {
        // To4()：仅 IPv4 映射形式（前 10 字节零 + ff:ff）转回 IPv4 判定
        if v6[..10].iter().all(|&x| x == 0) && v6[10] == 0xff && v6[11] == 0xff {
            return v6[12] == 127;
        }
        return v6 == [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    }
    false
}

// ---------- path.Dir（Go path 包语义） ----------

/// Go path.Clean：纯词法清理，保留尾斜杠语义由 Dir 调用方处理。
fn path_clean(p: &[u8]) -> Vec<u8> {
    if p.is_empty() {
        return b".".to_vec();
    }
    let rooted = p[0] == b'/';
    let mut out: Vec<u8> = Vec::with_capacity(p.len());
    let mut r = p;
    let mut dotdot = 0usize;
    if rooted {
        out.push(b'/');
        r = &r[1..];
        dotdot = 1;
    }
    while !r.is_empty() {
        if r[0] == b'/' {
            r = &r[1..];
        } else if r[0] == b'.' && (r.len() == 1 || r[1] == b'/') {
            r = if r.len() == 1 { &r[1..] } else { &r[2..] };
        } else if r.len() >= 2 && r[0] == b'.' && r[1] == b'.' && (r.len() == 2 || r[2] == b'/') {
            r = if r.len() == 2 { &r[2..] } else { &r[3..] };
            if out.len() > dotdot {
                // 回退到上一个分隔符
                let last = out[..out.len() - 1]
                    .iter()
                    .rposition(|&c| c == b'/')
                    .map(|x| x + 1)
                    .unwrap_or(0);
                out.truncate(last.max(dotdot));
            } else if !rooted {
                if out.is_empty() {
                    out.push(b'.');
                }
                out.push(b'/');
                out.extend_from_slice(b"..");
                dotdot = out.len();
            }
        } else {
            if (rooted && out.len() != 1) || (!rooted && !out.is_empty()) {
                out.push(b'/');
            }
            let seg_end = r.iter().position(|&c| c == b'/').unwrap_or(r.len());
            out.extend_from_slice(&r[..seg_end]);
            r = &r[seg_end..];
        }
    }
    if out.is_empty() {
        out.push(b'.');
    }
    out
}

/// Go path.Dir：Split 取目录部分再 Clean。
fn path_dir(p: &[u8]) -> Vec<u8> {
    // Split：最后一个 '/' 之前（含）为目录部分
    let i = p.iter().rposition(|&c| c == b'/');
    let dir = match i {
        Some(x) => &p[..x + 1],
        None => b"",
    };
    path_clean(dir)
}

// ---------- webdavLoopbackHost ----------

/// webdavLoopbackHost：本机回环判断（明文 http 的唯一豁免）。
fn impl_port_webdav_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    parse_ip_is_loopback(host)
}

// ---------- webdavParentDirs ----------

/// webdavParentDirs：文件 URL 从主机根到父目录的逐级 URL（best-effort）。
/// nil 切片序列化为 JSON null（与 Go json.Marshal 一致）。
fn impl_port_webdav_parent_dirs(raw_url: &str) -> String {
    let u = match url_parse(raw_url) {
        Ok(u) => u,
        Err(()) => return "null".to_string(),
    };
    if u.host.is_empty() || (u.scheme != "http" && u.scheme != "https") {
        return "null".to_string();
    }
    let dir = path_dir(&u.escaped_path());
    if dir == b"/" || dir == b"." {
        return "null".to_string();
    }
    // Go: acc := u.Scheme + "://" + u.Host（Host 为字符串，非法 UTF-8 按
    // JSON 序列化替换规则处理）
    let mut acc = format!("{}://{}", u.scheme, String::from_utf8_lossy(&u.host));
    let mut out: Vec<String> = Vec::new();
    let trimmed: Vec<u8> = dir
        .iter()
        .copied()
        .skip_while(|&c| c == b'/')
        .collect::<Vec<u8>>()
        .into_iter()
        .rev()
        .skip_while(|&c| c == b'/')
        .collect::<Vec<u8>>()
        .into_iter()
        .rev()
        .collect();
    for seg in trimmed.split(|&c| c == b'/') {
        if seg.is_empty() {
            continue;
        }
        acc.push('/');
        acc.push_str(&String::from_utf8_lossy(seg));
        out.push(acc.clone());
    }
    json!(out).to_string()
}

// ---------- webdavSeal（确定性变体）/ webdavOpen ----------

/// PBKDF2-HMAC-SHA256 派生 32 字节密钥（对齐 crypto/pbkdf2.Key 调用）。
fn derive_key(password: &str, salt: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, WEBDAV_ITERATIONS, &mut key);
    key
}

/// webdavCipher：AES-256-GCM 实例（key 32 字节）。
fn webdav_cipher(key: &[u8; 32]) -> Aes256Gcm {
    Aes256Gcm::new(key.into())
}

/// webdavEnvelopeHead：信封头（magic + version）。
fn webdav_envelope_head() -> Vec<u8> {
    let mut head = WEBDAV_BACKUP_MAGIC.to_vec();
    head.push(WEBDAV_BACKUP_VERSION);
    head
}

/// webdavSeal 确定性变体：盐与 nonce 由入参注入，其余与原函数一致。
/// 返回 base64 信封；包装层约定错误前缀 "ERR:"。
fn impl_port_webdav_seal(
    plain_b64: &str,
    password: &str,
    salt_hex: &str,
    nonce_hex: &str,
) -> String {
    let plain = match b64_decode(plain_b64) {
        Ok(v) => v,
        Err(()) => return "ERR:illegal base64 data".to_string(),
    };
    let salt = match hex_decode(salt_hex) {
        Ok(v) => v,
        Err(()) => return "ERR:illegal hex data".to_string(),
    };
    let nonce = match hex_decode(nonce_hex) {
        Ok(v) => v,
        Err(()) => return "ERR:illegal hex data".to_string(),
    };
    if salt.len() != WEBDAV_SALT_LEN {
        return "ERR:salt must be 16 bytes".to_string();
    }
    if nonce.len() != WEBDAV_NONCE_LEN {
        return "ERR:nonce must be 12 bytes".to_string();
    }
    let key = derive_key(password, &salt);
    let gcm = webdav_cipher(&key);
    let head = webdav_envelope_head();
    let mut out = head.clone();
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    // Go gcm.Seal(out, nonce, plain, head)：密文追加在 out 之后，AAD=head
    let ct = gcm.encrypt(
        Nonce::from_slice(&nonce),
        Payload {
            msg: &plain,
            aad: &head,
        },
    );
    match ct {
        Ok(mut c) => {
            out.append(&mut c);
            b64_encode(&out)
        }
        Err(_) => "ERR:encrypt failed".to_string(), // 原函数路径：gcm.Seal 不返回错误
    }
}

/// webdavOpen：信封校验 + PBKDF2 派生 + AES-256-GCM 解密。
/// 错误信息与 Go 原函数逐字一致（含全角括号）。
fn impl_port_webdav_open(envelope: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let header = 4 + 1 + WEBDAV_SALT_LEN + WEBDAV_NONCE_LEN;
    if envelope.len() < header + 16 {
        return Err("云端内容不是有效的备份文件".to_string());
    }
    if &envelope[..4] != WEBDAV_BACKUP_MAGIC {
        return Err("云端内容不是本应用生成的备份文件".to_string());
    }
    if envelope[4] != WEBDAV_BACKUP_VERSION {
        return Err(format!("备份信封版本不受支持（v{}）", envelope[4]));
    }
    let salt = &envelope[5..5 + WEBDAV_SALT_LEN];
    let nonce = &envelope[5 + WEBDAV_SALT_LEN..header];
    let key = derive_key(password, salt);
    let gcm = webdav_cipher(&key);
    // Go gcm.Open(nil, nonce, envelope[header:], envelope[:5])：AAD 为信封头
    gcm.decrypt(
        Nonce::from_slice(nonce),
        Payload {
            msg: &envelope[header..],
            aad: &envelope[..5],
        },
    )
    .map_err(|_| "备份密码不正确，或备份文件已损坏".to_string())
}

/// PortWebdavOpen 包装：base64 解码失败为包装层约定，成功返回明文 base64。
fn port_webdav_open_b64(envelope_b64: &str, password: &str) -> String {
    let envelope = match b64_decode(envelope_b64) {
        Ok(v) => v,
        Err(()) => return "ERR:illegal base64 data".to_string(),
    };
    match impl_port_webdav_open(&envelope, password) {
        Ok(plain) => b64_encode(&plain),
        Err(e) => format!("ERR:{e}"),
    }
}

// ---------- rust-anything 导出入口 ----------

/// PortWebdavLoopbackHost：回环判断录制入口。
pub fn port_webdav_loopback_host(host: String) -> Result<Value, String> {
    Ok(json!(impl_port_webdav_loopback_host(&host)))
}

/// PortWebdavParentDirs：父目录逐级 URL（JSON 数组或 null）。
pub fn port_webdav_parent_dirs(raw_url: String) -> Result<Value, String> {
    Ok(json!(impl_port_webdav_parent_dirs(&raw_url)))
}

/// PortWebdavSeal：确定性封套（注入盐与 nonce），返回 base64 信封。
pub fn port_webdav_seal(
    plain_b64: String,
    password: String,
    salt_hex: String,
    nonce_hex: String,
) -> Result<Value, String> {
    Ok(json!(impl_port_webdav_seal(
        &plain_b64, &password, &salt_hex, &nonce_hex
    )))
}

/// PortWebdavOpen：封套 base64 入，明文 base64 出，错误原样返回。
pub fn port_webdav_open(envelope_b64: String, password: String) -> Result<Value, String> {
    Ok(json!(port_webdav_open_b64(&envelope_b64, &password)))
}

/// PortWebdavEnvelopeHead：信封头 base64。
pub fn port_webdav_envelope_head() -> Result<String, String> {
    Ok(b64_encode(&webdav_envelope_head()))
}
