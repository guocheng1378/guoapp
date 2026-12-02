//! Go html.UnescapeString 的逐字节对齐（go1.27 src/html/escape.go）。
//!
//! 算法忠实移植：数值引用（含 Windows-1252 replacementTable、int32 回绕）、
//! 命名实体全表（含无分号旧式条目的最长前缀匹配，j 从 maxLen 降到 2）。
//! attribute 恒为 false（UnescapeString 不在属性上下文调用）。

use crate::entity_table::{ENTITY, ENTITY2};

/// Windows-1252 兼容替换表（escape.go replacementTable）。
const REPLACEMENT_TABLE: [u32; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

const LONGEST_ENTITY_WITHOUT_SEMICOLON: usize = 6;

fn lookup_entity(name: &str) -> Option<u32> {
    ENTITY
        .binary_search_by(|(k, _)| (*k).cmp(name))
        .ok()
        .map(|i| ENTITY[i].1)
}

fn lookup_entity2(name: &str) -> Option<(u32, u32)> {
    ENTITY2
        .binary_search_by(|(k, _, _)| (*k).cmp(name))
        .ok()
        .map(|i| (ENTITY2[i].1, ENTITY2[i].2))
}

/// Go utf8.EncodeRune：无效码点（代理区/越界）→ U+FFFD。
fn encode_rune(out: &mut Vec<u8>, x: u32) {
    let ch = char::from_u32(x).unwrap_or('\u{fffd}');
    let mut buf = [0u8; 4];
    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
}

/// 移植 unescapeEntity（attribute=false）。前提：b[src] == b'&' 且 dst <= src。
/// 返回 (dst1, src1)。
fn unescape_entity(b: &mut [u8], dst: usize, src: usize) -> (usize, usize) {
    let s: Vec<u8> = b[src..].to_vec();

    if s.len() <= 1 {
        b[dst] = b[src];
        return (dst + 1, src + 1);
    }

    // 数值引用
    if s[1] == b'#' {
        if s.len() <= 3 {
            // 至少要有 "&#."。
            b[dst] = b[src];
            return (dst + 1, src + 1);
        }
        let mut i = 2usize;
        let c = s[i];
        let mut hex = false;
        if c == b'x' || c == b'X' {
            hex = true;
            i += 1;
        }

        // Go rune = int32：累乘按 int32 回绕。
        let mut x: i32 = 0;
        while i < s.len() {
            let c = s[i];
            i += 1;
            if hex {
                if c.is_ascii_digit() {
                    x = x.wrapping_mul(16).wrapping_add((c - b'0') as i32);
                    continue;
                } else if (b'a'..=b'f').contains(&c) {
                    x = x.wrapping_mul(16).wrapping_add((c - b'a') as i32 + 10);
                    continue;
                } else if (b'A'..=b'F').contains(&c) {
                    x = x.wrapping_mul(16).wrapping_add((c - b'A') as i32 + 10);
                    continue;
                }
            } else if c.is_ascii_digit() {
                x = x.wrapping_mul(10).wrapping_add((c - b'0') as i32);
                continue;
            }
            if c != b';' {
                i -= 1;
            }
            break;
        }

        if i <= 3 {
            // 没有字符命中。
            b[dst] = b[src];
            return (dst + 1, src + 1);
        }

        let mut x = x as u32; // 与 Go rune 位模式一致
        if (0x80..=0x9F).contains(&x) {
            x = REPLACEMENT_TABLE[(x - 0x80) as usize];
        } else if x == 0 || (0xD800..=0xDFFF).contains(&x) || x > 0x10FFFF {
            x = 0xFFFD;
        }

        let mut tmp = Vec::with_capacity(4);
        encode_rune(&mut tmp, x);
        b[dst..dst + tmp.len()].copy_from_slice(&tmp);
        return (dst + tmp.len(), src + i);
    }

    // 命名引用：消费最长的 [0-9A-Za-z]* 加可选 ';'
    let mut i = 1usize;
    while i < s.len() {
        let c = s[i];
        i += 1;
        if c.is_ascii_lowercase() || c.is_ascii_uppercase() || c.is_ascii_digit() {
            continue;
        }
        if c != b';' {
            i -= 1;
        }
        break;
    }

    let entity_name = &s[1..i];
    if !entity_name.is_empty() {
        if let Some(name) = std::str::from_utf8(entity_name).ok() {
            if let Some(x) = lookup_entity(name) {
                let mut tmp = Vec::with_capacity(4);
                encode_rune(&mut tmp, x);
                b[dst..dst + tmp.len()].copy_from_slice(&tmp);
                return (dst + tmp.len(), src + i);
            }
            if let Some((x1, x2)) = lookup_entity2(name) {
                let mut tmp = Vec::with_capacity(8);
                encode_rune(&mut tmp, x1);
                encode_rune(&mut tmp, x2);
                b[dst..dst + tmp.len()].copy_from_slice(&tmp);
                return (dst + tmp.len(), src + i);
            }
            // 无分号旧式条目：最长前缀匹配，j 从 maxLen 降到 2。
            let max_len = entity_name
                .len()
                .saturating_sub(1)
                .min(LONGEST_ENTITY_WITHOUT_SEMICOLON);
            let mut j = max_len;
            while j > 1 {
                if let Some(prefix) = std::str::from_utf8(&entity_name[..j])
                    .ok()
                    .and_then(lookup_entity)
                {
                    let mut tmp = Vec::with_capacity(4);
                    encode_rune(&mut tmp, prefix);
                    b[dst..dst + tmp.len()].copy_from_slice(&tmp);
                    return (dst + tmp.len(), src + j + 1);
                }
                j -= 1;
            }
        }
    }

    // 原样拷贝（memmove 语义，dst <= src）。
    b.copy_within(src..src + i, dst);
    (dst + i, src + i)
}

/// Go html.UnescapeString。
pub fn unescape_string(s: &str) -> String {
    let Some(first) = s.as_bytes().iter().position(|&c| c == b'&') else {
        return s.to_string();
    };

    let mut b: Vec<u8> = s.as_bytes().to_vec();
    let (mut dst, mut src) = unescape_entity(&mut b, first, first);
    while src < b.len() {
        let rel = b[src..].iter().position(|&c| c == b'&');
        let Some(rel) = rel else {
            // 剩余无 '&'：整体拷贝后结束。
            b.copy_within(src.., dst);
            dst += b.len() - src;
            break;
        };
        if rel > 0 {
            b.copy_within(src..src + rel, dst);
        }
        let (d2, s2) = unescape_entity(&mut b, dst + rel, src + rel);
        dst = d2;
        src = s2;
    }
    b.truncate(dst);
    String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::unescape_string;

    #[test]
    fn matches_go_probe() {
        let cases = [
            ("&copy;", "©"),
            ("&notin;", "∉"),
            ("&amp", "&"),
            ("&copy", "©"),
            ("&nbsp", "\u{00a0}"),
            ("&#x;", "\u{fffd}"),
            ("&#x41;", "A"),
            ("&#0;", "\u{fffd}"),
            ("&#1114112;", "\u{fffd}"),
            ("&#1114113;", "\u{fffd}"),
            ("&unknown;", "&unknown;"),
            ("&ampamp;", "&amp;"),
            ("&lt3", "<3"),
            ("&&&", "&&&"),
            ("&#;", "&#;"),
            ("&#x", "&#x"),
            ("&#", "&#"),
            ("a&b", "a&b"),
            ("&AMP;", "&"),
            ("&Amp;", "&Amp;"),
            ("&#39;", "'"),
            ("&NotEqualTilde;", "\u{2242}\u{0338}"),
            ("&#128;", "\u{20ac}"),
            ("&#x10000;", "\u{10000}"),
            ("&#xD800;", "\u{fffd}"),
            ("&#-1;", "&#-1;"),
        ];
        for (input, want) in cases {
            assert_eq!(unescape_string(input), want, "input {input}");
        }
    }
}
