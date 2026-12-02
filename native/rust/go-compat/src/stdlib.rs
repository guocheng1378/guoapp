//! Go 标准库对齐层：strconv.ParseFloat 与 net/url 的逐行等价实现。
//!
//! 这一层的存在原因：Go 的 ParseFloat / net/url 有大量方言行为（下划线规则、
//! hex 浮点、ErrRange、OmitHost、`///` 非权威、IPv6 校验、转义表差异），
//! 与 RFC 3986 / Rust 生态 crate 语义不一致，无法用现成 crate 替代，
//! 只能按 go1.27 源码逐行手写对齐。单元逻辑见 port.rs。

/// Go float64 → int（amd64 语义：越界/NaN 得 i64::MIN）。
pub fn go_f64_to_i64(f: f64) -> i64 {
    if f.is_nan() || f >= 9_223_372_036_854_775_808.0 || f < -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    f as i64
}

// ---------- Go strconv.ParseFloat 对齐 ----------

/// Go strconv underscoreOK：下划线必须夹在数字（或 base 前缀）之间。
pub fn underscore_ok(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0usize;
    // 可选符号
    if !b.is_empty() && (b[0] == b'-' || b[0] == b'+') {
        i = 1;
    }
    // 可选 base 前缀
    let mut hex = false;
    if b.len() >= i + 2 && b[i] == b'0' && (b[i + 1] | 0x20) == b'x' {
        hex = (b[i + 1] | 0x20) == b'x';
        i += 2;
    }
    let mut saw = '^';
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_digit() || (hex && c.is_ascii_hexdigit()) {
            saw = '0';
            i += 1;
            continue;
        }
        if c == b'_' {
            if saw != '0' {
                return false;
            }
            saw = '_';
            i += 1;
            continue;
        }
        if saw == '_' {
            return false;
        }
        saw = '!';
        i += 1;
    }
    saw != '_'
}

/// Go strconv.ParseFloat(s, 64)：十进制 / 0x 十六进制（必须带 p 指数）/
/// inf·infinity·nan（大小写不敏感，可带符号）/ 下划线；溢出得 ±Inf 且报错，
/// 下溢得 0 不报错。Err 统一表示语法错或 ErrRange（调用方都按跳过处理）。
pub fn go_parse_f64(s: &str) -> Result<f64, ()> {
    if s.is_empty() {
        return Err(());
    }
    // special：可选符号 + inf/infinity/nan（整串必须恰好是该值）
    let (neg, rest) = match s.as_bytes()[0] {
        b'+' => (false, &s[1..]),
        b'-' => (true, &s[1..]),
        _ => (false, s),
    };
    let lower = rest.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" {
        return Ok(if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    if lower == "nan" {
        return Ok(f64::NAN);
    }
    let bytes = rest.as_bytes();
    let is_hex = bytes.len() > 2 && bytes[0] == b'0' && (bytes[1] | 0x20) == b'x';
    if is_hex {
        return parse_hex_float(rest, neg);
    }
    parse_dec_float(rest, neg)
}

/// 十进制浮点：digits[.digits][e[sign]digits]，下划线按 Go 规则校验后剔除。
pub fn parse_dec_float(s: &str, neg: bool) -> Result<f64, ()> {
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut saw_dot = false;
    let mut saw_digits = false;
    let mut cleaned = String::with_capacity(b.len());
    while i < b.len() {
        let c = b[i];
        if c == b'_' {
            i += 1;
            continue;
        }
        if c == b'.' {
            if saw_dot {
                break;
            }
            saw_dot = true;
            cleaned.push('.');
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            saw_digits = true;
            cleaned.push(c as char);
            i += 1;
            continue;
        }
        break;
    }
    if !saw_digits {
        return Err(());
    }
    // 可选指数
    if i < b.len() && (b[i] | 0x20) == b'e' {
        cleaned.push('e');
        i += 1;
        if i >= b.len() {
            return Err(());
        }
        if b[i] == b'+' || b[i] == b'-' {
            cleaned.push(b[i] as char);
            i += 1;
        }
        let mut exp_digits = 0usize;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
            if b[i] != b'_' {
                exp_digits += 1;
                cleaned.push(b[i] as char);
            }
            i += 1;
        }
        if exp_digits == 0 {
            return Err(());
        }
    }
    if i != b.len() {
        return Err(()); // 尾部垃圾
    }
    if !underscore_ok(s) {
        return Err(());
    }
    let v: f64 = cleaned.parse().map_err(|_| ())?;
    if v.is_infinite() {
        return Err(()); // Go: ErrRange
    }
    Ok(if neg && !v.is_nan() { -v } else { v })
}

/// 0x 十六进制浮点：0x hexdigits[.hexdigits]p[sign]digits（指数必须存在）。
pub fn parse_hex_float(s: &str, neg: bool) -> Result<f64, ()> {
    let b = s.as_bytes();
    let mut i = 2usize; // 跳过 0x
    let mut saw_dot = false;
    let mut saw_digits = false;
    let mut mantissa: u64 = 0;
    let mut nd = 0usize; // 有效十六进制位数
    let mut dp: i64 = 0; // 小数点位置（十六进制位计）
    let mut trunc = false;
    while i < b.len() {
        let c = b[i];
        if c == b'_' {
            i += 1;
            continue;
        }
        if c == b'.' {
            if saw_dot {
                break;
            }
            saw_dot = true;
            i += 1;
            continue;
        }
        let d = match c {
            b'0'..=b'9' => (c - b'0') as u64,
            b'a'..=b'f' => (c - b'a' + 10) as u64,
            b'A'..=b'F' => (c - b'A' + 10) as u64,
            _ => break,
        };
        saw_digits = true;
        if c == b'0' && nd == 0 {
            dp -= 1; // 前导零
            i += 1;
            continue;
        }
        nd += 1;
        if nd <= 16 {
            mantissa = mantissa * 16 + d;
        } else {
            trunc = true;
        }
        i += 1;
    }
    if !saw_digits {
        return Err(());
    }
    if !saw_dot {
        dp = nd as i64;
    }
    dp *= 4;
    let nd_mant4 = (nd.min(16) * 4) as i64;
    // 必须有 p 指数
    if i >= b.len() || (b[i] | 0x20) != b'p' {
        return Err(());
    }
    i += 1;
    if i >= b.len() {
        return Err(());
    }
    let mut esign = 1i64;
    if b[i] == b'+' || b[i] == b'-' {
        if b[i] == b'-' {
            esign = -1;
        }
        i += 1;
    }
    let mut e: i64 = 0;
    let mut exp_digits = 0usize;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
        if b[i] != b'_' && e < 10000 {
            e = e * 10 + (b[i] - b'0') as i64;
        }
        i += 1;
        exp_digits += 1;
    }
    if exp_digits == 0 {
        return Err(());
    }
    if i != b.len() {
        return Err(());
    }
    if !underscore_ok(s) {
        return Err(());
    }
    let _ = trunc;
    let exp = dp - nd_mant4 + e * esign;
    let m = mantissa as f64;
    let v = if m == 0.0 {
        0.0
    } else {
        m * 2f64.powi(exp.clamp(-10000, 10000) as i32)
    };
    if v.is_infinite() {
        return Err(()); // Go: ErrRange
    }
    Ok(if neg { -v } else { v })
}

// ---------- Go net/url 对齐 ----------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Path,
    PathSegment,
    Host,
    Zone,
    UserPassword,
    Fragment,
}

/// Go shouldEscape（按 encoding_table.go 逐项核对）。
pub fn should_escape(c: u8, mode: Mode) -> bool {
    if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~') {
        return false;
    }
    if matches!(mode, Mode::Host | Mode::Zone)
        && matches!(
            c,
            b'!' | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'['
                | b']'
                | b'<'
                | b'>'
                | b'"'
        )
    {
        return false;
    }
    if matches!(
        c,
        b'$' | b'&' | b'+' | b',' | b'/' | b':' | b';' | b'=' | b'?' | b'@'
    ) {
        match mode {
            Mode::Path => return c == b'?',
            Mode::PathSegment => return c == b'/' || c == b';' || c == b',' || c == b'?',
            Mode::Host => return c == b':' || c == b'/',
            Mode::UserPassword => return true,
            Mode::Fragment => return false,
            // encodeZone：仅 / ? @ 需转义（按 encoding_table.go）
            Mode::Zone => return c == b'/' || c == b'?' || c == b'@',
        }
    }
    !(mode == Mode::Fragment && matches!(c, b'!' | b'(' | b')' | b'*'))
}

pub fn ishex(c: u8) -> bool {
    c.is_ascii_hexdigit()
}

pub fn unhex(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => c - b'A' + 10,
    }
}

/// Go escape（upperhex 大写输出）。
pub fn escape(s: &[u8], mode: Mode) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s {
        if should_escape(b, mode) {
            out.push_str(&format!("%{:02X}", b));
        } else {
            out.push(b as char);
        }
    }
    out
}

/// Go unescape（%XX 解码；encodeHost 限制 ASCII 转义与非法主机字符）。
pub fn unescape(s: &[u8], mode: Mode) -> Result<Vec<u8>, ()> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0usize;
    while i < s.len() {
        match s[i] {
            b'%' => {
                if i + 2 >= s.len() || !ishex(s[i + 1]) || !ishex(s[i + 2]) {
                    return Err(());
                }
                if mode == Mode::Host && unhex(s[i + 1]) < 8 && &s[i..i + 3] != b"%25" {
                    return Err(());
                }
                if mode == Mode::Zone {
                    let v = (unhex(s[i + 1]) << 4) | unhex(s[i + 2]);
                    if &s[i..i + 3] != b"%25" && v != b' ' && should_escape(v, Mode::Host) {
                        return Err(());
                    }
                }
                out.push((unhex(s[i + 1]) << 4) | unhex(s[i + 2]));
                i += 3;
            }
            c => {
                if (mode == Mode::Host || mode == Mode::Zone) && c < 0x80 && should_escape(c, mode)
                {
                    return Err(());
                }
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(out)
}

/// Go validEncoded（pchar 子集 + shouldEscape）。
pub fn valid_encoded(s: &[u8], mode: Mode) -> bool {
    for &b in s {
        match b {
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b':'
            | b'@' | b'[' | b']' | b'%' => {}
            _ => {
                if should_escape(b, mode) {
                    return false;
                }
            }
        }
    }
    true
}

#[derive(Clone, Debug, Default)]
pub struct UserInfo {
    pub username: Vec<u8>,
    pub password: Vec<u8>,
    pub password_set: bool,
}

impl UserInfo {
    /// Go Userinfo.String()：encodeUserPassword 转义（除 unreserved 外全转义）。
    pub fn to_escaped(&self) -> String {
        let mut s = escape(&self.username, Mode::UserPassword);
        if self.password_set {
            s.push(':');
            s.push_str(&escape(&self.password, Mode::UserPassword));
        }
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct GoUrl {
    pub scheme: String,
    pub opaque: String,
    pub user: Option<UserInfo>,
    pub host: Vec<u8>,
    pub path: Vec<u8>, // 解码后（可含任意字节）
    pub raw_path: Vec<u8>,
    pub raw_query: String,
    pub force_query: bool,
    pub fragment: Vec<u8>, // 解码后
    pub raw_fragment: Vec<u8>,
    pub omit_host: bool,
}

impl GoUrl {
    /// Go setPath。
    pub fn set_path(&mut self, p: &[u8]) -> Result<(), ()> {
        let path = unescape(p, Mode::Path)?;
        self.path = path;
        let escp = escape(&self.path, Mode::Path);
        if escp.as_bytes() == p {
            self.raw_path = Vec::new();
        } else {
            self.raw_path = p.to_vec();
        }
        Ok(())
    }

    /// Go setFragment。
    pub fn set_fragment(&mut self, f: &[u8]) -> Result<(), ()> {
        let frag = unescape(f, Mode::Fragment)?;
        self.fragment = frag;
        let escf = escape(&self.fragment, Mode::Fragment);
        if escf.as_bytes() == f {
            self.raw_fragment = Vec::new();
        } else {
            self.raw_fragment = f.to_vec();
        }
        Ok(())
    }

    /// Go EscapedPath。
    pub fn escaped_path(&self) -> Vec<u8> {
        if !self.raw_path.is_empty()
            && valid_encoded(&self.raw_path, Mode::Path)
            && let Ok(p) = unescape(&self.raw_path, Mode::Path)
            && p == self.path
        {
            return self.raw_path.clone();
        }
        if self.path == b"*" {
            return b"*".to_vec();
        }
        escape(&self.path, Mode::Path).into_bytes()
    }

    /// Go EscapedFragment。
    pub fn escaped_fragment(&self) -> Vec<u8> {
        if !self.raw_fragment.is_empty()
            && valid_encoded(&self.raw_fragment, Mode::Fragment)
            && let Ok(f) = unescape(&self.raw_fragment, Mode::Fragment)
            && f == self.fragment
        {
            return self.raw_fragment.clone();
        }
        escape(&self.fragment, Mode::Fragment).into_bytes()
    }

    pub fn is_abs(&self) -> bool {
        !self.scheme.is_empty()
    }

    /// Go URL.String()（含 OmitHost、%2F 前缀、./ 相对段保护）。
    pub fn to_url_string(&self) -> String {
        let mut buf = String::new();
        if !self.scheme.is_empty() {
            buf.push_str(&self.scheme);
            buf.push(':');
        }
        if !self.opaque.is_empty() {
            buf.push_str(&self.opaque);
        } else {
            if !self.scheme.is_empty() || !self.host.is_empty() || self.user.is_some() {
                if self.omit_host && self.host.is_empty() && self.user.is_none() {
                    // 省略空 host
                } else {
                    if !self.host.is_empty() || !self.path.is_empty() || self.user.is_some() {
                        buf.push_str("//");
                    }
                    if let Some(ui) = &self.user {
                        buf.push_str(&ui.to_escaped());
                        buf.push('@');
                    }
                    if !self.host.is_empty() {
                        buf.push_str(&escape(&self.host, Mode::Host));
                    }
                }
            }
            let mut path = self.escaped_path();
            if self.omit_host
                && self.host.is_empty()
                && self.user.is_none()
                && path.starts_with(b"//")
            {
                buf.push_str("%2F");
                path.remove(0);
            }
            if !path.is_empty() && path[0] != b'/' && !self.host.is_empty() {
                buf.push('/');
            }
            if buf.is_empty() {
                let seg_end = path.iter().position(|&b| b == b'/').unwrap_or(path.len());
                if path[..seg_end].contains(&b':') {
                    buf.push_str("./");
                }
            }
            buf.push_str(&String::from_utf8_lossy(&path));
        }
        if self.force_query || !self.raw_query.is_empty() {
            buf.push('?');
            buf.push_str(&self.raw_query);
        }
        if !self.fragment.is_empty() {
            buf.push('#');
            buf.push_str(&String::from_utf8_lossy(&self.escaped_fragment()));
        }
        buf
    }
}

/// Go getScheme：返回 (scheme, rest)。
pub fn get_scheme(raw: &[u8]) -> Result<(String, &[u8]), ()> {
    for i in 0..raw.len() {
        let c = raw[i];
        if c.is_ascii_alphabetic() {
            continue;
        }
        if c.is_ascii_digit() || c == b'+' || c == b'-' || c == b'.' {
            if i == 0 {
                return Ok((String::new(), raw));
            }
            continue;
        }
        if c == b':' {
            if i == 0 {
                return Err(());
            }
            return Ok((
                String::from_utf8_lossy(&raw[..i]).to_ascii_lowercase(),
                &raw[i + 1..],
            ));
        }
        return Ok((String::new(), raw));
    }
    Ok((String::new(), raw))
}

/// Go validOptionalPort。
pub fn valid_optional_port(port: &[u8]) -> bool {
    if port.is_empty() {
        return true;
    }
    if port[0] != b':' {
        return false;
    }
    port[1..].iter().all(|b| b.is_ascii_digit())
}

/// Go validUserinfo。
pub fn valid_userinfo(s: &[u8]) -> bool {
    // 按 rune 迭代；非 ASCII rune 一律拒绝
    let mut i = 0usize;
    while i < s.len() {
        let b = s[i];
        if b < 0x80 {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => {}
                b'-' | b'.' | b'_' | b':' | b'~' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')'
                | b'*' | b'+' | b',' | b';' | b'=' | b'%' | b'@' => {}
                _ => return false,
            }
            i += 1;
        } else {
            return false; // 多字节 rune 不在允许集合
        }
    }
    true
}

/// netip 风格严格 IPv4（拒绝前导零、越界、段数不符）。
pub fn parse_ipv4_strict(s: &[u8]) -> bool {
    let mut rest = s;
    for idx in 0..4 {
        let mut off = 0usize;
        let mut acc: u32 = 0;
        while off < rest.len() && rest[off].is_ascii_digit() {
            acc = acc * 10 + (rest[off] - b'0') as u32;
            if acc > 255 {
                return false;
            }
            off += 1;
        }
        if off == 0 {
            return false;
        }
        if off > 1 && rest[0] == b'0' {
            return false; // 前导零
        }
        rest = &rest[off..];
        if idx < 3 {
            if rest.is_empty() || rest[0] != b'.' {
                return false;
            }
            rest = &rest[1..];
        }
    }
    rest.is_empty()
}

/// netip parseIPv6 的校验版（true = 合法 IPv6 地址）。
pub fn parse_ipv6_body(s: &[u8]) -> bool {
    let mut s = s;
    let mut ellipsis: i64 = -1;
    if s.len() >= 2 && s[0] == b':' && s[1] == b':' {
        ellipsis = 0;
        s = &s[2..];
        if s.is_empty() {
            return true; // 未指定地址（可带 zone）
        }
    }
    let mut i = 0usize; // 已填充字节数（步进 2）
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
            if off > 3 {
                return false; // 组超过 4 位
            }
            if acc > 0xFFFF {
                return false;
            }
            off += 1;
        }
        if off == 0 {
            return false; // 组至少一位
        }
        if off < s.len() && s[off] == b'.' {
            // 尾嵌 IPv4
            if ellipsis < 0 && i != 12 {
                return false;
            }
            if i + 4 > 16 {
                return false;
            }
            if !parse_ipv4_strict(s) {
                return false;
            }
            i += 4;
            break;
        }
        i += 2;
        s = &s[off..];
        if s.is_empty() {
            break;
        }
        if s[0] != b':' {
            return false;
        }
        if s.len() == 1 {
            return false; // 冒号后必须还有内容
        }
        s = &s[1..];
        if s[0] == b':' {
            if ellipsis >= 0 {
                return false; // 多个 ::
            }
            ellipsis = i as i64;
            s = &s[1..];
            if s.is_empty() {
                break;
            }
        }
    }
    if !s.is_empty() {
        return false;
    }
    if i < 16 {
        if ellipsis < 0 {
            return false; // 位数不足且无 ::
        }
    } else if ellipsis >= 0 {
        return false; // :: 必须至少展开一组零
    }
    true
}

/// netip.ParseAddr 且非 IPv4（parseHost 的 IP-literal 要求）。
pub fn parse_ipv6_addr(s: &[u8]) -> bool {
    if s.is_empty() {
        return false;
    }
    let addr = match s.iter().position(|&b| b == b'%') {
        Some(i) => {
            if i + 1 >= s.len() {
                return false; // zone 非空
            }
            &s[..i]
        }
        None => s,
    };
    if !addr.contains(&b':') {
        return false; // IPv4 → Is4 → invalid IP-literal
    }
    parse_ipv6_body(addr)
}

/// Go parseHost（含 IPv6 括号、http/https 严格冒号、encodeHost 校验）。
pub fn parse_host(scheme: &str, host: &[u8]) -> Result<Vec<u8>, ()> {
    let open = host.iter().rposition(|&b| b == b'[');
    if let Some(oi) = open {
        if oi > 0 {
            return Err(()); // invalid IP-literal
        }
        let close = host.iter().rposition(|&b| b == b']').ok_or(())?;
        let colon_port = &host[close + 1..];
        if !valid_optional_port(colon_port) {
            return Err(());
        }
        let unescaped_colon_port = unescape(colon_port, Mode::Host)?;
        let hostname = &host[1..close];
        let unescaped_hostname: Vec<u8> = match hostname.windows(3).position(|w| w == b"%25") {
            Some(zi) => {
                let mut v = unescape(&hostname[..zi], Mode::Host)?;
                v.extend(unescape(&hostname[zi..], Mode::Zone)?);
                v
            }
            None => unescape(hostname, Mode::Host)?,
        };
        if !parse_ipv6_addr(&unescaped_hostname) {
            return Err(());
        }
        let mut out = Vec::with_capacity(unescaped_hostname.len() + 2);
        out.push(b'[');
        out.extend_from_slice(&unescaped_hostname);
        out.push(b']');
        out.extend_from_slice(&unescaped_colon_port);
        return Ok(out);
    }
    if let Some(first_colon) = host.iter().position(|&b| b == b':') {
        let last_colon = host.iter().rposition(|&b| b == b':').unwrap();
        let mut i = first_colon;
        if last_colon != first_colon && !(scheme == "http" || scheme == "https") {
            i = last_colon; // 非 http(s) 允许逗号库式多冒号
        }
        if !valid_optional_port(&host[i..]) {
            return Err(());
        }
    }
    unescape(host, Mode::Host)
}

/// Go parseAuthority。
pub fn parse_authority(scheme: &str, authority: &[u8]) -> Result<(Option<UserInfo>, Vec<u8>), ()> {
    let at = authority.iter().rposition(|&b| b == b'@');
    let hostpart = match at {
        Some(i) => &authority[i + 1..],
        None => authority,
    };
    let host = parse_host(scheme, hostpart)?;
    let at = match at {
        Some(i) => i,
        None => return Ok((None, host)),
    };
    let userinfo = &authority[..at];
    if !valid_userinfo(userinfo) {
        return Err(());
    }
    match userinfo.iter().position(|&b| b == b':') {
        None => {
            let username = unescape(userinfo, Mode::UserPassword)?;
            Ok((
                Some(UserInfo {
                    username,
                    password: Vec::new(),
                    password_set: false,
                }),
                host,
            ))
        }
        Some(colon) => {
            let username = unescape(&userinfo[..colon], Mode::UserPassword)?;
            let password = unescape(&userinfo[colon + 1..], Mode::UserPassword)?;
            Ok((
                Some(UserInfo {
                    username,
                    password,
                    password_set: true,
                }),
                host,
            ))
        }
    }
}

/// Go parse（viaRequest=false）。
pub fn parse_inner(raw: &[u8]) -> Result<GoUrl, ()> {
    if raw.iter().any(|&b| b < 0x20 || b == 0x7f) {
        return Err(());
    }
    if raw == b"*" {
        return Ok(GoUrl {
            path: b"*".to_vec(),
            ..Default::default()
        });
    }
    let (scheme, rest) = get_scheme(raw)?;
    // ForceQuery / RawQuery
    let qcount = rest.iter().filter(|&&b| b == b'?').count();
    let (rest, raw_query, force_query) = if rest.ends_with(b"?") && qcount == 1 {
        (&rest[..rest.len() - 1], &b""[..], true)
    } else if let Some(i) = rest.iter().position(|&b| b == b'?') {
        (&rest[..i], &rest[i + 1..], false)
    } else {
        (rest, &b""[..], false)
    };
    let mut url = GoUrl {
        scheme,
        raw_query: String::from_utf8(raw_query.to_vec()).map_err(|_| ())?,
        force_query,
        ..Default::default()
    };
    let rest_starts_slash = rest.first() == Some(&b'/');
    if !rest_starts_slash {
        if !url.scheme.is_empty() {
            // RFC 3986 根路径视为 opaque
            url.opaque = String::from_utf8(rest.to_vec()).map_err(|_| ())?;
            return Ok(url);
        }
        // 相对引用首段不能含冒号
        let seg_end = rest.iter().position(|&b| b == b'/').unwrap_or(rest.len());
        if rest[..seg_end].contains(&b':') {
            return Err(());
        }
    }
    let starts_slash2 = rest.starts_with(b"//");
    let starts_slash3 = rest.starts_with(b"///");
    if (!url.scheme.is_empty() || !starts_slash3) && starts_slash2 {
        let after = &rest[2..];
        let end = after.iter().position(|&b| b == b'/').unwrap_or(after.len());
        let authority = &after[..end];
        let path_rest = &after[end..];
        let (user, host) = parse_authority(&url.scheme, authority)?;
        url.user = user;
        url.host = host;
        url.set_path(path_rest)?;
    } else if !url.scheme.is_empty() && rest_starts_slash {
        // 空 host（OmitHost）
        url.omit_host = true;
        url.set_path(rest)?;
    } else {
        url.set_path(rest)?;
    }
    Ok(url)
}

/// Go Parse（先切 #frag）。
pub fn url_parse(raw: &str) -> Result<GoUrl, ()> {
    let b = raw.as_bytes();
    let (u_part, frag) = match b.iter().position(|&c| c == b'#') {
        Some(i) => (&b[..i], Some(&b[i + 1..])),
        None => (b, None),
    };
    let mut url = parse_inner(u_part)?;
    if let Some(f) = frag {
        if f.is_empty() {
            return Ok(url);
        }
        url.set_fragment(f)?;
    }
    Ok(url)
}

/// Go resolvePath（对转义路径操作；始终补前导 '/'，处理 "//" 剥离与结尾点段）。
pub fn resolve_path(base: &[u8], r: &[u8]) -> Vec<u8> {
    let full: Vec<u8> = if r.is_empty() {
        base.to_vec()
    } else if r[0] != b'/' {
        let i = base
            .iter()
            .rposition(|&b| b == b'/')
            .map(|p| p + 1)
            .unwrap_or(0);
        let mut f = base[..i].to_vec();
        f.extend_from_slice(r);
        f
    } else {
        r.to_vec()
    };
    if full.is_empty() {
        return Vec::new();
    }
    let mut dst: Vec<u8> = Vec::with_capacity(full.len() + 1);
    dst.push(b'/');
    let mut remaining: &[u8] = &full;
    let mut first = true;
    // 最后一段是否为 "." 或 ".."（Go 原版据此补尾斜杠）
    let mut last_was_dot;
    loop {
        let (elem, rem, found) = match remaining.iter().position(|&b| b == b'/') {
            Some(i) => (&remaining[..i], &remaining[i + 1..], true),
            None => (remaining, &remaining[remaining.len()..], false),
        };
        remaining = rem;
        match elem {
            b"." => {
                first = false;
                last_was_dot = true;
            }
            b".." => {
                match dst[1..].iter().rposition(|&b| b == b'/') {
                    Some(i) => {
                        dst.truncate(i + 1);
                    }
                    None => {
                        dst.truncate(1);
                    }
                }
                first = dst.len() == 1;
                last_was_dot = true;
            }
            _ => {
                if !first {
                    dst.push(b'/');
                }
                dst.extend_from_slice(elem);
                first = false;
                last_was_dot = false;
            }
        }
        if !found {
            break;
        }
    }
    if last_was_dot {
        dst.push(b'/');
    }
    if dst.len() > 1 && dst[1] == b'/' {
        dst.remove(0);
    }
    dst
}

/// Go URL.ResolveReference（按 go1.27 源码逐行对齐）。
pub fn resolve_reference(base: &GoUrl, r: &GoUrl) -> GoUrl {
    let mut out = r.clone();
    if r.scheme.is_empty() {
        out.scheme = base.scheme.clone();
    }
    if !r.scheme.is_empty() || !r.host.is_empty() || r.user.is_some() {
        // absoluteURI / net_path：路径取 ref 并去点段
        let esc = resolve_path(&r.escaped_path(), b"");
        let _ = out.set_path(&esc);
        return out;
    }
    if !r.opaque.is_empty() {
        out.user = None;
        out.host = Vec::new();
        out.path = Vec::new();
        return out;
    }
    if r.path.is_empty() && !r.force_query && r.raw_query.is_empty() {
        // 空路径：查询取 base；片段 ref 为空时也继承 base
        out.raw_query = base.raw_query.clone();
        if r.fragment.is_empty() {
            out.fragment = base.fragment.clone();
            out.raw_fragment = base.raw_fragment.clone();
        }
    }
    if r.path.is_empty() && !base.opaque.is_empty() {
        out.opaque = base.opaque.clone();
        out.user = None;
        out.host = Vec::new();
        out.path = Vec::new();
        return out;
    }
    // abs_path / rel_path：继承 base 的 host 与 user
    out.host = base.host.clone();
    out.user = base.user.clone();
    let esc = resolve_path(&base.escaped_path(), &r.escaped_path());
    let _ = out.set_path(&esc);
    out
}

// ---------- Go strings / html 的字符串对齐 ----------

/// Go strings.Fields + Join：按 Unicode 空白切分后用单空格连接。
pub fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Go html.UnescapeString：委托 htmlent 的全表忠实移植。
pub fn unescape_html(s: &str) -> String {
    crate::htmlent::unescape_string(s)
}

/// Go strings.ToLower 近似：ASCII 直接小写，非 ASCII 取简单小写映射首字符。
pub fn go_to_lower(s: &str) -> String {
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

/// Go strings.EqualFold 近似：逐字符简单大小写折叠比较。
pub fn equal_fold(a: &str, b: &str) -> bool {
    let mut ia = a.chars();
    let mut ib = b.chars();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                if x == y {
                    continue;
                }
                let fx = if x.is_ascii() {
                    x.to_ascii_lowercase()
                } else {
                    x.to_lowercase().next().unwrap_or(x)
                };
                let fy = if y.is_ascii() {
                    y.to_ascii_lowercase()
                } else {
                    y.to_lowercase().next().unwrap_or(y)
                };
                if fx != fy {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// Go URL.Hostname（net/url splitHostPort）：末位合法端口剥离 + IPv6 方括号剥离。
pub fn url_hostname_bytes(host: &[u8]) -> String {
    let host_str = String::from_utf8_lossy(host).to_string();
    let mut host = host_str.as_str();
    if let Some(colon) = host.rfind(':') {
        let port = &host[colon..];
        let valid = port.len() == 1 || port[1..].bytes().all(|b| b.is_ascii_digit());
        if valid {
            host = &host[..colon];
        }
    }
    if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
        host = &host[1..host.len() - 1];
    }
    host.to_string()
}

// ---------- Go path/filepath.Clean / Join / IsAbs（unix 分隔符） ----------

/// Go path/filepath.Clean：纯词法归一化（不碰文件系统）。
pub fn go_path_clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let rooted = path.starts_with('/');
    let bytes = path.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut dotdot = 0usize;
    let (mut r, mut dot) = (0usize, 0usize);
    if rooted {
        out.push(b'/');
        r = 1;
        dot = 1;
        dotdot = 1;
    }
    while r < bytes.len() {
        if bytes[r] == b'/' {
            r += 1;
        } else if bytes[r] == b'.' && (r + 1 == bytes.len() || bytes[r + 1] == b'/') {
            r += 1;
        } else if bytes[r] == b'.' && bytes[r + 1] == b'.' && (r + 2 == bytes.len() || bytes[r + 2] == b'/') {
            r += 2;
            if out.len() > dotdot {
                // 回退到上一段
                let mut i = out.len() - 1;
                while i > dotdot && out[i] != b'/' {
                    i -= 1;
                }
                out.truncate(i);
            } else if !rooted {
                if !out.is_empty() {
                    out.push(b'/');
                }
                out.extend_from_slice(b"..");
                dotdot = out.len();
            }
        } else {
            if (rooted && out.len() != 1) || (!rooted && !out.is_empty()) {
                out.push(b'/');
            }
            while r < bytes.len() && bytes[r] != b'/' {
                out.push(bytes[r]);
                r += 1;
            }
            dot = out.len();
        }
    }
    let _ = dot;
    if out.is_empty() {
        return ".".to_string();
    }
    String::from_utf8(out).unwrap_or_else(|_| ".".to_string())
}

/// Go path/filepath.IsAbs（unix：以 / 开头）。
pub fn go_path_is_abs(path: &str) -> bool {
    path.starts_with('/')
}

/// Go path/filepath.Join：非空元素以 / 连接后 Clean。
pub fn go_path_join(parts: &[&str]) -> String {
    let joined: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    if joined.is_empty() {
        return String::new();
    }
    go_path_clean(&joined.join("/"))
}
