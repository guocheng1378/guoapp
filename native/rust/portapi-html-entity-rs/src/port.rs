//! Port of `golang.org/x/net@v0.48.0/html` 的 entity.go / escape.go / const.go 纯函数层。
//!
//! 语义对齐要点：
//! - unescapeEntity 的数值实体累加用 Go rune（int32）回绕语义；
//! - utf8.EncodeRune 对越界/代理/负值 rune 一律编码 U+FFFD；
//! - 命名实体查找：全名 → entity2 → 非 attribute 模式下去分号最长前缀（上限 6）；
//! - unescape 原地双游标压缩（拷贝可能重叠，用 memmove 语义）；
//! - escapeComment 的 '>' 仅在起始位置或前驱为 '!'/'-' 时转义。

#![forbid(unsafe_code)]

#[path = "entity_table.rs"]
pub(crate) mod entity_table;
use entity_table::{ENTITY, ENTITY2};

/// entity.go：所有不带分号的实体名最长 6 字节。
const LONGEST_ENTITY_WITHOUT_SEMICOLON: usize = 6;

/// escape.go replacementTable：Windows-1252 旧数字实体的 UTF-8 替换（0x80 起）。
const REPLACEMENT_TABLE: [u32; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

/// Go utf8.EncodeRune 的 rune 归一：无效 rune（负值、代理区、>0x10FFFF）一律 U+FFFD。
fn normalize_rune(x: i32) -> char {
    if !(0..=0x10FFFF).contains(&x) || (0xD800..=0xDFFF).contains(&x) {
        '\u{FFFD}'
    } else {
        char::from_u32(x as u32).unwrap_or('\u{FFFD}')
    }
}

/// 把 rune 编码写入 b[dst:]，返回写入字节数（对齐 Go utf8.EncodeRune 返回值）。
fn encode_rune_into(b: &mut [u8], dst: usize, x: i32) -> usize {
    normalize_rune(x).encode_utf8(&mut b[dst..]).len()
}

fn lookup_entity(name: &str) -> Option<u32> {
    ENTITY
        .binary_search_by(|(k, _)| k.as_bytes().cmp(name.as_bytes()))
        .ok()
        .map(|i| ENTITY[i].1)
}

fn lookup_entity2(name: &str) -> Option<[u32; 2]> {
    ENTITY2
        .binary_search_by(|(k, _)| k.as_bytes().cmp(name.as_bytes()))
        .ok()
        .map(|i| ENTITY2[i].1)
}

/// Port of `unescapeEntity`（escape.go:57）：从 b[src:] 消费一个实体写入 b[dst:]。
/// 返回 (dst1, src1)。
fn unescape_entity(b: &mut [u8], dst: usize, src: usize, attribute: bool) -> (usize, usize) {
    // i 从 1 起：已知 s[0] == '&'。
    let s = &b[src..];
    let mut i = 1usize;

    if s.len() <= 1 {
        b[dst] = b[src];
        return (dst + 1, src + 1);
    }

    if s[i] == b'#' {
        if s.len() <= 3 {
            // 至少要有 "&#." 三个字符。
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

        // Go rune 是 int32：累加按 i32 回绕。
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
            // 没有数字被消费。
            b[dst] = b[src];
            return (dst + 1, src + 1);
        }

        let xu = if (0x80..=0x9F).contains(&x) {
            // Windows-1252 旧数字实体替换。
            REPLACEMENT_TABLE[(x - 0x80) as usize]
        } else if x == 0 || (0xD800..=0xDFFF).contains(&x) || x > 0x10FFFF {
            0xFFFD
        } else {
            x as u32
        };

        let n = encode_rune_into(b, dst, xu as i32);
        return (dst + n, src + i);
    }

    // 尽可能多地消费字母数字字符，匹配命名引用。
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
        // 去分号最长前缀匹配：j 从 maxLen 降到 2。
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

    // 兜底：原样拷贝消费过的字节（区间可能重叠，用 memmove 语义）。
    let dst1 = dst + i;
    let src1 = src + i;
    b.copy_within(src..src1, dst);
    (dst1, src1)
}

/// Port of `unescape`（escape.go:167）：原地解实体，返回压缩后的前缀。
fn unescape(b: &mut Vec<u8>, attribute: bool) -> Vec<u8> {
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

/// Port of `lower`（escape.go:187）：仅 ASCII A-Z 小写化。
fn lower(b: &[u8]) -> Vec<u8> {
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

const ESCAPED_CHARS: &[u8] = b"&'<>\"\r";

/// Port of `escape`（escape.go:279）的字符串版本。
fn escape_string_impl(s: &str) -> String {
    if !s.bytes().any(|c| ESCAPED_CHARS.contains(&c)) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.bytes().position(|c| ESCAPED_CHARS.contains(&c)) {
        out.push_str(&rest[..i]);
        let esc = match rest.as_bytes()[i] {
            b'&' => "&amp;",
            b'\'' => "&#39;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&#34;",
            b'\r' => "&#13;",
            _ => unreachable!(),
        };
        out.push_str(esc);
        rest = &rest[i + 1..];
    }
    out.push_str(rest);
    out
}

/// Port of `escapeComment`（escape.go:215）的字符串版本：转义所有 '&'，
/// '>' 仅在起始位置或前驱为 '!'/'-' 时转义。
fn escape_comment_impl(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    for j in 0..bytes.len() {
        let escaped: &str = match bytes[j] {
            b'&' => "&amp;",
            b'>' => {
                if j > 0 {
                    let prev = bytes[j - 1];
                    if prev != b'!' && prev != b'-' {
                        continue;
                    }
                }
                "&gt;"
            }
            _ => continue,
        };
        if i < j {
            out.push_str(&s[i..j]);
        }
        out.push_str(escaped);
        i = j + 1;
    }
    if i < s.len() {
        out.push_str(&s[i..]);
    }
    out
}

/// Port of `PortHtmlUnescapeString` (`core/portapi_html_entity.go:15`).
pub fn port_html_unescape_string(s: String) -> Result<String, String> {
    // Go 版先按 rune 扫描找 '&'（单字节），等价于字节扫描。
    if s.as_bytes().contains(&b'&') {
        Ok(String::from_utf8_lossy(&unescape(&mut s.into_bytes(), false)).into_owned())
    } else {
        Ok(s)
    }
}

/// Port of `PortHtmlEscapeString` (`core/portapi_html_entity.go:18`).
pub fn port_html_escape_string(s: String) -> Result<String, String> {
    Ok(escape_string_impl(&s))
}

/// Port of `PortHtmlUnescape` (`core/portapi_html_entity.go:33`).
pub fn port_html_unescape(s: String, attribute: bool) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&unescape(&mut s.into_bytes(), attribute)).into_owned())
}

/// Port of `PortHtmlUnescapeEntity` (`core/portapi_html_entity.go:39`).
pub fn port_html_unescape_entity(s: String, attribute: bool) -> Result<String, String> {
    // Go 包装层不校验首字节：unescapeEntity 假定 b[src]=='&'，对其他输入
    // 按同样的游标逻辑处理（录制用例证实非 '&' 输入也走消费路径）。
    // 空输入时 Go 在 b[src] 处越界 panic；对齐为 Err（harness 接受 Err 对齐 panic）。
    if s.is_empty() {
        return Err("runtime error: index out of range [0] with length 0".to_string());
    }
    let mut b = s.into_bytes();
    let (dst, _) = unescape_entity(&mut b, 0, 0, attribute);
    b.truncate(dst);
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// Port of `PortHtmlEscapeCommentString` (`core/portapi_html_entity.go:46`).
pub fn port_html_escape_comment_string(s: String) -> Result<String, String> {
    if !s.contains('&') && !s.contains('>') {
        return Ok(s);
    }
    Ok(escape_comment_impl(&s))
}

/// Port of `PortHtmlLower` (`core/portapi_html_entity.go:49`).
pub fn port_html_lower(s: String) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&lower(s.as_bytes())).into_owned())
}
