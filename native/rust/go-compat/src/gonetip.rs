//! Go net/netip 的地址解析与分类移植（validateCDNAddresses 等消费）。
//!
//! 只覆盖本仓库用到的子集：ParseAddr 成功路径（含 zone 拆分）、Unmap、
//! Is4In6、分类方法（IsGlobalUnicast/IsPrivate/IsLoopback/IsMulticast/
//! IsLinkLocalUnicast/IsUnspecified）与 String() 格式化（RFC 5952 压缩）。
//! 解析错误不需要文案（调用方固定报错），统一返回 None。

/// 解析出的地址：16 字节规范形（IPv4 为 4-in-6 映射形）+ 是否 v4 字面量 + zone。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NetipAddr {
    pub bytes: [u8; 16],
    pub is4: bool,
    pub zone: String,
}

/// Go parseIPv4Fields：四段十进制，拒绝前导零/越界/段数错误。
fn parse_ipv4_fields(s: &[u8]) -> Option<[u8; 4]> {
    let mut fields = [0u8; 4];
    let (mut pos, mut val, mut dig_len) = (0usize, 0u32, 0usize);
    for (i, &c) in s.iter().enumerate() {
        if c.is_ascii_digit() {
            if dig_len == 1 && val == 0 {
                return None; // 前导零
            }
            val = val * 10 + (c - b'0') as u32;
            dig_len += 1;
            if val > 255 {
                return None;
            }
        } else if c == b'.' {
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
        return None;
    }
    fields[3] = val as u8;
    Some(fields)
}

/// Go parseIPv6：十六进制组 + :: 展开 + 末尾内嵌 IPv4（zone 已先行剥离）。
fn parse_ipv6(input: &[u8]) -> Option<[u8; 16]> {
    let mut ip = [0u8; 16];
    let mut ellipsis: i32 = -1;
    let mut rest: &[u8] = input;
    if rest.len() >= 2 && rest[0] == b':' && rest[1] == b':' {
        ellipsis = 0;
        rest = &rest[2..];
        if rest.is_empty() {
            return Some(ip);
        }
    }
    let mut i = 0usize;
    while i < 16 {
        let mut off = 0usize;
        let mut acc: u32 = 0;
        while off < rest.len() {
            let c = rest[off];
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' | b'A'..=b'F' => ((c & 0xdf) - b'A' + 10) as u32,
                _ => break,
            };
            acc = (acc << 4) + d;
            if off > 3 || acc > 0xFFFF {
                return None;
            }
            off += 1;
        }
        if off == 0 {
            return None;
        }
        if off < rest.len() && rest[off] == b'.' {
            if (ellipsis < 0 && i != 12) || i + 4 > 16 {
                return None;
            }
            let fields = parse_ipv4_fields(rest)?;
            ip[i..i + 4].copy_from_slice(&fields);
            i += 4;
            break;
        }
        ip[i] = (acc >> 8) as u8;
        ip[i + 1] = acc as u8;
        i += 2;
        rest = &rest[off..];
        if rest.is_empty() {
            break;
        }
        if rest[0] != b':' || rest.len() == 1 {
            return None;
        }
        rest = &rest[1..];
        if rest[0] == b':' {
            if ellipsis >= 0 {
                return None;
            }
            ellipsis = i as i32;
            rest = &rest[1..];
            if rest.is_empty() {
                break;
            }
        }
    }
    if !rest.is_empty() || (i == 16 && ellipsis >= 0) {
        return None;
    }
    if i < 16 {
        let ellipsis: usize = usize::try_from(ellipsis).ok()?;
        let n = 16 - i;
        ip.copy_within(ellipsis..i, ellipsis + n);
        ip[ellipsis..ellipsis + n].fill(0);
    }
    Some(ip)
}

/// Go netip.ParseAddr：按首个 '.'/':' 派发；IPv6 允许非空 zone（按最后一个
/// '%' 拆分，Go stringsLastIndexByte 口径）。
pub fn netip_parse_addr(s: &str) -> Option<NetipAddr> {
    let bytes = s.as_bytes();
    match bytes.iter().find(|&&c| matches!(c, b'.' | b':' | b'%')) {
        Some(b'.') => {
            if bytes.contains(&b'%') {
                return None; // IPv4 不接受 zone
            }
            parse_ipv4_fields(bytes).map(|f| {
                let mut bytes16 = [0u8; 16];
                bytes16[10..12].copy_from_slice(&[0xff, 0xff]);
                bytes16[12..16].copy_from_slice(&f);
                NetipAddr { bytes: bytes16, is4: true, zone: String::new() }
            })
        }
        Some(b':') | Some(b'%') => {
            let (body, zone) = match s.rfind('%') {
                Some(pos) => {
                    let zone = &s[pos + 1..];
                    if zone.is_empty() {
                        return None;
                    }
                    (&s[..pos], zone.to_string())
                }
                None => (s, String::new()),
            };
            parse_ipv6(body.as_bytes()).map(|bytes| NetipAddr { bytes, is4: false, zone })
        }
        _ => None,
    }
}

impl NetipAddr {
    /// Go Addr.Is4In6。
    pub fn is4_in6(&self) -> bool {
        !self.is4
            && self.bytes[0..10].iter().all(|&b| b == 0)
            && self.bytes[10] == 0xff
            && self.bytes[11] == 0xff
    }

    /// Go Addr.Unmap：4-in-6 折回 v4 字面量。
    pub fn unmap(&self) -> NetipAddr {
        if self.is4_in6() {
            NetipAddr { bytes: self.bytes, is4: true, zone: String::new() }
        } else {
            self.clone()
        }
    }

    fn v4(&self) -> [u8; 4] {
        [self.bytes[12], self.bytes[13], self.bytes[14], self.bytes[15]]
    }

    /// Go Addr.IsLoopback（Unmap 后口径）。
    pub fn is_loopback(&self) -> bool {
        if self.is4 {
            return self.v4()[0] == 127;
        }
        self.bytes[..15].iter().all(|&b| b == 0) && self.bytes[15] == 1
    }

    /// Go Addr.IsMulticast（Unmap 后口径）。
    pub fn is_multicast(&self) -> bool {
        if self.is4 {
            return self.v4()[0] & 0xf0 == 0xe0;
        }
        self.bytes[0] == 0xff
    }

    /// Go Addr.IsLinkLocalUnicast（Unmap 后口径）。
    pub fn is_link_local_unicast(&self) -> bool {
        if self.is4 {
            return self.v4()[0] == 169 && self.v4()[1] == 254;
        }
        self.bytes[0] == 0xfe && self.bytes[1] & 0xc0 == 0x80
    }

    /// Go Addr.IsUnspecified。
    pub fn is_unspecified(&self) -> bool {
        if self.is4 {
            self.v4() == [0, 0, 0, 0]
        } else {
            self.bytes.iter().all(|&b| b == 0)
        }
    }

    /// Go Addr.IsGlobalUnicast（Unmap 后口径）。
    pub fn is_global_unicast(&self) -> bool {
        if self.is4 && (self.is_unspecified() || self.v4() == [255, 255, 255, 255]) {
            return false;
        }
        !self.is_unspecified()
            && !self.is_loopback()
            && !self.is_multicast()
            && !self.is_link_local_unicast()
    }

    /// Go Addr.IsPrivate（Unmap 后口径）。
    pub fn is_private(&self) -> bool {
        if self.is4 {
            let v = self.v4();
            return v[0] == 10 || (v[0] == 172 && v[1] & 0xf0 == 16) || (v[0] == 192 && v[1] == 168);
        }
        self.bytes[0] & 0xfe == 0xfc
    }

    /// Go Addr.String：v4 点分；v6 RFC 5952 压缩（最长 ≥2 零组，先到先得）；
    /// 4-in-6 输出 "::ffff:a.b.c.d"；带 zone 时追加 "%zone"。
    pub fn to_go_string(&self) -> String {
        if self.is4 {
            let v = self.v4();
            return format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3]);
        }
        if self.is4_in6() {
            let v = self.v4();
            return format!("::ffff:{}.{}.{}.{}", v[0], v[1], v[2], v[3]);
        }
        let group = |i: usize| u16::from_be_bytes([self.bytes[i * 2], self.bytes[i * 2 + 1]]);
        let (mut zs, mut ze) = (255usize, 255usize);
        let mut i = 0usize;
        while i < 8 {
            let mut j = i;
            while j < 8 && group(j) == 0 {
                j += 1;
            }
            if j - i >= 2 && j - i > ze - zs {
                zs = i;
                ze = j;
            }
            i = j + 1;
        }
        let mut out = String::new();
        let mut i = 0usize;
        while i < 8 {
            if i == zs {
                out.push_str("::");
                i = ze;
                if i >= 8 {
                    break;
                }
            } else {
                if i > 0 {
                    out.push(':');
                }
                out.push_str(&format!("{:x}", group(i)));
                i += 1;
            }
        }
        if !self.zone.is_empty() {
            out.push('%');
            out.push_str(&self.zone);
        }
        out
    }
}

/// Go netip.Prefix.Contains：掩码比较。prefix 用 NetipAddr 承载（is4 标记
/// 地址族），Go 口径：地址族不一致即不含；4-in-6 地址对 v4 前缀先 Unmap
/// （调用方已 Unmap，此处仅按 is4 派发）。
pub fn prefix_contains(prefix: &NetipAddr, prefix_bits: u32, addr: &NetipAddr) -> bool {
    if prefix.is4 != addr.is4 {
        return false;
    }
    let bits = if prefix.is4 { prefix_bits + 96 } else { prefix_bits };
    let mut mask = [0u8; 16];
    for (i, m) in mask.iter_mut().enumerate() {
        let bit = i * 8;
        if bit >= bits as usize {
            break;
        }
        let take = (bits as usize - bit).min(8);
        *m = if take == 8 { 0xff } else { !(0xffu32 >> take) as u8 };
    }
    addr.bytes
        .iter()
        .zip(mask.iter())
        .zip(prefix.bytes.iter())
        .all(|((&a, &m), &p)| a & m == p & m)
}
