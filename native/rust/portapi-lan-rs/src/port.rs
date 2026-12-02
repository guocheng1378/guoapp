//! `core/app_lan.go` 局域网地址纯函数集群的 Rust 移植（第 56 单元）。
//!
//! 覆盖：nativeLANPrivate / nativeLANShareableAddress / nativeLANAddress /
//! nativeLANFingerprint / nativeLANValidateConfig。
//! 范围说明：nativeLANRandom 输出非确定（crypto/rand），无法参与录制 diff，
//! 末尾提供等价实现但不导出；证书生成与内置 TLS 服务器依赖 x509/tls/http，跳过。
//!
//! 语义对齐要点（均按 Go 1.27 标准库源码逐行移植）：
//! - net.ParseIP = netip.ParseAddr 且拒绝 zone（含 '%' 一律无效）；
//! - net.IP 分类方法先走 To4（仅 IPv4 映射 ::ffff:a.b.c.d 命中，::a.b.c.d 不算）；
//! - SplitHostPort/JoinHostPort/Atoi 按 net/ipsock.go 与 strconv 原语义；
//! - nativeLANValidateConfig 的配置解码按 encoding/json 结构体语义
//!   （标签精确匹配优先、大小写不敏感兜底、文档序后者覆盖、类型不符报错）。

#![forbid(unsafe_code)]

use serde_json::{Value, json};

use portapi_build_rs::port::port_native_source_available;

// ---------- Go net.ParseIP 移植 ----------

/// Go parseIPv4Fields：四段点分十进制，拒绝前导零（Go 1.17+）、>255、
/// 空段、多余段与非法字符。
fn parse_ipv4_fields(s: &[u8]) -> Option<[u8; 4]> {
    let mut fields = [0u8; 4];
    let mut pos = 0usize;
    let mut val: u32 = 0;
    let mut dig_len = 0usize; // 当前八位组的位数
    for (i, &c) in s.iter().enumerate() {
        if c.is_ascii_digit() {
            // "01" 这类前导零直接拒绝（digLen==1 且 val==0）
            if dig_len == 1 && val == 0 {
                return None;
            }
            val = val * 10 + (c - b'0') as u32;
            dig_len += 1;
            if val > 255 {
                return None;
            }
        } else if c == b'.' {
            // .1.2.3 / 1.2.3. / 1..2.3 均非法
            if i == 0 || i == s.len() - 1 || s[i - 1] == b'.' {
                return None;
            }
            // 1.2.3.4.5 五段非法
            if pos == 3 {
                return None;
            }
            fields[pos] = val as u8;
            pos += 1;
            val = 0;
            dig_len = 0;
        } else {
            return None;
        }
    }
    if pos < 3 {
        return None; // 不足四段
    }
    fields[3] = val as u8;
    Some(fields)
}

/// Go parseIPv6：十六进制组 + :: 展开 + 末尾内嵌 IPv4。
/// 调用方已保证无 zone（ParseIP 拒绝 zone）。
fn parse_ipv6(input: &[u8]) -> Option<[u8; 16]> {
    let mut ip = [0u8; 16];
    let mut ellipsis: i32 = -1; // :: 的展开位置
    let mut rest: &[u8] = input;

    // 可能的前导 ::
    if rest.len() >= 2 && rest[0] == b':' && rest[1] == b':' {
        ellipsis = 0;
        rest = &rest[2..];
        if rest.is_empty() {
            return Some(ip); // 纯 "::" 即未指定地址
        }
    }

    let mut i = 0usize;
    while i < 16 {
        // 解析一个十六进制组：最多 4 位、值 <= 0xFFFF
        let mut off = 0usize;
        let mut acc: u32 = 0;
        while off < rest.len() {
            let c = rest[off];
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a' + 10) as u32,
                b'A'..=b'F' => (c - b'A' + 10) as u32,
                _ => break,
            };
            acc = (acc << 4) + d;
            if off > 3 {
                return None; // 组超过 4 位
            }
            if acc > 0xFFFF {
                return None; // 组溢出
            }
            off += 1;
        }
        if off == 0 {
            return None; // 组至少一位
        }

        // 后跟 '.'：可能是末尾内嵌 IPv4
        if off < rest.len() && rest[off] == b'.' {
            // 无 :: 时内嵌 IPv4 只能占据最后两段（i==12）
            if ellipsis < 0 && i != 12 {
                return None;
            }
            if i + 4 > 16 {
                return None; // 放不下
            }
            // Go 侧从原串切片解析剩余部分，此处 rest 即剩余串
            let fields = parse_ipv4_fields(rest)?;
            ip[i..i + 4].copy_from_slice(&fields);
            rest = &rest[rest.len()..]; // 内嵌 IPv4 消费整个剩余串
            i += 4;
            break;
        }

        // 保存 16 位组
        ip[i] = (acc >> 8) as u8;
        ip[i + 1] = acc as u8;
        i += 2;

        rest = &rest[off..];
        if rest.is_empty() {
            break;
        }
        // 必须后跟冒号
        if rest[0] != b':' {
            return None;
        }
        if rest.len() == 1 {
            return None; // 冒号后必须有更多字符
        }
        rest = &rest[1..];

        // 寻找 ::
        if rest[0] == b':' {
            if ellipsis >= 0 {
                return None; // 多个 ::
            }
            ellipsis = i as i32;
            rest = &rest[1..];
            if rest.is_empty() {
                break; // :: 可在结尾
            }
        }
    }

    if !rest.is_empty() {
        return None; // 尾部垃圾
    }

    if i < 16 {
        // 位数不足时必须有过 :: 才能展开
        let ellipsis: usize = if ellipsis < 0 {
            return None;
        } else {
            ellipsis as usize
        };
        let n = 16 - i;
        // 右移已解析部分，腾出零段
        let mut j = i as i64 - 1;
        while j >= ellipsis as i64 {
            ip[j as usize + n] = ip[j as usize];
            j -= 1;
        }
        ip[ellipsis..ellipsis + n].fill(0);
    } else if ellipsis >= 0 {
        // :: 至少要展开一个零组
        return None;
    }
    Some(ip)
}

/// Go net.ParseIP：按首个 '.' / ':' 分派，含 '%'（zone）一律无效。
fn parse_ip(s: &str) -> Option<[u8; 16]> {
    for &c in s.as_bytes() {
        match c {
            b'.' => return parse_ipv4_fields(s.as_bytes()).map(|f| v4_to_16(&f)),
            b':' => return parse_ipv6(s.as_bytes()),
            b'%' => return None,
            _ => {}
        }
    }
    None
}

/// IPv4 四字节转 Go 16 字节 IPv4 映射表示。
fn v4_to_16(f: &[u8; 4]) -> [u8; 16] {
    let mut ip = [0u8; 16];
    ip[10] = 0xff;
    ip[11] = 0xff;
    ip[12..16].copy_from_slice(f);
    ip
}

// ---------- Go net.IP 分类方法移植 ----------

/// Go IP.To4：仅 4 字节或 IPv4 映射（前 10 字节全零 + ff:ff）命中；
/// "::a.b.c.d"（无 ffff 前缀）不算。
fn to4(ip: &[u8; 16]) -> Option<[u8; 4]> {
    if ip[0..10].iter().all(|&b| b == 0) && ip[10] == 0xff && ip[11] == 0xff {
        Some([ip[12], ip[13], ip[14], ip[15]])
    } else {
        None
    }
}

/// Go IP.IsLoopback：IPv4 127/8；IPv6 ::1。
fn is_loopback(ip: &[u8; 16]) -> bool {
    match to4(ip) {
        Some(v) => v[0] == 127,
        None => ip[..15].iter().all(|&b| b == 0) && ip[15] == 1,
    }
}

/// Go IP.IsPrivate：IPv4 10/8、172.16/12、192.168/16；IPv6 fc00::/7。
fn is_private(ip: &[u8; 16]) -> bool {
    match to4(ip) {
        Some(v) => v[0] == 10 || (v[0] == 172 && v[1] & 0xf0 == 16) || (v[0] == 192 && v[1] == 168),
        None => ip[0] & 0xfe == 0xfc, // fc00::/7 含 fc 与 fd 前缀
    }
}

/// Go IP.IsLinkLocalUnicast：IPv4 169.254/16；IPv6 fe80::/10。
fn is_link_local_unicast(ip: &[u8; 16]) -> bool {
    match to4(ip) {
        Some(v) => v[0] == 169 && v[1] == 254,
        None => ip[0] == 0xfe && ip[1] & 0xc0 == 0x80,
    }
}

// ---------- Go strings / net / strconv 移植 ----------

/// Go strings.Trim(s, "[]")：按字节裁剪（cutset 为 ASCII，UTF-8 安全）。
fn trim_brackets(s: &str) -> &str {
    let b = s.as_bytes();
    let mut start = 0;
    let mut end = b.len();
    while start < end && (b[start] == b'[' || b[start] == b']') {
        start += 1;
    }
    while end > start && (b[end - 1] == b'[' || b[end - 1] == b']') {
        end -= 1;
    }
    std::str::from_utf8(&b[start..end]).unwrap_or(s)
}

/// Go net.SplitHostPort：仅返回成败（host, port），错误文案由调用方固定。
fn split_host_port(hostport: &str) -> Option<(String, String)> {
    let hp = hostport.as_bytes();
    // 端口在最后一个冒号之后
    let i = hp.iter().rposition(|&c| c == b':')?;

    let host;
    let (j, k);
    if hp[0] == b'[' {
        // 第一个 ']' 必须紧邻最后一个 ':'
        let end = hp.iter().position(|&c| c == b']')?;
        if end + 1 == hp.len() {
            return None; // 缺端口
        }
        if end + 1 != i {
            // ']' 后不是冒号，或冒号不是最后一个
            if hp[end + 1] == b':' {
                return None; // 冒号过多
            }
            return None; // 缺端口
        }
        host = String::from_utf8_lossy(&hp[1..end]).into_owned();
        j = 1;
        k = end + 1;
    } else {
        host = String::from_utf8_lossy(&hp[..i]).into_owned();
        if host.contains(':') {
            return None; // 冒号过多
        }
        j = 0;
        k = 0;
    }
    if hp[j..].contains(&b'[') {
        return None; // 意外的 '['
    }
    if hp[k..].contains(&b']') {
        return None; // 意外的 ']'
    }
    let port = String::from_utf8_lossy(&hp[i + 1..]).into_owned();
    Some((host, port))
}

/// Go net.JoinHostPort：host 含冒号视为 IPv6 字面量加方括号。
fn join_host_port(host: &str, port: &str) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Go strconv.Atoi：可选正负号 + 全数字，i64 范围内返回值，否则 None。
fn go_atoi(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let mut idx = 0usize;
    let neg = match b.first() {
        Some(b'+') => {
            idx = 1;
            false
        }
        Some(b'-') => {
            idx = 1;
            true
        }
        _ => false,
    };
    let digits = &b[idx..];
    if digits.is_empty() {
        return None;
    }
    let mut val: i128 = 0;
    for &c in digits {
        if !c.is_ascii_digit() {
            return None;
        }
        val = val * 10 + (c - b'0') as i128;
        if val > i64::MAX as i128 + 1 {
            return None; // 超范围（Go Atoi 报 range 错误）
        }
    }
    if neg {
        val = -val;
    }
    if val > i64::MAX as i128 || val < i64::MIN as i128 {
        return None;
    }
    Some(val as i64)
}

// ---------- app_lan.go 函数移植 ----------

/// Go strings.Cut(s, "%") 的前半段：首个 '%' 之前的部分。
fn cut_before_percent(s: &str) -> &str {
    match s.find('%') {
        Some(pos) => &s[..pos],
        None => s,
    }
}

/// nativeLANPrivate 内核：剥方括号与 zone 后，IP 须为私网 / 链路本地 / 环回。
fn native_lan_private_str(host: &str) -> bool {
    let trimmed = trim_brackets(host);
    let cut = cut_before_percent(trimmed);
    match parse_ip(cut) {
        Some(ip) => is_private(&ip) || is_link_local_unicast(&ip) || is_loopback(&ip),
        None => false,
    }
}

/// nativeLANPrivate 公开包装：String 入参，供生成的桥接分发调用。
pub fn native_lan_private(host: String) -> bool {
    native_lan_private_str(&host)
}

/// nativeLANShareableAddress：IPv4 或非链路本地单播可共享；
/// Go 侧 nil IP（解析失败）的零值行为返回 true。
fn native_lan_shareable_address(ip: Option<&[u8; 16]>) -> bool {
    match ip {
        Some(ip) => to4(ip).is_some() || !is_link_local_unicast(ip),
        None => true,
    }
}

/// nativeLANAddress 的固定错误文案。
const LAN_ADDR_ERR: &str = "请输入局域网 IP 与端口，例如 192.168.1.8:53120";

/// nativeLANAddress：host:port 拆分 + 端口范围 + 私网校验 + JoinHostPort 回拼。
fn native_lan_address(address: &str) -> Result<String, &'static str> {
    let Some((host, port)) = split_host_port(address) else {
        return Err(LAN_ADDR_ERR);
    };
    let Some(number) = go_atoi(&port) else {
        return Err(LAN_ADDR_ERR);
    };
    if !(1..=65535).contains(&number) || !native_lan_private_str(&host) {
        return Err(LAN_ADDR_ERR);
    }
    Ok(join_host_port(&host, &port))
}

/// SHA-256 纯 Rust 实现（对齐 crypto/sha256，自 downloads/huangdou 单元复制）。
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

/// Go hex.DecodeString：偶数长度、hex 字符，否则 None。
fn go_hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
    }
    Some(out)
}

/// go-compat hex_encode：小写 hex（对齐 Go hex.EncodeToString）。
fn hex_encode(data: &[u8]) -> String {
    go_compat::gocrypto::hex_encode(data)
}

/// nativeLANFingerprint：证书 DER 的 sha256 hex（指纹只消费 cert.Raw）。
fn native_lan_fingerprint(raw: &[u8]) -> String {
    hex_encode(&sha256(raw))
}

// ---------- nativeLANConfig 解码（Go encoding/json 结构体语义） ----------

/// nativeLANConfig 的 Rust 侧结构（零值对齐 Go：空串 / nil 切片 / false）。
#[derive(Clone, Debug, Default)]
struct LanConfig {
    name: String,
    kind: String,
    account: String,
    user: String,
    sources: Vec<String>,
    auto_sync: bool,
}

/// Go strings.EqualFold 的近似实现（ASCII 大小写折叠 + Unicode 小写折叠）。
fn go_equal_fold(a: &str, b: &str) -> bool {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    ac.len() == bc.len()
        && ac
            .iter()
            .zip(bc.iter())
            .all(|(x, y)| x == y || x.to_lowercase().eq(y.to_lowercase()))
}

/// 按 Go encoding/json 结构体解码语义填充 LanConfig。
/// 标签精确匹配优先、大小写不敏感兜底、文档序后者覆盖、类型不符报错。
fn decode_lan_config(node: &go_compat::json::Node) -> Result<LanConfig, String> {
    let mut config = LanConfig::default();
    match node.kind {
        go_compat::json::Kind::Null => Ok(config), // null → 不动零值
        go_compat::json::Kind::Object => {
            // 字段表：(标签名, 赋值闭包)。文档序逐键处理，后者覆盖前者。
            for (key, val) in &node.obj {
                // 精确匹配优先，未命中再按大小写不敏感找第一个
                let tags = ["name", "kind", "account", "user", "sources", "autoSync"];
                let matched = if tags.contains(&key.as_str()) {
                    key.as_str()
                } else {
                    match tags.iter().find(|t| go_equal_fold(t, key)) {
                        Some(t) => *t,
                        None => continue, // 未知字段忽略
                    }
                };
                match matched {
                    "name" => config.name = take_string(val)?,
                    "kind" => config.kind = take_string(val)?,
                    "account" => config.account = take_string(val)?,
                    "user" => config.user = take_string(val)?,
                    "sources" => config.sources = take_sources(val)?,
                    "autoSync" => config.auto_sync = take_bool(val)?,
                    _ => unreachable!("字段表已穷举"),
                }
            }
            Ok(config)
        }
        _ => Err("ERR:json".to_string()), // 数组 / 数字 / 字符串 / 布尔进结构体均报错
    }
}

/// Go json → string 字段：字符串收下，null 跳过，其余报类型错。
fn take_string(val: &go_compat::json::Node) -> Result<String, String> {
    match val.kind {
        go_compat::json::Kind::String => Ok(val.str_val.clone()),
        go_compat::json::Kind::Null => Ok(String::new()), // null → 不动零值
        _ => Err("ERR:json".to_string()),
    }
}

/// Go json → bool 字段：布尔收下，null 跳过，其余报类型错。
fn take_bool(val: &go_compat::json::Node) -> Result<bool, String> {
    match val.kind {
        go_compat::json::Kind::Bool => Ok(val.bool_val),
        go_compat::json::Kind::Null => Ok(false), // null → 不动零值
        _ => Err("ERR:json".to_string()),
    }
}

/// Go json → []string 字段：数组逐元素收（null 元素为零值 ""），null 跳过。
fn take_sources(val: &go_compat::json::Node) -> Result<Vec<String>, String> {
    match val.kind {
        go_compat::json::Kind::Array => {
            let mut out = Vec::with_capacity(val.arr.len());
            for item in &val.arr {
                match item.kind {
                    go_compat::json::Kind::String => out.push(item.str_val.clone()),
                    go_compat::json::Kind::Null => out.push(String::new()),
                    _ => return Err("ERR:json".to_string()),
                }
            }
            Ok(out)
        }
        go_compat::json::Kind::Null => Ok(Vec::new()), // null → 不动零值
        _ => Err("ERR:json".to_string()),
    }
}

/// nativeLANValidateConfig：身份字段长度 / 站源注册表 / 种类白名单。
fn native_lan_validate_config(config: &LanConfig) -> Result<(), &'static str> {
    if go_trim_space(&config.name).is_empty()
        || config.name.len() > 240
        || config.user.len() > 240
        || !is_lan_id(&config.account)
        || config.sources.len() > 128
        || (config.kind != "phone" && config.kind != "computer" && config.kind != "tv")
    {
        return Err("设备互联配置无效");
    }
    let mut seen = std::collections::HashSet::new();
    for source in &config.sources {
        // 复用第 52 单元注册表：nativeSourceAvailable 语义
        if !port_native_source_available(source.clone())
            .unwrap_or(serde_json::Value::Bool(false))
            .as_bool()
            .unwrap_or(false)
            || seen.contains(source)
        {
            return Err("当前版本不包含此站源");
        }
        seen.insert(source.clone());
    }
    Ok(())
}

/// Go strings.TrimSpace：Unicode 空白裁剪（Rust trim 同为 White_Space 口径）。
fn go_trim_space(s: &str) -> &str {
    s.trim()
}

/// nativeLANID 正则 ^[a-f0-9]{32}$ 的等价判断。
fn is_lan_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

// ---------- 端口函数（rust-anything 桥接入口） ----------

/// PortLANPrivate：nativeLANPrivate 录制包装。
pub fn port_lan_private(host: String) -> Result<Value, String> {
    Ok(json!(native_lan_private_str(&host)))
}

/// PortLANShareableAddress：nativeLANShareableAddress 录制包装（入参 IP 文本）。
pub fn port_lan_shareable_address(host: String) -> Result<Value, String> {
    let ip = parse_ip(&host);
    Ok(json!(native_lan_shareable_address(ip.as_ref())))
}

/// PortLANAddress：nativeLANAddress 录制包装，成功回拼地址、失败回错误文案。
pub fn port_lan_address(address: String) -> Result<Value, String> {
    Ok(json!(match native_lan_address(&address) {
        Ok(out) => out,
        Err(msg) => msg.to_string(),
    }))
}

/// PortLANFingerprint：nativeLANFingerprint 录制包装（入参证书 DER 的 hex 文本）。
pub fn port_lan_fingerprint(cert_hex: String) -> Result<Value, String> {
    let Some(raw) = go_hex_decode(&cert_hex) else {
        return Ok(json!("ERR:hex"));
    };
    Ok(json!(native_lan_fingerprint(&raw)))
}

/// PortLANValidateConfig：nativeLANValidateConfig 录制包装（入参配置 JSON 文本）。
pub fn port_lan_validate_config(config_json: String) -> Result<Value, String> {
    let decoded = match go_compat::json::parse(config_json.as_bytes()) {
        Ok(node) => decode_lan_config(&node),
        Err(_) => Err("ERR:json".to_string()),
    };
    Ok(json!(match decoded {
        Ok(config) => match native_lan_validate_config(&config) {
            Ok(()) => "OK".to_string(),
            Err(msg) => msg.to_string(),
        },
        Err(msg) => msg,
    }))
}

// ---------- 非导出实现 ----------

/// nativeLANRandom：crypto/rand 随机字节的 hex 编码。
/// 输出非确定，无法参与录制 diff，故不在 rust-anything.json 导出；
/// 保留等价实现供后续集成（读取 /dev/urandom，失败对齐 Go 错误文案）。
#[allow(dead_code)]
pub fn port_lan_random(size: usize) -> Result<String, String> {
    use std::io::Read;
    let mut buf = vec![0u8; size];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .map_err(|_| "无法创建设备连接身份".to_string())?;
    Ok(hex_encode(&buf))
}
