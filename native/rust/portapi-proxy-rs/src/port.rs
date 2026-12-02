//! `core/portapi_proxy.go` 代理设置校验与系统代理解析集群的 Rust 移植（第 69 单元）。
//!
//! 覆盖：PortResourceSettingsValidate（app_settings.go 的 validate 直包）、
//! PortProxyFromEnvironment（golang.org/x/net/http/httpproxy 语义移植）、
//! PortSystemProxyResolve（proxy_system.go 的 resolve 直包）。
//!
//! 语义对齐要点（均按 Go 源码逐行移植）：
//! - validate：并发/间隔范围、代理模式枚举、代理地址五项检查与端口范围；
//! - httpproxy：parseProxy 补 http:// 前缀重试、NoProxy 四型匹配器
//!   （all/CIDR/IP/域名）、canonicalAddr 默认端口、localhost/环回直连、CGI 拒绝；
//! - resolve：bypass 的 <local> 与 path.Match 通配、PAC 分支、静态地址注入；
//! - net.ParseCIDR / IPNet.Contains 按 Go net 包源码移植，保留两个怪癖：
//!   v4 映射网络（::ffff:a.b.c.d/nn，nn≥96）按 4 字节语义比较，
//!   以及 "::/0"（纯 v6 网络）不含任何 v4 地址；
//! - netip.ParseAddr 允许 IPv6 携带非空 zone（useProxy 路径），net.ParseIP 拒绝；
//! - path.Match 按 Go path/match.go 逐行移植，ErrBadPattern 一律按不匹配处理；
//! - 结构体解码按 encoding/json 语义（标签精确优先、大小写折叠兜底、
//!   文档序后者覆盖、null 零值、类型不符报错）。

#![forbid(unsafe_code)]

use std::collections::HashMap;

use go_compat::gostruct;
use go_compat::json::{Kind, Node, decode_rune};
use go_compat::stdlib::{GoUrl, equal_fold, go_to_lower, url_hostname_bytes, url_parse, valid_optional_port};
use serde_json::{Value, json};

// ---------- Go net.ParseIP / netip.ParseAddr 移植（自 portapi-lan-rs 复制） ----------

/// Go parseIPv4Fields：四段点分十进制，拒绝前导零（Go 1.17+）、>255、
/// 空段、多余段与非法字符。
fn parse_ipv4_fields(s: &[u8]) -> Option<[u8; 4]> {
    let mut fields = [0u8; 4];
    let (mut pos, mut val, mut dig_len) = (0usize, 0u32, 0usize);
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
            // .1.2.3 / 1.2.3. / 1..2.3 / 1.2.3.4.5 均非法
            if i == 0 || i == s.len() - 1 || s[i - 1] == b'.' || pos == 3 {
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
/// 调用方已保证无 zone（netip 侧 zone 已先行剥离）。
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
                // (c & 0xdf) 把小写字母折成大写（仅 hex 字母到达此处）
                b'a'..=b'f' | b'A'..=b'F' => ((c & 0xdf) - b'A' + 10) as u32,
                _ => break,
            };
            acc = (acc << 4) + d;
            if off > 3 || acc > 0xFFFF {
                return None; // 组超过 4 位或溢出
            }
            off += 1;
        }
        if off == 0 {
            return None; // 组至少一位
        }

        // 后跟 '.'：可能是末尾内嵌 IPv4
        if off < rest.len() && rest[off] == b'.' {
            // 无 :: 时内嵌 IPv4 只能占据最后两段（i==12）；放不下也非法
            if (ellipsis < 0 && i != 12) || i + 4 > 16 {
                return None;
            }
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
        // 必须后跟冒号，且冒号后必须有更多字符
        if rest[0] != b':' || rest.len() == 1 {
            return None;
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

    // 尾部垃圾，或 :: 至少要展开一个零组
    if !rest.is_empty() || (i == 16 && ellipsis >= 0) {
        return None;
    }
    if i < 16 {
        // 位数不足时必须有过 :: 才能展开；右移已解析部分腾出零段
        let ellipsis: usize = usize::try_from(ellipsis).ok()?;
        let n = 16 - i;
        ip.copy_within(ellipsis..i, ellipsis + n);
        ip[ellipsis..ellipsis + n].fill(0);
    }
    Some(ip)
}

/// IPv4 四字节转 Go 16 字节 IPv4 映射表示。
fn v4_to_16(f: &[u8; 4]) -> [u8; 16] {
    let mut ip = [0u8; 16];
    ip[10..12].copy_from_slice(&[0xff, 0xff]);
    ip[12..16].copy_from_slice(f);
    ip
}

/// IP 字面量解析：返回 (16 字节规范形, 是否 v4 字面量)。按首个 '.' / ':'
/// / '%' 派发；allow_zone = netip.ParseAddr 口径（IPv6 允许非空 zone，按
/// 首个 '%' 切分），否则 net.ParseIP 口径（'%' 一律无效）。
fn parse_ip_impl(s: &str, allow_zone: bool) -> Option<([u8; 16], bool)> {
    match s.as_bytes().iter().find(|&&c| matches!(c, b'.' | b':' | b'%')) {
        Some(b'.') => parse_ipv4_fields(s.as_bytes()).map(|f| (v4_to_16(&f), true)),
        Some(b':') => {
            let body = if !s.contains('%') {
                s
            } else if allow_zone {
                // parseIPv6 先按首个 '%' 切 zone，zone 须非空
                let pos = s.find('%').unwrap();
                if pos + 1 == s.len() {
                    return None;
                }
                &s[..pos]
            } else {
                return None; // net.ParseIP：试图带 zone 但缺地址
            };
            parse_ipv6(body.as_bytes()).map(|b| (b, false))
        }
        // 无特殊字符，或首个是 '%'：缺地址
        _ => None,
    }
}

/// Go net.ParseIP：拒绝 zone（含 '%' 一律无效）。
fn parse_ip(s: &str) -> Option<[u8; 16]> {
    parse_ip_impl(s, false).map(|(b, _)| b)
}

/// Go netip.ParseAddr 成功路径（AsSlice 规范形）。
fn netip_parse_addr(s: &str) -> Option<[u8; 16]> {
    parse_ip_impl(s, true).map(|(b, _)| b)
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

// ---------- Go net / strconv 移植 ----------

/// Go net.SplitHostPort：仅返回成败（host, port），错误文案由调用方固定。
fn split_host_port(hostport: &str) -> Option<(String, String)> {
    let hp = hostport.as_bytes();
    // 端口在最后一个冒号之后
    let i = hp.iter().rposition(|&c| c == b':')?;
    let host;
    let (j, k);
    if hp[0] == b'[' {
        // 第一个 ']' 必须紧邻最后一个 ':'（否则缺端口或冒号过多）
        let end = hp.iter().position(|&c| c == b']')?;
        if end + 1 != i || end + 1 == hp.len() {
            return None;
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
    if hp[j..].contains(&b'[') || hp[k..].contains(&b']') {
        return None; // 意外的 '[' 或 ']'
    }
    Some((host, String::from_utf8_lossy(&hp[i + 1..]).into_owned()))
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
    let (neg, digits) = match b.first() {
        Some(b'+') => (false, &b[1..]),
        Some(b'-') => (true, &b[1..]),
        _ => (false, b),
    };
    if digits.is_empty() || !digits.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut val: i128 = 0;
    for &c in digits {
        val = val * 10 + (c - b'0') as i128;
        if val > i64::MAX as i128 + 1 {
            return None; // 超范围（Go Atoi 报 range 错误）
        }
    }
    let val = if neg { -val } else { val };
    if (i64::MIN as i128..=i64::MAX as i128).contains(&val) {
        Some(val as i64)
    } else {
        None
    }
}

// ---------- Go net.ParseCIDR / IPNet.Contains 移植 ----------

/// CIDRMask(ones, 8*len)：len 字节掩码（4 或 16），逐字节按位段取值。
fn cidr_mask(len: usize, ones: u32) -> Vec<u8> {
    (0..len)
        .map(|i| match 8 * i as u32 {
            bit_start if ones >= bit_start + 8 => 0xff,
            bit_start if ones <= bit_start => 0,
            bit_start => !(0xffu32 >> (ones - bit_start)) as u8,
        })
        .collect()
}

/// Go net.ParseCIDR 成功路径：返回 (掩码后的 16 字节网络地址, 掩码位数,
/// 地址是否 v4 字面量)。mask 走 net 包 dtoi：全数字、无符号、溢出报错、
/// 允许前导零；addr 走 netip.ParseAddr 且拒绝 zone。
fn parse_cidr(s: &str) -> Option<([u8; 16], u32, bool)> {
    let (addr_str, mask_str) = s.split_once('/')?;
    let (ip, v4_literal) = parse_ip_impl(addr_str, false)?;
    let bit_len: u32 = if v4_literal { 32 } else { 128 };
    // dtoi：空串报错；逐位累加，>= 0xFFFFFF 溢出报错
    if mask_str.is_empty() {
        return None;
    }
    let mut n: u64 = 0;
    for &c in mask_str.as_bytes() {
        if !c.is_ascii_digit() {
            return None; // dtoi 停在非数字 → i != len(mask) → 报错
        }
        n = n * 10 + (c - b'0') as u64;
        if n >= 0xFFFFFF {
            return None; // dtoi 溢出
        }
    }
    if n > bit_len as u64 {
        return None;
    }
    let ones = n as u32;
    // 网络地址 = ip & mask（v4 字面量按 4 字节掩码，仅末 4 字节参与）
    let (off, m) = if v4_literal {
        (12, cidr_mask(4, ones))
    } else {
        (0, cidr_mask(16, ones))
    };
    let mut net16 = [0u8; 16];
    if v4_literal {
        net16[10..12].copy_from_slice(&[0xff, 0xff]);
    }
    for k in 0..m.len() {
        net16[off + k] = ip[off + k] & m[k];
    }
    Some((net16, ones, v4_literal))
}

/// Go IPNet.Contains：networkNumberAndMask 先把网络归一（To4 命中 → 4 字节
/// nn + 4 字节掩码或 16 字节掩码的末 4 字节），再与 ip 的同型表示按位比较。
/// 保留怪癖："::/0"（纯 v6 网络）不含任何 v4 地址。
fn cidr_contains(net: &([u8; 16], u32, bool), ip: &[u8; 16]) -> bool {
    let (net16, ones, v4_literal) = net;
    let ip4 = to4(ip);
    // 三分支：v4 字面量网络（4 字节掩码）/ v4 映射网络（16 字节掩码的末 4
    // 字节）/ 纯 v6 网络（全 16 字节）；后两者 ip 须同型，否则长度不符
    let (off, m): (usize, Vec<u8>) = if *v4_literal || to4(net16).is_some() {
        if ip4.is_none() {
            return false; // ip 与 4 字节 nn 长度不符
        }
        (12, cidr_mask(if *v4_literal { 4 } else { 16 }, *ones))
    } else if ip4.is_some() {
        return false; // 纯 v6 网络不含 v4 地址
    } else {
        (0, cidr_mask(16, *ones))
    };
    (0..m.len()).all(|k| net16[off + k] & m[k] == ip[off + k] & m[k])
}

// ---------- Go path.Match 移植 ----------

/// Go scanChunk：取下一段模式（可选星号前缀 + 非星号块）。
/// 返回 (是否有星号前缀, 块, 剩余模式)。
fn scan_chunk(pattern: &[u8]) -> (bool, &[u8], &[u8]) {
    let mut pattern = pattern;
    let mut star = false;
    while !pattern.is_empty() && pattern[0] == b'*' {
        pattern = &pattern[1..];
        star = true;
    }
    let mut inrange = false;
    let mut i = 0;
    while i < pattern.len() {
        match pattern[i] {
            // 错误检查交给 matchChunk
            b'\\' if i + 1 < pattern.len() => i += 1,
            b'[' => inrange = true,
            b']' => inrange = false,
            b'*' if !inrange => return (star, &pattern[..i], &pattern[i..]),
            _ => {}
        }
        i += 1;
    }
    (star, pattern, &[])
}

/// Go getEsc：字符类内取一个可能转义的字符，失败即 ErrBadPattern。
fn get_esc(chunk: &[u8]) -> Result<(char, &[u8]), ()> {
    if chunk.is_empty() || matches!(chunk[0], b'-' | b']') {
        return Err(());
    }
    let mut chunk = chunk;
    if chunk[0] == b'\\' {
        chunk = &chunk[1..];
        if chunk.is_empty() {
            return Err(());
        }
    }
    let (r, n) = decode_rune(chunk);
    // 无效编码或 chunk 耗尽 → ErrBadPattern
    if (r == '\u{fffd}' && n == 1) || chunk.len() <= n {
        return Err(());
    }
    Ok((r, &chunk[n..]))
}

/// Go matchChunk 主体：Err(()) 即 ErrBadPattern。
fn match_chunk_inner(mut chunk: &[u8], s: &[u8]) -> Result<(usize, bool), ()> {
    let mut rest = s;
    let mut failed = false;
    while !chunk.is_empty() {
        failed = failed || rest.is_empty();
        // 字面与转义按单字节消费（'\\' 先剥转义符，再 fallthrough 到字面）
        let mut literal = true;
        match chunk[0] {
            b'[' => {
                // 字符类
                literal = false;
                let mut r = '\0';
                if !failed {
                    let (ch, n) = decode_rune(rest);
                    r = ch;
                    rest = &rest[n..];
                }
                chunk = &chunk[1..];
                // 可能的否定前缀
                let negated = if !chunk.is_empty() && chunk[0] == b'^' {
                    chunk = &chunk[1..];
                    true
                } else {
                    false
                };
                // 解析全部区间
                let mut matched = false;
                let mut nrange = 0;
                loop {
                    if !chunk.is_empty() && chunk[0] == b']' && nrange > 0 {
                        chunk = &chunk[1..];
                        break;
                    }
                    let (lo, tail) = get_esc(chunk)?;
                    chunk = tail;
                    let mut hi = lo;
                    if chunk[0] == b'-' {
                        let (h, tail) = get_esc(&chunk[1..])?;
                        hi = h;
                        chunk = tail;
                    }
                    matched = matched || (lo <= r && r <= hi);
                    nrange += 1;
                }
                failed = failed || (matched == negated);
            }
            b'?' => {
                // 匹配单个非 '/' 字符（按 rune 消费）
                literal = false;
                if !failed {
                    failed = rest[0] == b'/';
                    let (_, n) = decode_rune(rest);
                    rest = &rest[n..];
                }
                chunk = &chunk[1..];
            }
            b'\\' => {
                chunk = &chunk[1..];
                if chunk.is_empty() {
                    return Err(()); // ErrBadPattern
                }
            }
            _ => {}
        }
        if literal {
            if !failed {
                failed = chunk[0] != rest[0];
                rest = &rest[1..];
            }
            chunk = &chunk[1..];
        }
    }
    Ok((s.len() - rest.len(), !failed))
}

/// Go matchChunk：块与 s 前缀匹配。返回 (消耗字节数, 是否匹配, 是否 ErrBadPattern)。
/// 失败后继续消费 chunk 校验模式合法性（failed 标志），不再读取 s。
fn match_chunk(chunk: &[u8], s: &[u8]) -> (usize, bool, bool) {
    match match_chunk_inner(chunk, s) {
        Ok((n, ok)) => (n, ok, false),
        Err(()) => (0, false, true),
    }
}

/// Go path.Match：ErrBadPattern 一律按不匹配处理（调用方忽略错误）。
fn path_match(pattern: &str, name: &str) -> bool {
    let mut pattern = pattern.as_bytes();
    let mut name = name.as_bytes();
    'pattern: while !pattern.is_empty() {
        let (star, chunk, rest) = scan_chunk(pattern);
        pattern = rest;
        if star && chunk.is_empty() {
            // 尾随 * 匹配剩余串，除非含 '/'
            return !name.contains(&b'/');
        }
        // 当前位置匹配；末块须耗尽 name
        let (n, ok, err) = match_chunk(chunk, name);
        if ok && (n == name.len() || !pattern.is_empty()) {
            name = &name[n..];
            continue;
        }
        if err {
            return false;
        }
        if star {
            // 跳过 i+1 字节再试（不能跳 '/'）
            for i in 0..name.len() {
                if name[i] == b'/' {
                    break;
                }
                let (n2, ok2, err2) = match_chunk(chunk, &name[i + 1..]);
                if ok2 {
                    if pattern.is_empty() && n2 < name.len() - i - 1 {
                        continue; // 末块未耗尽 name：仅内层推进
                    }
                    name = &name[i + 1 + n2..];
                    continue 'pattern;
                }
                if err2 {
                    return false;
                }
            }
        }
        // 返回 false 前校验剩余模式语法（scanChunk 返回 (star, chunk, rest)）
        let mut rest = pattern;
        while !rest.is_empty() {
            let (_, chunk2, rest2) = scan_chunk(rest);
            rest = rest2;
            let (_, _, bad) = match_chunk(chunk2, b"");
            if bad {
                return false;
            }
        }
        return false;
    }
    name.is_empty()
}

// ---------- net/url 内部 splitHostPort 的端口半边 ----------

/// Go URL.Port()：末位合法端口剥离（url-internal splitHostPort 的 port 半边）。
fn url_port_only(host: &[u8]) -> String {
    let host_str = String::from_utf8_lossy(host).to_string();
    match host_str.rfind(':') {
        Some(colon) if valid_optional_port(&host_str.as_bytes()[colon..]) => host_str[colon + 1..].to_string(),
        _ => String::new(),
    }
}

// ---------- 结构体解码（Go encoding/json 语义） ----------

/// Go json → string 字段：字符串收下，null 零值，其余类型错误。
fn take_string(node: &Node) -> Result<String, ()> {
    gostruct::decode_string(node, "").map_err(|_| ())
}

/// Go json → bool 字段：布尔收下，null 零值，其余类型错误。
fn take_bool(node: &Node) -> Result<bool, ()> {
    gostruct::decode_bool(node, "").map_err(|_| ())
}

/// Go json → int 字段：仅整数字面量收下（1.0 / 1e2 均报错），null 零值。
fn take_int(node: &Node) -> Result<i64, ()> {
    gostruct::decode_int(node, "", "int").map_err(|_| ())
}

/// 结构体解码宏：生成 decode fn，setter 按字段序号写入零值结构体
/// （Go encoding/json 语义）。宏体内代码 rustfmt 不重排，保持紧凑。
macro_rules! decode_fn {
    ($name:ident, $ty:ty, [$($tag:literal => $set:expr),* $(,)?]) => {
        fn $name(node: &Node) -> Result<$ty, ()> {
            let mut out = <$ty>::default();
            let setters: &[Setter<$ty>] = &[$($set),*];
            for_each_field(node, &[$($tag),*], |i, v| setters[i](&mut out, v))?;
            Ok(out)
        }
    };
}

/// Go json → []string 字段：数组逐元素收（null 元素为零值 ""），null 零值。
fn take_string_slice(node: &Node) -> Result<Vec<String>, ()> {
    match node.kind {
        Kind::Array => node
            .arr
            .iter()
            .map(|item| match item.kind {
                Kind::String => Ok(item.str_val.clone()),
                Kind::Null => Ok(String::new()),
                _ => Err(()),
            })
            .collect(),
        Kind::Null => Ok(Vec::new()),
        _ => Err(()),
    }
}

/// Go json → map[string]string：对象逐键收（null 值为零值 ""，文档序后者
/// 覆盖），null 零值。
fn take_string_map(node: &Node) -> Result<HashMap<String, String>, ()> {
    match node.kind {
        Kind::Object => node
            .obj
            .iter()
            .map(|(k, v)| match v.kind {
                Kind::String => Ok((k.clone(), v.str_val.clone())),
                Kind::Null => Ok((k.clone(), String::new())),
                _ => Err(()),
            })
            .collect(),
        Kind::Null => Ok(HashMap::new()),
        _ => Err(()),
    }
}

/// 结构体字段 setter：按字段序号写入零值结构体（Go encoding/json 语义）。
type Setter<T> = fn(&mut T, &Node) -> Result<(), ()>;

/// 按 Go encoding/json 语义遍历结构体字段：null 不动零值；标签精确优先、
/// 大小写折叠兜底；文档序逐键处理（后者覆盖）；未知字段忽略；
/// 数组 / 数字 / 字符串 / 布尔进结构体报错；handler 类型错误即整体失败。
fn for_each_field(node: &Node, tags: &[&str], mut f: impl FnMut(usize, &Node) -> Result<(), ()>) -> Result<(), ()> {
    match node.kind {
        Kind::Null => Ok(()),
        Kind::Object => {
            for (key, val) in &node.obj {
                if let Some(idx) = tags
                    .iter()
                    .position(|t| *t == key)
                    .or_else(|| tags.iter().position(|t| equal_fold(t, key)))
                {
                    f(idx, val)?;
                }
            }
            Ok(())
        }
        _ => Err(()),
    }
}

/// portProxyRequest：平铺的请求 URL 字段。
#[derive(Default)]
struct Request {
    scheme: String,
    host: String,
}

decode_fn!(decode_request, Request, [
    "scheme" => |r, v| take_string(v).map(|x| r.scheme = x),
    "host" => |r, v| take_string(v).map(|x| r.host = x),
]);

/// portProxyEnv：注入的进程环境（FromEnvironment 口径）。
#[derive(Default)]
struct Env {
    http_proxy: String,
    https_proxy: String,
    no_proxy: String,
    cgi: bool,
}

decode_fn!(decode_env, Env, [
    "httpProxy" => |e, v| take_string(v).map(|x| e.http_proxy = x),
    "httpsProxy" => |e, v| take_string(v).map(|x| e.https_proxy = x),
    "noProxy" => |e, v| take_string(v).map(|x| e.no_proxy = x),
    "cgi" => |e, v| take_bool(v).map(|x| e.cgi = x),
]);

/// portProxyParseResult：注入的 url.Parse 完整结果。
#[derive(Default)]
struct ParseResult {
    ok: bool,
    url: String,
    err: String,
}

decode_fn!(decode_parse_result, ParseResult, [
    "ok" => |p, v| take_bool(v).map(|x| p.ok = x),
    "url" => |p, v| take_string(v).map(|x| p.url = x),
    "err" => |p, v| take_string(v).map(|x| p.err = x),
]);

/// portProxyAux：注入的 idna 与静态地址解析结果。
#[derive(Default)]
struct Aux {
    host_ok: bool,
    host_value: String,
    idna_map: HashMap<String, String>,
    http_parse: ParseResult,
    https_parse: ParseResult,
}

decode_fn!(decode_aux, Aux, [
    "hostOk" => |a, v| take_bool(v).map(|x| a.host_ok = x),
    "hostValue" => |a, v| take_string(v).map(|x| a.host_value = x),
    "idnaMap" => |a, v| take_string_map(v).map(|x| a.idna_map = x),
    "httpParse" => |a, v| decode_parse_result(v).map(|x| a.http_parse = x),
    "httpsParse" => |a, v| decode_parse_result(v).map(|x| a.https_parse = x),
]);

/// nativeSystemProxy：系统代理配置。
#[derive(Default)]
struct SystemProxy {
    http: String,
    https: String,
    bypass: Vec<String>,
    pac: bool,
}

decode_fn!(decode_system_proxy, SystemProxy, [
    "http" => |p, v| take_string(v).map(|x| p.http = x),
    "https" => |p, v| take_string(v).map(|x| p.https = x),
    "bypass" => |p, v| take_string_slice(v).map(|x| p.bypass = x),
    "pac" => |p, v| take_bool(v).map(|x| p.pac = x),
]);

/// nativeResourceSettings：网络与下载设置。
#[derive(Default)]
struct Settings {
    proxy_mode: String,
    proxy_url: String,
    catalog_concurrency: i64,
    catalog_interval_ms: i64,
    download_concurrency: i64,
    download_by_source: bool,
    warning: String,
    system_proxy_status: String,
}

decode_fn!(decode_settings, Settings, [
    "proxyMode" => |s, v| take_string(v).map(|x| s.proxy_mode = x),
    "proxyUrl" => |s, v| take_string(v).map(|x| s.proxy_url = x),
    "catalogConcurrency" => |s, v| take_int(v).map(|x| s.catalog_concurrency = x),
    "catalogIntervalMs" => |s, v| take_int(v).map(|x| s.catalog_interval_ms = x),
    "downloadConcurrency" => |s, v| take_int(v).map(|x| s.download_concurrency = x),
    "downloadBySource" => |s, v| take_bool(v).map(|x| s.download_by_source = x),
    "warning" => |s, v| take_string(v).map(|x| s.warning = x),
    "systemProxyStatus" => |s, v| take_string(v).map(|x| s.system_proxy_status = x),
]);

// ---------- app_settings.go validate 移植 ----------

/// nativeResourceSettings.validate：并发/间隔范围、代理模式枚举、
/// manual 或代理地址非空时的地址五项检查与端口范围。
fn validate_settings(s: &Settings) -> Result<(), &'static str> {
    if !((1..=6).contains(&s.catalog_concurrency)
        && (0..=5000).contains(&s.catalog_interval_ms)
        && (1..=6).contains(&s.download_concurrency))
    {
        return Err("并发应为 1 至 6，请求间隔应为 0 至 5000 毫秒");
    }
    if !matches!(s.proxy_mode.as_str(), "auto" | "direct" | "manual") {
        return Err("代理模式无效");
    }
    if s.proxy_mode == "manual" || !s.proxy_url.is_empty() {
        if s.proxy_url.len() > 2048 {
            return Err("代理地址过长");
        }
        let parsed = url_parse(&s.proxy_url);
        let ok = parsed.as_ref().is_ok_and(|u| {
            !url_hostname_bytes(&u.host).is_empty()
                && u.fragment.is_empty()
                && u.raw_query.is_empty()
                && (u.path.is_empty() || u.path == b"/")
                && matches!(u.scheme.as_str(), "http" | "https" | "socks5" | "socks5h")
        });
        if !ok {
            return Err("请输入有效的 HTTP、HTTPS 或 SOCKS5 代理地址");
        }
        // 端口非空时校验范围（Port() 只回数字串，Atoi 仅溢出可失败）
        if let Ok(u) = &parsed {
            let port = url_port_only(&u.host);
            if !port.is_empty() && !matches!(go_atoi(&port), Some(n) if (1..=65535).contains(&n)) {
                return Err("代理端口无效");
            }
        }
    }
    Ok(())
}

// ---------- httpproxy 移植 ----------

/// portProxyIDNA：ASCII 原样；非 ASCII 查注入表（缺失 = 转换失败保持原值）。
fn port_proxy_idna(v: &str, aux: &Aux) -> String {
    if v.is_ascii() {
        return v.to_string();
    }
    aux.idna_map.get(v).cloned().unwrap_or_else(|| v.to_string())
}

/// portProxyParseProxy：解析失败或 scheme/host 缺失时补 http:// 前缀重试；
/// 两次都失败时错误被 init 吞掉（返回 nil 同口径）。
fn parse_proxy(proxy: &str) -> Option<GoUrl> {
    if proxy.is_empty() {
        return None;
    }
    let first = url_parse(proxy);
    if let Ok(u) = &first
        && !u.scheme.is_empty()
        && !u.host.is_empty()
    {
        return Some(u.clone());
    }
    // 补 http:// 前缀重试；首次成功但 scheme/host 缺失且重试失败仍返回原值
    url_parse(&format!("http://{proxy}")).ok().or(first.ok())
}

/// portProxyMatcher 的四型：all / cidr / ip / domain。
#[derive(Clone, Copy, PartialEq, Default)]
enum MatcherKind {
    #[default]
    All,
    Cidr,
    Ip,
    Domain,
}

/// portProxyMatcher 的通用构造：其余字段取零值。
fn mk_matcher(kind: MatcherKind) -> Matcher {
    Matcher {
        kind,
        ..Matcher::default()
    }
}

/// portProxyMatcher：NoProxy 条目的匹配规则。
#[derive(Clone, Default)]
struct Matcher {
    kind: MatcherKind,
    cidr: Option<([u8; 16], u32, bool)>,
    ip: Option<[u8; 16]>,
    host: String,
    port: String,
    match_host: bool,
}

impl Matcher {
    /// portProxyMatcher.match：IP 匹配器仅对 IP 主机生效，域名匹配器仅对
    /// 非 IP 主机生效；端口非空时须相等。
    fn matches(&self, host: &str, port: &str, ip: Option<&[u8; 16]>) -> bool {
        match self.kind {
            MatcherKind::All => true,
            // nil ip 与 CIDR 比较恒为 false
            MatcherKind::Cidr => matches!(
                (self.cidr.as_ref(), ip),
                (Some(net), Some(ip)) if cidr_contains(net, ip)
            ),
            // net.IP.Equal：双方均为规范 16 字节，相等还须端口为空或相等
            MatcherKind::Ip => self
                .ip
                .as_ref()
                .zip(ip)
                .is_some_and(|(a, b)| a == b && (self.port.is_empty() || self.port == port)),
            // 域名匹配器不对 IP 主机生效
            MatcherKind::Domain if ip.is_none() => {
                (host.ends_with(&self.host) || (self.match_host && host == &self.host[1..]))
                    && (self.port.is_empty() || self.port == port)
            }
            MatcherKind::Domain => false,
        }
    }
}

/// portProxyInitMatchers：解析 NoProxy 为匹配器列表。"*" 短路为全匹配；
/// CIDR/IP/域名三分；域名形态经 idna 注入转换。
fn init_matchers(no_proxy: &str, aux: &Aux) -> (Vec<Matcher>, Vec<Matcher>) {
    let mut ip_matchers = Vec::new();
    let mut domain_matchers = Vec::new();
    for part in no_proxy.split(',') {
        let p = go_to_lower(part.trim());
        if p.is_empty() {
            continue;
        }
        // "*" 短路为全匹配
        if p == "*" {
            let all = mk_matcher(MatcherKind::All);
            return (vec![all.clone()], vec![all]);
        }
        // IPv4/CIDR, IPv6/CIDR
        if let Some(net) = parse_cidr(&p) {
            ip_matchers.push(Matcher {
                cidr: Some(net),
                ..mk_matcher(MatcherKind::Cidr)
            });
            continue;
        }
        // IPv4:port, [IPv6]:port；host 为空跳过
        let (mut phost, pport) = match split_host_port(&p) {
            Some((h, port)) if !h.is_empty() => (
                if h.starts_with('[') && h.ends_with(']') {
                    h[1..h.len() - 1].to_string()
                } else {
                    h
                },
                port,
            ),
            Some(_) => continue,
            None => (p.clone(), String::new()),
        };
        // IPv4, IPv6
        if let Some(ip) = parse_ip(&phost) {
            ip_matchers.push(Matcher {
                ip: Some(ip),
                port: pport,
                ..mk_matcher(MatcherKind::Ip)
            });
            continue;
        }
        // domain.com / .domain.com / *.domain.com（可含端口）
        if phost.starts_with("*.") {
            phost = phost[1..].to_string();
        }
        let match_host = !phost.starts_with('.');
        if match_host {
            phost = format!(".{phost}");
        }
        domain_matchers.push(Matcher {
            host: port_proxy_idna(&phost, aux),
            port: pport,
            match_host,
            ..mk_matcher(MatcherKind::Domain)
        });
    }
    (ip_matchers, domain_matchers)
}

/// portProxyCanonicalAddr：主机名经 idna 注入转换，端口缺省按 scheme 补
/// 默认值，JoinHostPort 拼接。
fn canonical_addr(req_url: &GoUrl, aux: &Aux) -> String {
    let mut addr = url_hostname_bytes(&req_url.host);
    if !addr.is_ascii() && aux.host_ok {
        addr = aux.host_value.clone();
    }
    // 端口缺省按 scheme 补默认值
    let mut port = url_port_only(&req_url.host);
    if port.is_empty() {
        port = match req_url.scheme.as_str() {
            "http" => "80",
            "https" => "443",
            "socks5" => "1080",
            _ => "",
        }
        .to_string();
    }
    join_host_port(&addr, &port)
}

/// portProxyUseProxy：localhost/环回不走代理，IP 匹配器仅对 IP 主机生效，
/// 域名匹配器仅对非 IP 主机生效。
fn use_proxy(addr: &str, ip_matchers: &[Matcher], domain_matchers: &[Matcher]) -> bool {
    if addr.is_empty() {
        return true;
    }
    let Some((host, port)) = split_host_port(addr) else {
        return false;
    };
    // netip.ParseAddr 允许 IPv6 携带非空 zone
    let nip = netip_parse_addr(&host);
    if host == "localhost" || nip.is_some_and(|ip| is_loopback(&ip)) {
        return false;
    }
    let addr = go_to_lower(host.trim());
    // IP 匹配器仅对 IP 主机生效，域名匹配器仅对非 IP 主机生效
    if nip.is_some() && ip_matchers.iter().any(|m| m.matches(&addr, &port, nip.as_ref())) {
        return false;
    }
    !domain_matchers.iter().any(|m| m.matches(&addr, &port, nip.as_ref()))
}

/// portProxyForURL：按 scheme 选代理，CGI 拒绝 HTTP_PROXY，NoProxy 命中
/// 不走代理。
fn proxy_for_url(req_url: &GoUrl, env: &Env, aux: &Aux) -> Result<Option<GoUrl>, &'static str> {
    let (ip_matchers, domain_matchers) = init_matchers(&env.no_proxy, aux);
    let proxy = match req_url.scheme.as_str() {
        "https" => parse_proxy(&env.https_proxy),
        "http" => {
            let p = parse_proxy(&env.http_proxy);
            // CGI 拒绝 HTTP_PROXY
            if p.is_some() && env.cgi {
                return Err("refusing to use HTTP_PROXY value in CGI environment; see golang.org/s/cgihttpproxy");
            }
            p
        }
        _ => None,
    };
    // use_proxy 语义与 Go useProxy 一致：true = 走代理；false（命中
    // NoProxy/localhost/环回）或代理为空 → 无代理
    let bypass = !use_proxy(&canonical_addr(req_url, aux), &ip_matchers, &domain_matchers);
    if proxy.is_none() || bypass {
        return Ok(None);
    }
    Ok(proxy)
}

/// portProxyFromEnvString 输出信封：nil → "null"、URL → String()、错误 → ERR:。
fn proxy_from_env_string(request: &Request, env: &Env, aux: &Aux) -> String {
    let req_url = GoUrl {
        scheme: request.scheme.clone(),
        host: request.host.clone().into_bytes(),
        ..GoUrl::default()
    };
    match proxy_for_url(&req_url, env, aux) {
        Err(msg) => format!("ERR:{msg}"),
        Ok(None) => "null".to_string(),
        Ok(Some(u)) => u.to_url_string(),
    }
}

// ---------- proxy_system.go resolve 移植 ----------

/// nativeSystemProxy.resolve：排除列表与 PAC 分支走原实现，环境变量分支走
/// proxyForURL，静态地址解析结果由 aux 注入。
fn system_proxy_resolve(proxy: &SystemProxy, request: &Request, env: &Env, aux: &Aux) -> String {
    let host = go_to_lower(&url_hostname_bytes(request.host.as_bytes()));
    for exception in &proxy.bypass {
        let exception = go_to_lower(exception.trim());
        // "<local>"：不含点且非 IP 的主机；path.Match 坏模式按不匹配处理；
        // 空 exception 不短路
        if (exception == "<local>" && !host.contains('.') && parse_ip(&host).is_none())
            || (!exception.is_empty() && path_match(&exception, &host))
        {
            return "null".to_string();
        }
    }
    let address = if request.scheme == "https" {
        &proxy.https
    } else {
        &proxy.http
    };
    if address.is_empty() {
        return if proxy.pac {
            "ERR:系统使用自动代理脚本，请在网络设置中配置手动代理或选择直连".to_string()
        } else {
            proxy_from_env_string(request, env, aux)
        };
    }
    // 静态地址解析结果由 aux 注入
    let parse = if request.scheme == "https" {
        &aux.https_parse
    } else {
        &aux.http_parse
    };
    if parse.ok {
        parse.url.clone()
    } else {
        format!("ERR:{}", parse.err)
    }
}

// ---------- 端口函数（rust-anything 桥接入口） ----------

/// 解码单个入参，失败即返回固定文案的 ERR 结果。
macro_rules! take_input {
    ($raw:expr, $decode:path, $msg:literal) => {
        match go_compat::json::parse($raw.as_bytes())
            .ok()
            .and_then(|n| $decode(&n).ok())
        {
            Some(v) => v,
            None => return Ok(json!($msg)),
        }
    };
}

/// PortResourceSettingsValidate：nativeResourceSettings.validate 录制包装。
pub fn port_resource_settings_validate(settings: String) -> Result<Value, String> {
    let st = take_input!(settings, decode_settings, "ERR:设置解码失败");
    Ok(json!(match validate_settings(&st) {
        Ok(()) => "OK".to_string(),
        Err(msg) => format!("ERR:{msg}"),
    }))
}

/// PortProxyFromEnvironment：http.ProxyFromEnvironment 录制包装
/// （env/aux 注入口径）。
pub fn port_proxy_from_environment(request_json: String, env_json: String, aux_json: String) -> Result<Value, String> {
    let request = take_input!(request_json, decode_request, "ERR:请求解码失败");
    let env = take_input!(env_json, decode_env, "ERR:环境解码失败");
    let aux = take_input!(aux_json, decode_aux, "ERR:辅助解码失败");
    Ok(json!(proxy_from_env_string(&request, &env, &aux)))
}

/// PortSystemProxyResolve：nativeSystemProxy.resolve 录制包装。
pub fn port_system_proxy_resolve(
    proxy_json: String,
    request_json: String,
    env_json: String,
    aux_json: String,
) -> Result<Value, String> {
    let proxy = take_input!(proxy_json, decode_system_proxy, "ERR:系统代理解码失败");
    let request = take_input!(request_json, decode_request, "ERR:请求解码失败");
    let env = take_input!(env_json, decode_env, "ERR:环境解码失败");
    let aux = take_input!(aux_json, decode_aux, "ERR:辅助解码失败");
    Ok(json!(system_proxy_resolve(&proxy, &request, &env, &aux)))
}
