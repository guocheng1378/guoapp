//! Port of `x/net@v0.48.0/html` 的 token.go（词法分析器）与 doctype.go（parseDoctype）。
//!
//! 语义对齐要点：
//! - Tokenizer 以整段输入为缓冲（等价 strings.Reader 全量可读），readByte 在缓冲耗尽时置 EOF 错误；
//! - maxBuf 在每次读字节后检查 raw 区间长度，超限置 "max buffer exceeded"；
//! - readScript 的 goto 状态机改写为枚举状态循环，转移逐一对应；
//! - Go 的 copy/memmove 语义用 copy_within；数值与游标运算对齐 Go 回绕行为；
//! - Token() 不含 atom 表：DataAtom 省略，Data = 小写标签名（与 atom 命中/未命中结果一致）。

#![forbid(unsafe_code)]

pub use go_compat::json::go_quote;

pub const ERR_EOF: &str = "EOF";
pub const ERR_BUFFER_EXCEEDED: &str = "max buffer exceeded";

/// token.go TokenType。
pub type TokenType = i32;
pub const ERROR_TOKEN: TokenType = 0;
pub const TEXT_TOKEN: TokenType = 1;
pub const START_TAG_TOKEN: TokenType = 2;
pub const END_TAG_TOKEN: TokenType = 3;
pub const SELF_CLOSING_TAG_TOKEN: TokenType = 4;
pub const COMMENT_TOKEN: TokenType = 5;
pub const DOCTYPE_TOKEN: TokenType = 6;

/// parse.go whitespace 常量。
pub const WHITESPACE: &[u8] = b" \t\r\n\x0c";

pub fn is_ws(c: u8) -> bool {
    WHITESPACE.contains(&c)
}

/// escape.go lower：仅 ASCII A-Z 小写化。
pub fn lower(b: &[u8]) -> Vec<u8> {
    b.iter()
        .map(|c| {
            if c.is_ascii_uppercase() {
                c + (b'a' - b'A')
            } else {
                *c
            }
        })
        .collect()
}

/// Go strings.ToLower：逐 rune 简单映射（取展开首字符，İ→i 单字符）。
pub fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

/// Go utf8.DecodeRune：按 Go 的接受区间解码一个 rune；无效/不完整返回 (U+FFFD, 1)。
pub fn go_decode_rune(b: &[u8], i: usize) -> (char, usize) {
    let b0 = b[i];
    if b0 < 0x80 {
        return (b0 as char, 1);
    }
    let (need, first_lo, first_hi) = match b0 {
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

/// Go encoding/json 的字符串字节语义：无效字节逐个替换 U+FFFD（非最长序列）。
pub fn go_lossy(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let (ch, n) = go_decode_rune(b, i);
        out.push(ch);
        i += n;
    }
    out
}

/// Go strings.ToLower 的字节版：无效字节逐个 U+FFFD，有效 rune 简单映射。
pub fn go_to_lower_bytes(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let (ch, n) = go_decode_rune(b, i);
        out.push(ch.to_lowercase().next().unwrap_or(ch));
        i += n;
    }
    out
}

// ---- 复用第 20 单元已收口的 escape 层（escape.go 的字节版本） ----

pub const ESCAPED_CHARS: &[u8] = b"&'<>\"\r";

/// escape(w, s) 的字节版：转义 & ' < > " \r，其余字节原样透传。
pub fn escape_bytes(s: &[u8]) -> Vec<u8> {
    if !s.iter().any(|c| ESCAPED_CHARS.contains(c)) {
        return s.to_vec();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.iter().position(|c| ESCAPED_CHARS.contains(c)) {
        out.extend_from_slice(&rest[..i]);
        let esc: &[u8] = match rest[i] {
            b'&' => b"&amp;",
            b'\'' => b"&#39;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&#34;",
            b'\r' => b"&#13;",
            _ => unreachable!(),
        };
        out.extend_from_slice(esc);
        rest = &rest[i + 1..];
    }
    out.extend_from_slice(rest);
    out
}

/// escapeComment 的字节版：转义所有 '&'，'>' 仅在起始位置或前驱为 '!'/'-' 时转义。
pub fn escape_comment_bytes(s: &[u8]) -> Vec<u8> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0usize;
    for j in 0..s.len() {
        let escaped: &[u8] = match s[j] {
            b'&' => b"&amp;",
            b'>' => {
                if j > 0 {
                    let prev = s[j - 1];
                    if prev != b'!' && prev != b'-' {
                        continue;
                    }
                }
                b"&gt;"
            }
            _ => continue,
        };
        if i < j {
            out.extend_from_slice(&s[i..j]);
        }
        out.extend_from_slice(escaped);
        i = j + 1;
    }
    if i < s.len() {
        out.extend_from_slice(&s[i..]);
    }
    out
}

// ---- 实体解转义（entity.go/escape.go，第 20 单元同款实现） ----

mod entity_table {
    include!("../../portapi-html-entity-rs/src/entity_table.rs");
}
use entity_table::{ENTITY, ENTITY2};

pub const LONGEST_ENTITY_WITHOUT_SEMICOLON: usize = 6;

pub const REPLACEMENT_TABLE: [u32; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

pub fn normalize_rune(x: i32) -> char {
    if !(0..=0x10FFFF).contains(&x) || (0xD800..=0xDFFF).contains(&x) {
        '\u{FFFD}'
    } else {
        char::from_u32(x as u32).unwrap_or('\u{FFFD}')
    }
}

pub fn encode_rune_into(b: &mut [u8], dst: usize, x: i32) -> usize {
    normalize_rune(x).encode_utf8(&mut b[dst..]).len()
}

pub fn lookup_entity(name: &str) -> Option<u32> {
    ENTITY
        .binary_search_by(|(k, _)| k.as_bytes().cmp(name.as_bytes()))
        .ok()
        .map(|i| ENTITY[i].1)
}

pub fn lookup_entity2(name: &str) -> Option<[u32; 2]> {
    ENTITY2
        .binary_search_by(|(k, _)| k.as_bytes().cmp(name.as_bytes()))
        .ok()
        .map(|i| ENTITY2[i].1)
}

pub fn unescape_entity(b: &mut [u8], dst: usize, src: usize, attribute: bool) -> (usize, usize) {
    let s = &b[src..];
    let mut i = 1usize;

    if s.len() <= 1 {
        b[dst] = b[src];
        return (dst + 1, src + 1);
    }

    if s[i] == b'#' {
        if s.len() <= 3 {
            b[dst] = b[src];
            return (dst + 1, src + 1);
        }
        i += 1;
        let mut c = s[i];
        let mut hex = false;
        if c == b'x' || c == b'X' {
            hex = true;
            i += 1;
        }

        let mut x: i32 = 0;
        while i < s.len() {
            c = s[i];
            i += 1;
            if hex {
                if c.is_ascii_digit() {
                    x = x.wrapping_mul(16).wrapping_add((c as i32) - ('0' as i32));
                    continue;
                } else if c.is_ascii_lowercase() {
                    x = x
                        .wrapping_mul(16)
                        .wrapping_add((c as i32) - ('a' as i32) + 10);
                    continue;
                } else if c.is_ascii_uppercase() {
                    x = x
                        .wrapping_mul(16)
                        .wrapping_add((c as i32) - ('A' as i32) + 10);
                    continue;
                }
            } else if c.is_ascii_digit() {
                x = x.wrapping_mul(10).wrapping_add((c as i32) - ('0' as i32));
                continue;
            }
            if c != b';' {
                i -= 1;
            }
            break;
        }

        if i <= 3 {
            b[dst] = b[src];
            return (dst + 1, src + 1);
        }

        let xu = if (0x80..=0x9F).contains(&x) {
            REPLACEMENT_TABLE[(x - 0x80) as usize]
        } else if x == 0 || (0xD800..=0xDFFF).contains(&x) || x > 0x10FFFF {
            0xFFFD
        } else {
            x as u32
        };

        let n = encode_rune_into(b, dst, xu as i32);
        return (dst + n, src + i);
    }

    while i < s.len() {
        let c = s[i];
        i += 1;
        if c.is_ascii_alphanumeric() {
            continue;
        }
        if c != b';' {
            i -= 1;
        }
        break;
    }

    let entity_name = std::str::from_utf8(&s[1..i]).unwrap_or("");
    if entity_name.is_empty() {
        // 无操作。
    } else if attribute
        && entity_name.as_bytes()[entity_name.len() - 1] != b';'
        && s.len() > i
        && s[i] == b'='
    {
        // 属性值里 `&x=` 视为字面量。
    } else if let Some(x) = lookup_entity(entity_name) {
        let n = encode_rune_into(b, dst, x as i32);
        return (dst + n, src + i);
    } else if let Some(x) = lookup_entity2(entity_name) {
        let dst1 = dst + encode_rune_into(b, dst, x[0] as i32);
        let dst2 = dst1 + encode_rune_into(b, dst1, x[1] as i32);
        return (dst2, src + i);
    } else if !attribute {
        let max_len = std::cmp::min(entity_name.len() - 1, LONGEST_ENTITY_WITHOUT_SEMICOLON);
        let mut j = max_len;
        while j > 1 {
            if let Some(x) = lookup_entity(&entity_name[..j]) {
                let n = encode_rune_into(b, dst, x as i32);
                return (dst + n, src + j + 1);
            }
            j -= 1;
        }
    }

    let dst1 = dst + i;
    let src1 = src + i;
    b.copy_within(src..src1, dst);
    (dst1, src1)
}

pub fn unescape(b: &mut Vec<u8>, attribute: bool) -> Vec<u8> {
    for i in 0..b.len() {
        if b[i] == b'&' {
            let (mut dst, mut src) = unescape_entity(b, i, i, attribute);
            while src < b.len() {
                let c = b[src];
                if c == b'&' {
                    let (d, s) = unescape_entity(b, dst, src, attribute);
                    dst = d;
                    src = s;
                } else {
                    b[dst] = c;
                    dst += 1;
                    src += 1;
                }
            }
            b.truncate(dst);
            return std::mem::take(b);
        }
    }
    std::mem::take(b)
}

// ---- Tokenizer 本体 ----

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

pub struct Tokenizer {
    /// 整段输入（等价 strings.Reader 全量可读的缓冲）。
    pub buf: Vec<u8>,
    pub tt: TokenType,
    /// 首个错误：EOF 或 max buffer exceeded；一旦置位不再清除。
    pub err: Option<&'static str>,
    pub raw: Span,
    pub data: Span,
    pub pending_attr: [Span; 2],
    pub attr: Vec<[Span; 2]>,
    pub n_attr_returned: usize,
    pub raw_tag: String,
    pub text_is_raw: bool,
    pub convert_nul: bool,
    pub allow_cdata: bool,
    pub max_buf: usize,
}

impl Tokenizer {
    pub fn new(input: Vec<u8>, context_tag: &str, allow_cdata: bool, max_buf: i64) -> Self {
        let mut raw_tag = String::new();
        if !context_tag.is_empty() {
            let s = go_to_lower(context_tag);
            match s.as_str() {
                "iframe" | "noembed" | "noframes" | "noscript" | "plaintext" | "script"
                | "style" | "title" | "textarea" | "xmp" => raw_tag = s,
                _ => {}
            }
        }
        Tokenizer {
            buf: input,
            tt: ERROR_TOKEN,
            err: None,
            raw: Span::default(),
            data: Span::default(),
            pending_attr: [Span::default(), Span::default()],
            attr: Vec::new(),
            n_attr_returned: 0,
            raw_tag,
            text_is_raw: false,
            convert_nul: false,
            allow_cdata,
            max_buf: max_buf.max(0) as usize,
        }
    }

    /// Port of `readByte`：缓冲耗尽视作从 Reader 读取（整段输入，读尽即 EOF）。
    pub fn read_byte(&mut self) -> u8 {
        if self.raw.end >= self.buf.len() {
            self.err = Some(ERR_EOF);
            return 0;
        }
        let x = self.buf[self.raw.end];
        self.raw.end += 1;
        if self.max_buf > 0 && self.raw.end - self.raw.start >= self.max_buf {
            self.err = Some(ERR_BUFFER_EXCEEDED);
            return 0;
        }
        x
    }

    /// Port of `Raw`：当前 token 的原始字节。
    pub fn raw_bytes(&self) -> &[u8] {
        &self.buf[self.raw.start..self.raw.end]
    }

    pub fn skip_white_space(&mut self) {
        if self.err.is_some() {
            return;
        }
        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                return;
            }
            if is_ws(c) {
                continue;
            }
            self.raw.end -= 1;
            return;
        }
    }

    /// Port of `readRawOrRCDATA`：读到 `</rawTag>` 或 EOF。
    pub fn read_raw_or_rcdata(&mut self) {
        if self.raw_tag == "script" {
            self.read_script();
            self.text_is_raw = true;
            self.raw_tag = String::new();
            return;
        }
        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                break;
            }
            if c != b'<' {
                continue;
            }
            let c2 = self.read_byte();
            if self.err.is_some() {
                break;
            }
            if c2 != b'/' {
                self.raw.end -= 1;
                continue;
            }
            if self.read_raw_end_tag() || self.err.is_some() {
                break;
            }
        }
        self.data.end = self.raw.end;
        // textarea/title 的 RCDATA 可含实体。
        self.text_is_raw = self.raw_tag != "textarea" && self.raw_tag != "title";
        self.raw_tag = String::new();
    }

    /// Port of `readRawEndTag`：尝试读 `</rawTag>`，成功则回退游标并返回 true。
    pub fn read_raw_end_tag(&mut self) -> bool {
        let tag = self.raw_tag.clone();
        let tag_bytes = tag.as_bytes();
        for &expected in tag_bytes {
            let c = self.read_byte();
            if self.err.is_some() {
                return false;
            }
            if c != expected && c != expected.wrapping_sub(b'a' - b'A') {
                self.raw.end -= 1;
                return false;
            }
        }
        let c = self.read_byte();
        if self.err.is_some() {
            return false;
        }
        if is_ws(c) || c == b'/' || c == b'>' {
            // 前导 "</" 加末字符 c。
            self.raw.end -= 3 + tag.len();
            return true;
        }
        self.raw.end -= 1;
        false
    }

    /// Port of `readScript`：读到 `</script>`，遵循转义/隐藏闭合标签的复杂规则。
    /// goto 状态机改写为枚举循环。
    pub fn read_script(&mut self) {
        #[derive(Clone, Copy, PartialEq)]
        enum S {
            Data,
            DataLT,
            DataEndTagOpen,
            EscapeStart,
            EscapeStartDash,
            Escaped,
            EscapedDash,
            EscapedDashDash,
            EscapedLT,
            EscapedEndTagOpen,
            DoubleEscapeStart,
            DoubleEscaped,
            DoubleEscapedDash,
            DoubleEscapedDashDash,
            DoubleEscapedLT,
            DoubleEscapeEnd,
        }
        let mut st = S::Data;
        loop {
            match st {
                S::Data => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    if c == b'<' {
                        st = S::DataLT;
                    }
                }
                S::DataLT => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    match c {
                        b'/' => st = S::DataEndTagOpen,
                        b'!' => st = S::EscapeStart,
                        _ => {
                            self.raw.end -= 1;
                            st = S::Data;
                        }
                    }
                }
                S::DataEndTagOpen => {
                    if self.read_raw_end_tag() || self.err.is_some() {
                        break;
                    }
                    st = S::Data;
                }
                S::EscapeStart => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    if c == b'-' {
                        st = S::EscapeStartDash;
                    } else {
                        self.raw.end -= 1;
                        st = S::Data;
                    }
                }
                S::EscapeStartDash => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    if c == b'-' {
                        st = S::EscapedDashDash;
                    } else {
                        self.raw.end -= 1;
                        st = S::Data;
                    }
                }
                S::Escaped => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    match c {
                        b'-' => st = S::EscapedDash,
                        b'<' => st = S::EscapedLT,
                        _ => st = S::Escaped,
                    }
                }
                S::EscapedDash => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    match c {
                        b'-' => st = S::EscapedDashDash,
                        b'<' => st = S::EscapedLT,
                        _ => st = S::Escaped,
                    }
                }
                S::EscapedDashDash => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    match c {
                        b'-' => st = S::EscapedDashDash,
                        b'<' => st = S::EscapedLT,
                        b'>' => st = S::Data,
                        _ => st = S::Escaped,
                    }
                }
                S::EscapedLT => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    if c == b'/' {
                        st = S::EscapedEndTagOpen;
                    } else if c.is_ascii_alphabetic() {
                        st = S::DoubleEscapeStart;
                    } else {
                        self.raw.end -= 1;
                        st = S::Data;
                    }
                }
                S::EscapedEndTagOpen => {
                    if self.read_raw_end_tag() || self.err.is_some() {
                        break;
                    }
                    st = S::Escaped;
                }
                S::DoubleEscapeStart => {
                    self.raw.end -= 1;
                    let mut i = 0usize;
                    let mut matched = true;
                    while i < b"script".len() {
                        let c = self.read_byte();
                        if self.err.is_some() {
                            self.data.end = self.raw.end;
                            return;
                        }
                        if c != b"script"[i] && c != b"SCRIPT"[i] {
                            self.raw.end -= 1;
                            matched = false;
                            break;
                        }
                        i += 1;
                    }
                    if !matched {
                        st = S::Escaped;
                        continue;
                    }
                    let c = self.read_byte();
                    if self.err.is_some() {
                        self.data.end = self.raw.end;
                        return;
                    }
                    if is_ws(c) || c == b'/' || c == b'>' {
                        st = S::DoubleEscaped;
                    } else {
                        self.raw.end -= 1;
                        st = S::Escaped;
                    }
                }
                S::DoubleEscaped => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    match c {
                        b'-' => st = S::DoubleEscapedDash,
                        b'<' => st = S::DoubleEscapedLT,
                        _ => st = S::DoubleEscaped,
                    }
                }
                S::DoubleEscapedDash => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    match c {
                        b'-' => st = S::DoubleEscapedDashDash,
                        b'<' => st = S::DoubleEscapedLT,
                        _ => st = S::DoubleEscaped,
                    }
                }
                S::DoubleEscapedDashDash => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    match c {
                        b'-' => st = S::DoubleEscapedDashDash,
                        b'<' => st = S::DoubleEscapedLT,
                        b'>' => st = S::Data,
                        _ => st = S::DoubleEscaped,
                    }
                }
                S::DoubleEscapedLT => {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    if c == b'/' {
                        st = S::DoubleEscapeEnd;
                    } else {
                        self.raw.end -= 1;
                        st = S::DoubleEscaped;
                    }
                }
                S::DoubleEscapeEnd => {
                    if self.read_raw_end_tag() {
                        self.raw.end += b"</script>".len();
                        st = S::Escaped;
                        continue;
                    }
                    if self.err.is_some() {
                        break;
                    }
                    st = S::DoubleEscaped;
                }
            }
        }
        self.data.end = self.raw.end;
    }

    /// Port of `readComment`：读下一个注释 token，起始 `<!--` 已消费。
    pub fn read_comment(&mut self) {
        self.data.start = self.raw.end;
        let mut dash_count = 0;
        let mut beginning = true;
        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                self.data.end = self.calculate_abrupt_comment_data_end();
                break;
            }
            match c {
                b'-' => {
                    dash_count += 1;
                    continue;
                }
                b'>' => {
                    if dash_count >= 2 || beginning {
                        self.data.end = self.raw.end - b"-->".len();
                        break;
                    }
                }
                b'!' if dash_count >= 2 => {
                    let c2 = self.read_byte();
                    if self.err.is_some() {
                        self.data.end = self.calculate_abrupt_comment_data_end();
                        break;
                    } else if c2 == b'>' {
                        self.data.end = self.raw.end - b"--!>".len();
                        break;
                    } else if c2 == b'-' {
                        dash_count = 1;
                        beginning = false;
                        continue;
                    }
                }
                _ => {}
            }
            dash_count = 0;
            beginning = false;
        }
        if self.data.end < self.data.start {
            // 无数据注释，如 <!-->。
            self.data.end = self.data.start;
        }
    }

    pub fn calculate_abrupt_comment_data_end(&self) -> usize {
        let raw = self.raw_bytes();
        const PREFIX_LEN: usize = b"<!--".len();
        if raw.len() >= PREFIX_LEN {
            let r = &raw[PREFIX_LEN..];
            if has_suffix(r, b"--!") {
                return self.raw.end - 3;
            } else if has_suffix(r, b"--") {
                return self.raw.end - 2;
            } else if has_suffix(r, b"-") {
                return self.raw.end - 1;
            }
        }
        self.raw.end
    }

    /// Port of `readUntilCloseAngle`：读到下一个 `>`。
    pub fn read_until_close_angle(&mut self) {
        self.data.start = self.raw.end;
        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                self.data.end = self.raw.end;
                return;
            }
            if c == b'>' {
                self.data.end = self.raw.end - b">".len();
                return;
            }
        }
    }

    /// Port of `readMarkupDeclaration`：读 `<!` 起始的 token。
    pub fn read_markup_declaration(&mut self) -> TokenType {
        self.data.start = self.raw.end;
        let mut c = [0u8; 2];
        for ci in c.iter_mut() {
            *ci = self.read_byte();
            if self.err.is_some() {
                self.data.end = self.raw.end;
                return COMMENT_TOKEN;
            }
        }
        if c[0] == b'-' && c[1] == b'-' {
            self.read_comment();
            return COMMENT_TOKEN;
        }
        self.raw.end -= 2;
        if self.read_doctype() {
            return DOCTYPE_TOKEN;
        }
        if self.allow_cdata && self.read_cdata() {
            self.convert_nul = true;
            return TEXT_TOKEN;
        }
        // 伪注释。
        self.read_until_close_angle();
        COMMENT_TOKEN
    }

    /// Port of `readDoctype`：尝试读 doctype 声明。
    pub fn read_doctype(&mut self) -> bool {
        const S: &[u8] = b"DOCTYPE";
        for &expected in S {
            let c = self.read_byte();
            if self.err.is_some() {
                self.data.end = self.raw.end;
                return false;
            }
            if c != expected && c != expected + (b'a' - b'A') {
                // 回退重读 "DOCTYPE" 片段。
                self.raw.end = self.data.start;
                return false;
            }
        }
        self.skip_white_space();
        if self.err.is_some() {
            self.data.start = self.raw.end;
            self.data.end = self.raw.end;
            return true;
        }
        self.read_until_close_angle();
        true
    }

    /// Port of `readCDATA`：尝试读 CDATA 段。
    pub fn read_cdata(&mut self) -> bool {
        const S: &[u8] = b"[CDATA[";
        for &expected in S {
            let c = self.read_byte();
            if self.err.is_some() {
                self.data.end = self.raw.end;
                return false;
            }
            if c != expected {
                self.raw.end = self.data.start;
                return false;
            }
        }
        self.data.start = self.raw.end;
        let mut brackets = 0;
        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                self.data.end = self.raw.end;
                return true;
            }
            match c {
                b']' => brackets += 1,
                b'>' => {
                    if brackets >= 2 {
                        self.data.end = self.raw.end - b"]]".len() - b">".len();
                        return true;
                    }
                    brackets = 0;
                }
                _ => brackets = 0,
            }
        }
    }

    /// Port of `startTagIn`：当前标签名是否大小写不敏感匹配任一给定值。
    pub fn start_tag_in(&self, ss: &[&str]) -> bool {
        for s in ss {
            if self.data.end - self.data.start != s.len() {
                continue;
            }
            let mut ok = true;
            for i in 0..s.len() {
                let mut c = self.buf[self.data.start + i];
                if c.is_ascii_uppercase() {
                    c += b'a' - b'A';
                }
                if c != s.as_bytes()[i] {
                    ok = false;
                    break;
                }
            }
            if ok {
                return true;
            }
        }
        false
    }

    /// Port of `readStartTag`：读 start tag token，起始 `<a` 已消费。
    pub fn read_start_tag(&mut self) -> TokenType {
        self.read_tag(true);
        if self.err.is_some() {
            return ERROR_TOKEN;
        }
        // 若干标签把下一个 token 标记为 raw。
        let mut c = self.buf[self.data.start];
        let mut raw = false;
        if c.is_ascii_uppercase() {
            c += b'a' - b'A';
        }
        match c {
            b'i' => raw = self.start_tag_in(&["iframe"]),
            b'n' => raw = self.start_tag_in(&["noembed", "noframes", "noscript"]),
            b'p' => raw = self.start_tag_in(&["plaintext"]),
            b's' => raw = self.start_tag_in(&["script", "style"]),
            b't' => raw = self.start_tag_in(&["textarea", "title"]),
            b'x' => raw = self.start_tag_in(&["xmp"]),
            _ => {}
        }
        if raw {
            self.raw_tag = go_to_lower_bytes(&self.buf[self.data.start..self.data.end]);
        }
        // 自闭合判定：末字符为 `/` 且不与最后一个属性值的末字符重合（避免 <p a=/> 误判）。
        let n_attrs = self.attr.len();
        if self.err.is_none()
            && self.buf[self.raw.end - 2] == b'/'
            && (n_attrs == 0 || self.raw.end - 2 != self.attr[n_attrs - 1][1].end - 1)
        {
            return SELF_CLOSING_TAG_TOKEN;
        }
        START_TAG_TOKEN
    }

    /// Port of `readTag`：读 tag token 及其属性。
    pub fn read_tag(&mut self, save_attr: bool) {
        self.attr.clear();
        self.n_attr_returned = 0;
        self.read_tag_name();
        self.skip_white_space();
        if self.err.is_some() {
            return;
        }
        loop {
            let c = self.read_byte();
            if self.err.is_some() || c == b'>' {
                break;
            }
            self.raw.end -= 1;
            self.read_tag_attr_key();
            self.read_tag_attr_val();
            // saveAttr 且 key 非空才保存。
            if save_attr && self.pending_attr[0].start != self.pending_attr[0].end {
                self.attr.push(self.pending_attr);
            }
            self.skip_white_space();
            if self.err.is_some() {
                break;
            }
        }
    }

    /// Port of `readTagName`：data 设为 `<div k=v>` 中的 `div`。
    pub fn read_tag_name(&mut self) {
        self.data.start = self.raw.end - 1;
        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                self.data.end = self.raw.end;
                return;
            }
            if is_ws(c) {
                self.data.end = self.raw.end - 1;
                return;
            }
            if c == b'/' || c == b'>' {
                self.raw.end -= 1;
                self.data.end = self.raw.end;
                return;
            }
        }
    }

    /// Port of `readTagAttrKey`：pendingAttr[0] 设为 `<div k=v>` 中的 `k`。
    pub fn read_tag_attr_key(&mut self) {
        self.pending_attr[0].start = self.raw.end;
        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                self.pending_attr[0].end = self.raw.end;
                return;
            }
            if c == b'=' {
                if self.pending_attr[0].start + 1 == self.raw.end {
                    // WHATWG 13.2.5.32：属性名开头的等号视作名称字符。
                    continue;
                }
                self.raw.end -= 1;
                self.pending_attr[0].end = self.raw.end;
                return;
            }
            if is_ws(c) || c == b'/' || c == b'>' {
                // WHATWG 13.2.5.33：回退重消费该字符以支持 `/`。
                self.raw.end -= 1;
                self.pending_attr[0].end = self.raw.end;
                return;
            }
        }
    }

    /// Port of `readTagAttrVal`：pendingAttr[1] 设为 `<div k=v>` 中的 `v`。
    pub fn read_tag_attr_val(&mut self) {
        self.pending_attr[1].start = self.raw.end;
        self.pending_attr[1].end = self.raw.end;
        self.skip_white_space();
        if self.err.is_some() {
            return;
        }
        let c = self.read_byte();
        if self.err.is_some() {
            return;
        }
        if c == b'/' {
            // WHATWG 13.2.5.34：切换到自闭合起始标签状态。
            return;
        }
        if c != b'=' {
            self.raw.end -= 1;
            return;
        }
        self.skip_white_space();
        if self.err.is_some() {
            return;
        }
        let quote = self.read_byte();
        if self.err.is_some() {
            return;
        }
        match quote {
            b'>' => {
                self.raw.end -= 1;
            }
            b'\'' | b'"' => {
                self.pending_attr[1].start = self.raw.end;
                loop {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        self.pending_attr[1].end = self.raw.end;
                        return;
                    }
                    if c == quote {
                        self.pending_attr[1].end = self.raw.end - 1;
                        return;
                    }
                }
            }
            _ => {
                self.pending_attr[1].start = self.raw.end - 1;
                loop {
                    let c = self.read_byte();
                    if self.err.is_some() {
                        self.pending_attr[1].end = self.raw.end;
                        return;
                    }
                    if is_ws(c) {
                        self.pending_attr[1].end = self.raw.end - 1;
                        return;
                    }
                    if c == b'>' {
                        self.raw.end -= 1;
                        self.pending_attr[1].end = self.raw.end;
                        return;
                    }
                }
            }
        }
    }

    /// Port of `Next`：扫描下一个 token 并返回类型。
    /// 命名避开 `Iterator::next`（clippy::should_implement_trait）。
    pub fn next_token(&mut self) -> TokenType {
        self.raw.start = self.raw.end;
        self.data.start = self.raw.end;
        self.data.end = self.raw.end;
        if self.err.is_some() {
            self.tt = ERROR_TOKEN;
            return self.tt;
        }
        if !self.raw_tag.is_empty() {
            if self.raw_tag == "plaintext" {
                // 读到 EOF。
                while self.err.is_none() {
                    self.read_byte();
                }
                self.data.end = self.raw.end;
                self.text_is_raw = true;
            } else {
                self.read_raw_or_rcdata();
            }
            if self.data.end > self.data.start {
                self.tt = TEXT_TOKEN;
                self.convert_nul = true;
                return self.tt;
            }
        }
        self.text_is_raw = false;
        self.convert_nul = false;

        loop {
            let c = self.read_byte();
            if self.err.is_some() {
                break;
            }
            if c != b'<' {
                continue;
            }

            // 刚读的 '<' 是否属于标签/注释/doctype；否则归入累积文本。
            let c2 = self.read_byte();
            if self.err.is_some() {
                break;
            }
            let token_type = if c2.is_ascii_alphabetic() {
                START_TAG_TOKEN
            } else if c2 == b'/' {
                END_TAG_TOKEN
            } else if c2 == b'!' || c2 == b'?' {
                // CommentToken 泛指注释/doctype/处理指令。
                COMMENT_TOKEN
            } else {
                // 重消费当前字符。
                self.raw.end -= 1;
                continue;
            };

            // 已累积文本则先返回文本，非文本 token 留给下次 Next。
            let x = self.raw.end - b"<a".len();
            if self.raw.start < x {
                self.raw.end = x;
                self.data.end = x;
                self.tt = TEXT_TOKEN;
                return self.tt;
            }
            match token_type {
                START_TAG_TOKEN => {
                    self.tt = self.read_start_tag();
                    return self.tt;
                }
                END_TAG_TOKEN => {
                    let c3 = self.read_byte();
                    if self.err.is_some() {
                        break;
                    }
                    if c3 == b'>' {
                        // "</>" 不生成 token；生成空注释供 Raw 通道拾取。
                        self.tt = COMMENT_TOKEN;
                        return self.tt;
                    }
                    if c3.is_ascii_alphabetic() {
                        self.read_tag(false);
                        if self.err.is_some() {
                            self.tt = ERROR_TOKEN;
                        } else {
                            self.tt = END_TAG_TOKEN;
                        }
                        return self.tt;
                    }
                    self.raw.end -= 1;
                    self.read_until_close_angle();
                    self.tt = COMMENT_TOKEN;
                    return self.tt;
                }
                COMMENT_TOKEN => {
                    if c2 == b'!' {
                        self.tt = self.read_markup_declaration();
                        return self.tt;
                    }
                    self.raw.end -= 1;
                    self.read_until_close_angle();
                    self.tt = COMMENT_TOKEN;
                    return self.tt;
                }
                _ => unreachable!(),
            }
        }
        if self.raw.start < self.raw.end {
            self.data.end = self.raw.end;
            self.tt = TEXT_TOKEN;
            return self.tt;
        }
        self.tt = ERROR_TOKEN;
        self.tt
    }

    /// Port of `convertNewlines`：把 "\r" 与 "\r\n" 就地转成 "\n"。
    /// Go 语义：外层循环遇到孤立 "\r" 就地改 "\n" 后 continue 继续扫；
    /// 只有遇到 "\r\n" 才进入压缩分支并提前返回。
    pub fn convert_newlines(s: &[u8]) -> Vec<u8> {
        let mut out: Option<Vec<u8>> = None;
        for i in 0..s.len() {
            let cur = out.as_deref().unwrap_or(s);
            if cur[i] != b'\r' {
                continue;
            }
            let src = i + 1;
            if src >= cur.len() || cur[src] != b'\n' {
                // 孤立 "\r"：就地改成 "\n"，继续外层循环
                let o = out.get_or_insert_with(|| s.to_vec());
                o[i] = b'\n';
                continue;
            }
            // "\r\n"：进入压缩分支，把剩余字节前移并提前返回
            let mut o = out.take().unwrap_or_else(|| s.to_vec());
            let mut src = i + 1;
            let mut dst = i;
            while src < o.len() {
                if o[src] == b'\r' {
                    if src + 1 < o.len() && o[src + 1] == b'\n' {
                        src += 1;
                    }
                    o[dst] = b'\n';
                } else {
                    o[dst] = o[src];
                }
                src += 1;
                dst += 1;
            }
            o.truncate(dst);
            return o;
        }
        out.unwrap_or_else(|| s.to_vec())
    }

    /// Port of `Text`：text/comment/doctype token 的未转义文本。
    pub fn text(&mut self) -> Vec<u8> {
        match self.tt {
            TEXT_TOKEN | COMMENT_TOKEN | DOCTYPE_TOKEN => {
                let mut s = self.buf[self.data.start..self.data.end].to_vec();
                self.data.start = self.raw.end;
                self.data.end = self.raw.end;
                s = Self::convert_newlines(&s);
                if (self.convert_nul || self.tt == COMMENT_TOKEN) && s.contains(&0u8) {
                    s = replace_nul(&s);
                }
                if !self.text_is_raw {
                    unescape(&mut s, false)
                } else {
                    s
                }
            }
            _ => Vec::new(),
        }
    }

    /// Port of `TagName`：小写标签名与是否还有属性。
    pub fn tag_name(&mut self) -> (Vec<u8>, bool) {
        if self.data.start < self.data.end {
            match self.tt {
                START_TAG_TOKEN | END_TAG_TOKEN | SELF_CLOSING_TAG_TOKEN => {
                    let s = self.buf[self.data.start..self.data.end].to_vec();
                    self.data.start = self.raw.end;
                    self.data.end = self.raw.end;
                    return (lower(&s), self.n_attr_returned < self.attr.len());
                }
                _ => {}
            }
        }
        (Vec::new(), false)
    }

    /// Port of `TagAttr`：下一个属性的小写 key 与未转义 value。
    pub fn tag_attr(&mut self) -> (Vec<u8>, Vec<u8>, bool) {
        if self.n_attr_returned < self.attr.len() {
            match self.tt {
                START_TAG_TOKEN | SELF_CLOSING_TAG_TOKEN => {
                    let x = self.attr[self.n_attr_returned];
                    self.n_attr_returned += 1;
                    let key = self.buf[x[0].start..x[0].end].to_vec();
                    let val = self.buf[x[1].start..x[1].end].to_vec();
                    let val = unescape(&mut Self::convert_newlines(&val), true);
                    return (lower(&key), val, self.n_attr_returned < self.attr.len());
                }
                _ => {}
            }
        }
        (Vec::new(), Vec::new(), false)
    }

    /// Port of `Token`：组装结构化 token（DataAtom 省略，Data = 小写名）。
    pub fn token(&mut self) -> Token {
        let mut t = Token {
            tt: self.tt,
            data: Vec::new(),
            attrs: Vec::new(),
        };
        match self.tt {
            TEXT_TOKEN | COMMENT_TOKEN | DOCTYPE_TOKEN => {
                t.data = self.text();
            }
            START_TAG_TOKEN | SELF_CLOSING_TAG_TOKEN | END_TAG_TOKEN => {
                let (name, mut more_attr) = self.tag_name();
                while more_attr {
                    let (key, val, m) = self.tag_attr();
                    t.attrs.push((key, val));
                    more_attr = m;
                }
                t.data = name;
            }
            _ => {}
        }
        t
    }
}

/// bytes.Replace(s, nul, replacement, -1)：NUL → U+FFFD（3 字节）。
pub fn replace_nul(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &b in s {
        if b == 0 {
            out.extend_from_slice("\u{FFFD}".as_bytes());
        } else {
            out.push(b);
        }
    }
    out
}

pub fn has_suffix(b: &[u8], suffix: &[u8]) -> bool {
    if b.len() < suffix.len() {
        return false;
    }
    &b[b.len() - suffix.len()..] == suffix
}

pub struct Token {
    pub tt: TokenType,
    pub data: Vec<u8>,
    pub attrs: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Token {
    /// Port of `Token.String`（字节级，最终经 go_lossy 转 JSON 字符串）。
    pub fn string_repr(&self) -> Vec<u8> {
        match self.tt {
            ERROR_TOKEN => Vec::new(),
            TEXT_TOKEN => escape_bytes(&self.data),
            START_TAG_TOKEN => {
                let mut out = b"<".to_vec();
                out.extend_from_slice(&self.tag_string());
                out.push(b'>');
                out
            }
            END_TAG_TOKEN => {
                let mut out = b"</".to_vec();
                out.extend_from_slice(&self.tag_string());
                out.push(b'>');
                out
            }
            SELF_CLOSING_TAG_TOKEN => {
                let mut out = b"<".to_vec();
                out.extend_from_slice(&self.tag_string());
                out.extend_from_slice(b"/>");
                out
            }
            COMMENT_TOKEN => {
                let mut out = b"<!--".to_vec();
                out.extend_from_slice(&escape_comment_bytes(&self.data));
                out.extend_from_slice(b"-->");
                out
            }
            DOCTYPE_TOKEN => {
                let mut out = b"<!DOCTYPE ".to_vec();
                out.extend_from_slice(&escape_bytes(&self.data));
                out.push(b'>');
                out
            }
            _ => format!("Invalid({})", self.tt).into_bytes(),
        }
    }

    /// Port of `Token.tagString`。
    pub fn tag_string(&self) -> Vec<u8> {
        if self.attrs.is_empty() {
            return self.data.clone();
        }
        let mut buf = self.data.clone();
        for (k, v) in &self.attrs {
            buf.push(b' ');
            buf.extend_from_slice(k);
            buf.extend_from_slice(b"=\"");
            buf.extend_from_slice(&escape_bytes(v));
            buf.push(b'"');
        }
        buf
    }
}

/// Port of `PortHtmlTokenizeAll` (`xnet-html-mirror/portapi_html_tokenizer.go:28`).
pub fn port_html_tokenize_all(
    s: String,
    context_tag: String,
    allow_cdata: bool,
    max_buf: i64,
) -> Result<String, String> {
    let mut z = Tokenizer::new(s.into_bytes(), &context_tag, allow_cdata, max_buf);
    let mut tokens: Vec<String> = Vec::new();
    loop {
        let tt = z.next_token();
        let raw = z.raw_bytes().to_vec();
        let tok = z.token();
        let str_repr = tok.string_repr();
        let mut obj = format!(
            "{{\"type\":{},\"raw\":{},\"str\":{},\"data\":{}",
            tt,
            go_quote(&go_lossy(&raw)),
            go_quote(&go_lossy(&str_repr)),
            go_quote(&go_lossy(&tok.data))
        );
        if !tok.attrs.is_empty() {
            obj.push_str(",\"attrs\":[");
            for (i, (k, v)) in tok.attrs.iter().enumerate() {
                if i > 0 {
                    obj.push(',');
                }
                obj.push_str(&format!(
                    "[{},{}]",
                    go_quote(&go_lossy(k)),
                    go_quote(&go_lossy(v))
                ));
            }
            obj.push(']');
        }
        obj.push('}');
        tokens.push(obj);
        if tt == ERROR_TOKEN {
            break;
        }
    }
    // Go 侧 Err()：非 ErrorToken 为 nil；ErrorToken 时取首个错误。
    let err_str = if z.tt == ERROR_TOKEN {
        z.err.unwrap_or("")
    } else {
        ""
    };
    let mut out = String::from("{\"tokens\":[");
    out.push_str(&tokens.join(","));
    out.push_str(&format!("],\"err\":{}}}", go_quote(err_str)));
    Ok(out)
}

// ---- parseDoctype（doctype.go） ----

/// doctype.go quirkyIDs：导致怪异模式的公共标识符前缀（小写）。
pub const QUIRKY_IDS: &[&str] = &[
    "+//silmaril//dtd html pro v0r11 19970101//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

/// Go strings.EqualFold 的 ASCII 近似：逐字符简单折叠比较。
pub fn equal_fold(a: &str, b: &str) -> bool {
    let ac = a.chars().map(|c| c.to_lowercase().next().unwrap_or(c));
    let bc = b.chars().map(|c| c.to_lowercase().next().unwrap_or(c));
    ac.eq(bc)
}

/// Port of `parseDoctype`：返回 (名称小写, quirks, 属性列表)。
pub fn parse_doctype_impl(s: &str) -> (String, bool, Vec<(String, String)>) {
    let mut quirks = false;
    let mut attrs: Vec<(String, String)> = Vec::new();

    // 找名称。
    let space = s.bytes().position(is_ws).unwrap_or(s.len());
    let mut data = s[..space].to_string();
    // 与 "html" 的比较区分大小写。
    if data != "html" {
        quirks = true;
    }
    data = go_to_lower(&data);
    let mut rest = s[space..]
        .trim_start_matches([' ', '\t', '\r', '\n', '\u{0c}'])
        .to_string();

    if rest.len() < 6 {
        // 不可能以 "PUBLIC" 或 "SYSTEM" 开头，忽略余下。
        if quirks || !rest.is_empty() {
            return (data, true, attrs);
        }
        return (data, false, attrs);
    }

    // Go s[:6] 按字节切，多字节字符可被拆开。
    let mut key = go_to_lower(&String::from_utf8_lossy(&rest.as_bytes()[..6]));
    rest = String::from_utf8_lossy(&rest.as_bytes()[6..]).into_owned();
    while key == "public" || key == "system" {
        rest = rest
            .trim_start_matches([' ', '\t', '\r', '\n', '\u{0c}'])
            .to_string();
        if rest.is_empty() {
            break;
        }
        let quote = rest.as_bytes()[0];
        if quote != b'"' && quote != b'\'' {
            break;
        }
        rest = rest[1..].to_string();
        let q = rest.find(quote as char);
        let id;
        match q {
            None => {
                id = rest.clone();
                rest = String::new();
            }
            Some(qi) => {
                id = rest[..qi].to_string();
                rest = rest[qi + 1..].to_string();
            }
        }
        attrs.push((key.clone(), id));
        if key == "public" {
            key = "system".to_string();
        } else {
            key = String::new();
        }
    }

    if !key.is_empty() || !rest.is_empty() {
        quirks = true;
    } else if !attrs.is_empty() {
        if attrs[0].0 == "public" {
            let public = go_to_lower(&attrs[0].1);
            match public.as_str() {
                "-//w3o//dtd w3 html strict 3.0//en//"
                | "-/w3d/dtd html 4.0 transitional/en"
                | "html" => {
                    quirks = true;
                }
                _ => {
                    for q in QUIRKY_IDS {
                        if public.starts_with(q) {
                            quirks = true;
                            break;
                        }
                    }
                }
            }
            // 以下两个公共 ID 仅在无系统 ID 时导致怪异模式。
            if attrs.len() == 1
                && (public.starts_with("-//w3c//dtd html 4.01 frameset//")
                    || public.starts_with("-//w3c//dtd html 4.01 transitional//"))
            {
                quirks = true;
            }
        }
        if attrs
            .last()
            .filter(|last| last.0 == "system")
            .filter(|last| {
                equal_fold(
                    &last.1,
                    "http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd",
                )
            })
            .is_some()
        {
            quirks = true;
        }
    }

    (data, quirks, attrs)
}

/// Port of `PortHtmlParseDoctype` (`xnet-html-mirror/portapi_html_tokenizer.go:62`).
pub fn port_html_parse_doctype(s: String) -> Result<String, String> {
    let (data, quirks, attrs) = parse_doctype_impl(&s);
    let mut out = format!(
        "{{\"data\":{},\"quirks\":{}",
        go_quote(&data),
        if quirks { "true" } else { "false" }
    );
    if !attrs.is_empty() {
        out.push_str(",\"attrs\":[");
        for (i, (k, v)) in attrs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("[{},{}]", go_quote(k), go_quote(v)));
        }
        out.push(']');
    }
    out.push('}');
    Ok(out)
}
