//! Go 1.27 `encoding/json` 语义对齐层：语法校验（错误消息逐字节一致）+ 值解析。
//!
//! Go 1.27 的 encoding/json 委托给 jsontext（jsonv2 语义 + v1 兼容错误消息）。
//! 本模块按其解码器流程移植：错误消息、错误位置、RawMessage 原文保留等均对齐。

#![forbid(unsafe_code)]

use std::fmt::Write as _;

pub const UNEXPECTED_EOF: &str = "unexpected end of JSON input";
const MAX_DEPTH: usize = 10000;

// ---------- UTF-8 辅助（对齐 Go unicode/utf8） ----------

fn utf8_seq_len(first: u8) -> usize {
    match first {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// Go utf8.DecodeRune：合法序列 → (rune, 字节数)；非法编码 → (U+FFFD, 1)；
/// 截断序列 → (U+FFFD, 0)。空切片 → (U+FFFD, 0)。
pub fn decode_rune(b: &[u8]) -> (char, usize) {
    if b.is_empty() {
        return ('\u{fffd}', 0);
    }
    let c0 = b[0];
    if c0 < 0x80 {
        return (c0 as char, 1);
    }
    let need = utf8_seq_len(c0);
    if need == 1 {
        return ('\u{fffd}', 1);
    }
    if b.len() < need {
        for &c in &b[1..] {
            if c & 0xC0 != 0x80 {
                return ('\u{fffd}', 1);
            }
        }
        return ('\u{fffd}', 0);
    }
    match std::str::from_utf8(&b[..need]) {
        Ok(s) => (s.chars().next().unwrap(), need),
        Err(_) => ('\u{fffd}', 1),
    }
}

// ---------- Go strconv 引号格式化 ----------

/// Go unicode.IsPrint 的近似：覆盖常见 Cc/Cf/Zs/Zl/Zp 排除项。
fn is_print(r: char) -> bool {
    let c = r as u32;
    if c < 0x20 || (0x7f..=0x9f).contains(&c) {
        return false;
    }
    if c == 0xa0 {
        return false; // Zs（NBSP）
    }
    if matches!(
        c,
        0xad
            | 0x600..=0x605
            | 0x61c
            | 0x6dd
            | 0x70f
            | 0x8e2
            | 0x180e
            | 0x200b..=0x200f
            | 0x202a..=0x202e
            | 0x2060..=0x2064
            | 0x2066..=0x206f
            | 0xfeff
            | 0xfff9..=0xfffb
            | 0x110bd
            | 0x110cd
            | 0x13430..=0x13438
            | 0x1bca0..=0x1bca3
            | 0x1d173..=0x1d17a
            | 0xe0001
            | 0xe0020..=0xe007f
    ) {
        return false; // Cf（格式字符）
    }
    if c == 0x2028 || c == 0x2029 {
        return false; // Zl / Zp
    }
    true
}

/// Go unicode.IsSpace。
fn is_space(r: char) -> bool {
    matches!(
        r,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{85}' | '\u{a0}'
    )
}

fn append_escaped_rune(out: &mut String, r: char, quote: char) {
    if r == quote || r == '\\' {
        out.push('\\');
        out.push(r);
        return;
    }
    if is_print(r) {
        out.push(r);
        return;
    }
    match r {
        '\u{7}' => out.push_str("\\a"),
        '\u{8}' => out.push_str("\\b"),
        '\u{c}' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{b}' => out.push_str("\\v"),
        _ => {
            let c = r as u32;
            if c < 0x20 || c == 0x7f {
                let _ = write!(out, "\\x{:02x}", c);
            } else if c < 0x10000 {
                let _ = write!(out, "\\u{:04x}", c);
            } else {
                let _ = write!(out, "\\U{:08x}", c);
            }
        }
    }
}

/// Go strconv.QuoteRune（单引号字符字面量）。
fn quote_rune_str(r: char) -> String {
    let mut out = String::new();
    out.push('\'');
    append_escaped_rune(&mut out, r, '\'');
    out.push('\'');
    out
}

/// Go strconv.Quote（双引号字符串，字节级：非法 UTF-8 字节 → \xNN）。
fn quote_str_bytes(b: &[u8]) -> String {
    let mut out = String::new();
    out.push('"');
    let mut i = 0;
    while i < b.len() {
        let (r, n) = decode_rune(&b[i..]);
        if n == 0 || (n == 1 && r == '\u{fffd}' && b[i] >= 0x80) {
            // 非法/截断 UTF-8 字节
            out.push_str(&format!("\\x{:02x}", b[i]));
            i += 1;
            continue;
        }
        append_escaped_rune(&mut out, r, '"');
        i += n;
    }
    out.push('"');
    out
}

/// jsonwire.QuoteRune：单字节非法 UTF-8 → '\xNN'（十六进制无前导零）。
fn quote_rune_bytes(b: &[u8]) -> String {
    let (r, n) = decode_rune(b);
    if r == '\u{fffd}' && n == 1 {
        return format!("'\\x{:x}'", b[0]);
    }
    quote_rune_str(r)
}

/// jsonwire.InvalidTextError.Error()。
fn invalid_text_error(what: &[u8], label: &str, where_: &str) -> String {
    // Go 的 RuneCount 把每个非法字节当 1 个 rune；含 RuneError（非法字节）、
    // 反引号、空白或非打印字符时走 strconv.Quote（字节级，非法字节 → \xNN）
    let valid_str = std::str::from_utf8(what).ok();
    let need_escape = match &valid_str {
        Some(s) => s
            .chars()
            .any(|r| r == '`' || r == '\u{fffd}' || is_space(r) || !is_print(r)),
        // 非法 UTF-8 → 解码出 RuneError → needEscape
        None => true,
    };
    // Go utf8.RuneCount：每个非法字节计 1 个 rune
    let rune_count = match &valid_str {
        Some(s) => s.chars().count(),
        None => what.len(), // 非法字节逐字节计数
    };
    let single_rune = rune_count == 1;
    let rendered = if single_rune {
        quote_rune_bytes(what)
    } else if need_escape {
        quote_str_bytes(what)
    } else {
        format!("`{}`", valid_str.unwrap())
    };
    let mut msg = format!("invalid {label} {rendered}");
    if !where_.is_empty() {
        msg.push(' ');
        msg.push_str(where_);
    }
    msg
}

fn has_escaped_utf16_prefix(b: &[u8], lower_surrogate_half: bool) -> bool {
    for (i, &c) in b.iter().enumerate() {
        if i == 0 && c != b'\\' {
            return false;
        }
        if i == 1 && c != b'u' {
            return false;
        }
        if i == 2 && lower_surrogate_half && c != b'd' && c != b'D' {
            return false;
        }
        // c 是 u8，与 char 区间比较前先转 char（等价于小写/大写 hex 判断）
        if i == 3
            && lower_surrogate_half
            && !((b'c'..=b'f').contains(&c) || (b'C'..=b'F').contains(&c))
        {
            return false;
        }
        if (2..6).contains(&i) && !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn escape_seq_error(what: &[u8]) -> String {
    let label = if what.len() > 6 {
        "surrogate pair"
    } else {
        "escape sequence"
    };
    invalid_text_error(what, label, "in string")
}

/// jsonwire.NewInvalidCharacterError：取前导 rune 作为非法字符。
fn invalid_char(data: &[u8], pos: usize, where_: &str) -> String {
    let (_, n) = decode_rune(&data[pos.min(data.len())..]);
    let n = n.max(1);
    invalid_text_error(&data[pos..pos + n], "character", where_)
}

// ---------- 词法辅助 ----------

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n')
}

fn skip_ws(data: &[u8], mut pos: usize) -> usize {
    while pos < data.len() && is_ws(data[pos]) {
        pos += 1;
    }
    pos
}

/// jsontext Kind 归一化：'-' 与数字 → '0'，其余为原字节。
fn kind_of(c: u8) -> u8 {
    match c {
        b'-' | b'0'..=b'9' => b'0',
        _ => c,
    }
}

// ---------- 解析值模型 ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Null,
    Bool,
    Number,
    String,
    Array,
    Object,
}

impl Kind {
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Null => "null",
            Kind::Bool => "bool",
            Kind::Number => "number",
            Kind::String => "string",
            Kind::Array => "array",
            Kind::Object => "object",
        }
    }
}

/// 解析后的 JSON 值：保留原文区间（RawMessage 需要）与数字字面量（int 解码需要）。
#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub bool_val: bool,
    pub num: f64,
    pub lit: String,
    pub str_val: String,
    pub arr: Vec<Node>,
    pub obj: Vec<(String, Node)>,
}

impl Node {
    pub fn raw<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.start..self.end]
    }
}

// ---------- 语法校验 + 解析（一体） ----------

/// 按Go encoding/json 语义解析单个顶层 JSON 值。
/// 错误消息与 Go 1.27 encoding/json Unmarshal 的 SyntaxError 逐字节一致。
pub fn parse(data: &[u8]) -> Result<Node, String> {
    let pos = skip_ws(data, 0);
    if pos == data.len() {
        return Err(UNEXPECTED_EOF.to_string());
    }
    let (node, pos) = parse_value(data, pos, 1).map_err(v1_compat_message)?;
    let pos = skip_ws(data, pos);
    if pos < data.len() {
        return Err(v1_compat_message(invalid_char(
            data,
            pos,
            "after top-level value",
        )));
    }
    Ok(node)
}

/// Go json.Decoder.Decode 语义：读单个顶层值即停，忽略尾部内容
/// （Decoder 只消费第一个值；错误消息与 Unmarshal 同源）。
pub fn parse_first(data: &[u8]) -> Result<Node, String> {
    let pos = skip_ws(data, 0);
    if pos == data.len() {
        return Err(UNEXPECTED_EOF.to_string());
    }
    let (node, _) = parse_value(data, pos, 1).map_err(v1_compat_message)?;
    Ok(node)
}

/// Go 1.27（jsonv2 实验）Unmarshal 的 v1 兼容错误消息转换（v2_decode.go）：
/// 1) 消息含 " (expecting" 且不含 " in literal" → 截断到该处；
/// 2) syntaxErrorReplacer 词表替换（object name→object key 等）。
fn v1_compat_message(msg: String) -> String {
    let mut msg = msg;
    if let Some(i) = msg.find(" (expecting")
        && !msg.contains(" in literal")
    {
        msg.truncate(i);
    }
    msg.replace("object name", "object key")
        .replace("at start of value", "looking for beginning of value")
        .replace(
            "at start of string",
            "looking for beginning of object key string",
        )
        .replace("after object value", "after object key:value pair")
        .replace("in number", "in numeric literal")
}

fn parse_value(data: &[u8], pos: usize, depth: usize) -> Result<(Node, usize), String> {
    match kind_of(data[pos]) {
        b'{' => parse_object(data, pos, depth),
        b'[' => parse_array(data, pos, depth),
        b'"' => {
            let (s, end) = parse_string(data, pos)?;
            Ok((
                Node {
                    kind: Kind::String,
                    start: pos,
                    end,
                    bool_val: false,
                    num: 0.0,
                    lit: String::new(),
                    str_val: s,
                    arr: Vec::new(),
                    obj: Vec::new(),
                },
                end,
            ))
        }
        b't' => {
            let end = consume_literal(data, pos, "true")?;
            Ok((
                Node {
                    kind: Kind::Bool,
                    start: pos,
                    end,
                    bool_val: true,
                    num: 0.0,
                    lit: String::new(),
                    str_val: String::new(),
                    arr: Vec::new(),
                    obj: Vec::new(),
                },
                end,
            ))
        }
        b'f' => {
            let end = consume_literal(data, pos, "false")?;
            Ok((
                Node {
                    kind: Kind::Bool,
                    start: pos,
                    end,
                    bool_val: false,
                    num: 0.0,
                    lit: String::new(),
                    str_val: String::new(),
                    arr: Vec::new(),
                    obj: Vec::new(),
                },
                end,
            ))
        }
        b'n' => {
            let end = consume_literal(data, pos, "null")?;
            Ok((
                Node {
                    kind: Kind::Null,
                    start: pos,
                    end,
                    bool_val: false,
                    num: 0.0,
                    lit: String::new(),
                    str_val: String::new(),
                    arr: Vec::new(),
                    obj: Vec::new(),
                },
                end,
            ))
        }
        b'0' => parse_number(data, pos),
        _ => Err(invalid_char(data, pos, "at start of value")),
    }
}

/// jsonwire.ConsumeLiteral：字面量逐字节匹配，错误消息含期望字符。
fn consume_literal(data: &[u8], pos: usize, lit: &str) -> Result<usize, String> {
    let lit_bytes = lit.as_bytes();
    for i in 0..lit_bytes.len() {
        if pos + i >= data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        if data[pos + i] != lit_bytes[i] {
            let expected = quote_rune_str(lit_bytes[i] as char);
            return Err(invalid_char(
                data,
                pos + i,
                &format!("in literal {lit} (expecting {expected})"),
            ));
        }
    }
    Ok(pos + lit_bytes.len())
}

/// jsonwire.ConsumeStringResumable（AllowInvalidUTF8=true）+ Go 反引号语义。
fn parse_string(data: &[u8], pos: usize) -> Result<(String, usize), String> {
    let mut out = String::new();
    let mut n = pos + 1; // 跳过前导引号
    loop {
        // 普通段：ASCII 可打印且非 \ 与 "（0x20-0x21、0x23-0x5B、0x5D-0x7F）
        while n < data.len() {
            let c = data[n];
            if (b' '..=b'!').contains(&c)
                || (b'#'..=b'[').contains(&c)
                || (b']'..=0x7f).contains(&c)
            {
                out.push(c as char);
                n += 1;
            } else {
                break;
            }
        }
        if n == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        if data[n] == b'"' {
            return Ok((out, n + 1));
        }
        let (r, rn) = decode_rune(&data[n..]);
        if rn > 1 {
            out.push(r);
            n += rn;
        } else if r == '\\' {
            if n + 2 > data.len() {
                return Err(UNEXPECTED_EOF.to_string());
            }
            match data[n + 1] {
                b'/' => {
                    out.push('/');
                    n += 2;
                }
                b'"' => {
                    out.push('"');
                    n += 2;
                }
                b'\\' => {
                    out.push('\\');
                    n += 2;
                }
                b'b' => {
                    out.push('\u{8}');
                    n += 2;
                }
                b'f' => {
                    out.push('\u{c}');
                    n += 2;
                }
                b'n' => {
                    out.push('\n');
                    n += 2;
                }
                b'r' => {
                    out.push('\r');
                    n += 2;
                }
                b't' => {
                    out.push('\t');
                    n += 2;
                }
                b'u' => {
                    if data.len() < n + 6 {
                        if has_escaped_utf16_prefix(&data[n..], false) {
                            return Err(UNEXPECTED_EOF.to_string());
                        }
                        return Err(escape_seq_error(&data[n..]));
                    }
                    let v1 = match parse_hex_u16(&data[n + 2..n + 6]) {
                        Some(v) => v,
                        None => return Err(escape_seq_error(&data[n..n + 6])),
                    };
                    n += 6;
                    // scanner 不校验代理配对（validateUTF8=false）；解码按
                    // AppendUnquote：仅 高代理+\u低代理 合并，孤立半 → U+FFFD
                    let mut ch = char::from_u32(v1 as u32).unwrap_or('\u{fffd}');
                    if (0xD800..=0xDFFF).contains(&v1) {
                        ch = '\u{fffd}';
                        if data.len() >= n + 6
                            && data[n] == b'\\'
                            && data[n + 1] == b'u'
                            && let Some(v2) = parse_hex_u16(&data[n + 2..n + 6])
                            && let Some(c) = utf16_combine(v1, v2)
                        {
                            ch = c;
                            n += 6;
                        }
                    }
                    out.push(ch);
                }
                _ => return Err(escape_seq_error(&data[n..n + 2])),
            }
        } else if rn == 0 {
            // 截断的 UTF-8 序列（输入在中途结束）
            return Err(UNEXPECTED_EOF.to_string());
        } else if (r as u32) < 0x20 {
            return Err(invalid_char(
                data,
                n,
                "in string (expecting non-control character)",
            ));
        } else {
            // 非法 UTF-8 字节：AllowInvalidUTF8 → U+FFFD，逐字节
            out.push('\u{fffd}');
            n += 1;
        }
    }
}

fn utf16_combine(v1: u16, v2: u16) -> Option<char> {
    if !(0xD800..=0xDBFF).contains(&v1) || !(0xDC00..=0xDFFF).contains(&v2) {
        return None;
    }
    let c = 0x10000 + (((v1 as u32) - 0xD800) << 10) + ((v2 as u32) - 0xDC00);
    char::from_u32(c)
}

fn parse_hex_u16(b: &[u8]) -> Option<u16> {
    if b.len() != 4 {
        return None;
    }
    let mut v: u16 = 0;
    for &c in b {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => 10 + c - b'a',
            b'A'..=b'F' => 10 + c - b'A',
            _ => return None,
        };
        v = v * 16 + d as u16;
    }
    Some(v)
}

/// jsonwire.ConsumeNumberResumable（单次完整调用）。
fn parse_number(data: &[u8], pos: usize) -> Result<(Node, usize), String> {
    let start = pos;
    let mut n = pos;
    // 整数部分
    if n < data.len() && data[n] == b'-' {
        n += 1;
    }
    if n == data.len() {
        return Err(UNEXPECTED_EOF.to_string());
    }
    match data[n] {
        b'0' => n += 1,
        b'1'..=b'9' => {
            n += 1;
            while n < data.len() && data[n].is_ascii_digit() {
                n += 1;
            }
        }
        _ => return Err(invalid_char(data, n, "in number (expecting digit)")),
    }
    // 小数部分
    if n < data.len() && data[n] == b'.' {
        n += 1;
        if n == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        if !data[n].is_ascii_digit() {
            return Err(invalid_char(data, n, "in number (expecting digit)"));
        }
        n += 1;
        while n < data.len() && data[n].is_ascii_digit() {
            n += 1;
        }
    }
    // 指数部分
    if n < data.len() && (data[n] == b'e' || data[n] == b'E') {
        n += 1;
        if n < data.len() && (data[n] == b'+' || data[n] == b'-') {
            n += 1;
        }
        if n == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        if !data[n].is_ascii_digit() {
            return Err(invalid_char(data, n, "in number (expecting digit)"));
        }
        n += 1;
        while n < data.len() && data[n].is_ascii_digit() {
            n += 1;
        }
    }
    let lit = std::str::from_utf8(&data[start..n])
        .unwrap_or("0")
        .to_string();
    let num = lit.parse::<f64>().unwrap_or(f64::NAN);
    Ok((
        Node {
            kind: Kind::Number,
            start,
            end: n,
            bool_val: false,
            num,
            lit,
            str_val: String::new(),
            arr: Vec::new(),
            obj: Vec::new(),
        },
        n,
    ))
}

fn parse_object(data: &[u8], pos: usize, depth: usize) -> Result<(Node, usize), String> {
    if depth == MAX_DEPTH + 1 {
        return Err("exceeded max depth".to_string());
    }
    let start = pos;
    let mut pos = pos + 1; // '{'
    pos = skip_ws(data, pos);
    if pos == data.len() {
        return Err(UNEXPECTED_EOF.to_string());
    }
    let mut obj: Vec<(String, Node)> = Vec::new();
    if data[pos] == b'}' {
        return Ok((
            Node {
                kind: Kind::Object,
                start,
                end: pos + 1,
                bool_val: false,
                num: 0.0,
                lit: String::new(),
                str_val: String::new(),
                arr: Vec::new(),
                obj,
            },
            pos + 1,
        ));
    }
    let depth = depth + 1;
    loop {
        pos = skip_ws(data, pos);
        if pos == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        // 名字必须是字符串（consumeString 的起始错误）
        if data[pos] != b'"' {
            return Err(invalid_char(
                data,
                pos,
                "at start of string (expecting '\"')",
            ));
        }
        let (name, name_end) = parse_string(data, pos)?;
        pos = name_end;
        pos = skip_ws(data, pos);
        if pos == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        if data[pos] != b':' {
            return Err(invalid_char(data, pos, "after object name (expecting ':')"));
        }
        pos += 1;
        pos = skip_ws(data, pos);
        if pos == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        let (val, val_end) = parse_value(data, pos, depth)?;
        pos = val_end;
        obj.push((name, val));
        pos = skip_ws(data, pos);
        if pos == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        match data[pos] {
            b',' => pos += 1,
            b'}' => {
                return Ok((
                    Node {
                        kind: Kind::Object,
                        start,
                        end: pos + 1,
                        bool_val: false,
                        num: 0.0,
                        lit: String::new(),
                        str_val: String::new(),
                        arr: Vec::new(),
                        obj,
                    },
                    pos + 1,
                ));
            }
            _ => {
                return Err(invalid_char(
                    data,
                    pos,
                    "after object value (expecting ',' or '}')",
                ));
            }
        }
    }
}

fn parse_array(data: &[u8], pos: usize, depth: usize) -> Result<(Node, usize), String> {
    if depth == MAX_DEPTH + 1 {
        return Err("exceeded max depth".to_string());
    }
    let start = pos;
    let mut pos = pos + 1; // '['
    pos = skip_ws(data, pos);
    if pos == data.len() {
        return Err(UNEXPECTED_EOF.to_string());
    }
    let mut arr: Vec<Node> = Vec::new();
    if data[pos] == b']' {
        return Ok((
            Node {
                kind: Kind::Array,
                start,
                end: pos + 1,
                bool_val: false,
                num: 0.0,
                lit: String::new(),
                str_val: String::new(),
                arr,
                obj: Vec::new(),
            },
            pos + 1,
        ));
    }
    let depth = depth + 1;
    loop {
        pos = skip_ws(data, pos);
        if pos == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        let (val, val_end) = parse_value(data, pos, depth)?;
        pos = val_end;
        arr.push(val);
        pos = skip_ws(data, pos);
        if pos == data.len() {
            return Err(UNEXPECTED_EOF.to_string());
        }
        match data[pos] {
            b',' => pos += 1,
            b']' => {
                return Ok((
                    Node {
                        kind: Kind::Array,
                        start,
                        end: pos + 1,
                        bool_val: false,
                        num: 0.0,
                        lit: String::new(),
                        str_val: String::new(),
                        arr,
                        obj: Vec::new(),
                    },
                    pos + 1,
                ));
            }
            _ => {
                return Err(invalid_char(
                    data,
                    pos,
                    "after array element (expecting ',' or ']')",
                ));
            }
        }
    }
}

// ---------- Go json.Marshal 对齐输出 ----------

/// Go json.Marshal 的字符串转义（HTML 转义 < > &）。
pub fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Go 1.27 encoding/json 把 0x0C 输出为 \f
            '\u{0c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go json.Marshal 的 float 表示：常规最短 'f'，极大/极小用 'e'（e+21 / e-7）。
pub fn go_float_json(f: f64) -> Option<String> {
    if f.is_nan() || f.is_infinite() {
        return None;
    }
    let abs = f.abs();
    if abs != 0.0 && (abs < 1e-6 || abs >= 1e21) {
        let s = format!("{:e}", f);
        let (mant, exp) = s.split_once('e')?;
        let exp: i32 = exp.parse().ok()?;
        let exp_str = if exp >= 0 {
            format!("e+{exp}")
        } else {
            format!("e-{}", -exp)
        };
        Some(format!("{mant}{exp_str}"))
    } else {
        Some(format!("{f}"))
    }
}

/// RawMessage 的 Marshal 输出：compact（去空白）+ HTML 转义（仅字符串内部）。
pub fn compact_raw(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    let mut in_str = false;
    while i < raw.len() {
        let c = raw[i];
        if in_str {
            match c {
                b'\\' => {
                    out.push('\\');
                    i += 1;
                    if i < raw.len() {
                        out.push(raw[i] as char);
                        i += 1;
                    }
                }
                b'"' => {
                    out.push('"');
                    in_str = false;
                    i += 1;
                }
                b'<' => {
                    out.push_str("\\u003c");
                    i += 1;
                }
                b'>' => {
                    out.push_str("\\u003e");
                    i += 1;
                }
                b'&' => {
                    out.push_str("\\u0026");
                    i += 1;
                }
                c if c < 0x80 => {
                    out.push(c as char);
                    i += 1;
                }
                _ => {
                    let (r, n) = decode_rune(&raw[i..]);
                    out.push(r);
                    i += n.max(1);
                }
            }
        } else if is_ws(c) {
            i += 1;
        } else if c == b'"' {
            out.push('"');
            in_str = true;
            i += 1;
        } else {
            out.push(c as char);
            i += 1;
        }
    }
    out
}
