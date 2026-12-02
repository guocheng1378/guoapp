//! Go 标准库语义的 Rust 移植，供各 portapi-* crate 共享（此前散落各 crate 逐份复制）。
//!
//! - `base64`：Go `encoding/base64` 的 StdEncoding（严格解码 + 带填充编码）。
//! - `equal_fold`：Go `strings.EqualFold`（rune SimpleFold 折叠轨道）。
//!
//! 实现与 portapi-drpy-source-rs / portapi-dongpiandi-rs 内的已验证副本逐字一致。

/// Go base64.StdEncoding 的解码值表：字符 → 6bit 值。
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

/// Go base64.StdEncoding.DecodeString：decodeQuantum 逐行移植。
/// Err 携带 CorruptInputError 的原始偏移；换行在量子内跳过但偏移按原位累计。
/// 填充量子之后若还有非换行字节（含再一个 '='），按 trailing garbage 报错。
pub fn b64_decode_strict(src: &[u8]) -> Result<Vec<u8>, usize> {
    let mut out: Vec<u8> = Vec::with_capacity(src.len() / 4 * 3 + 3);
    if src.is_empty() {
        return Ok(out);
    }
    let mut si = 0usize;
    while si < src.len() {
        // decodeQuantum
        let mut dbuf = [0u8; 4];
        let mut dlen = 4usize;
        let mut j = 0usize;
        let mut trailing: Option<usize> = None;
        while j < 4 {
            if src.len() == si {
                if j == 0 {
                    return Ok(out); // 不可达：外层保证 si < len
                }
                // StdEncoding padChar != NoPadding：中途截断即错
                return Err(si - j);
            }
            let in_byte = src[si];
            si += 1;
            if let Some(v) = b64_val(in_byte) {
                dbuf[j] = v;
                j += 1;
                continue;
            }
            if in_byte == b'\n' || in_byte == b'\r' {
                continue; // Go 的 j-- 与循环 j++ 相消
            }
            if in_byte != b'=' {
                return Err(si - 1);
            }
            // 已到填充段
            match j {
                0 | 1 => return Err(si - 1), // incorrect padding
                2 => {
                    // "==" 预期，第一个 = 已消费；跳过换行
                    while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                        si += 1;
                    }
                    if si == src.len() {
                        return Err(src.len()); // not enough padding
                    }
                    if src[si] != b'=' {
                        return Err(si - 1);
                    }
                    si += 1;
                }
                _ => {}
            }
            while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                si += 1;
            }
            if si < src.len() {
                trailing = Some(si); // trailing garbage
            }
            dlen = j;
            break;
        }
        // 4x 6bit → 3 bytes
        let val = (dbuf[0] as u32) << 18
            | (dbuf[1] as u32) << 12
            | (dbuf[2] as u32) << 6
            | dbuf[3] as u32;
        let bytes = [(val >> 16) as u8, (val >> 8) as u8, val as u8];
        out.extend_from_slice(&bytes[..dlen - 1]);
        if let Some(offset) = trailing {
            return Err(offset);
        }
    }
    Ok(out)
}

/// Go base64.StdEncoding.EncodeToString（带 padding）。
pub fn base64_std(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let val = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(val >> 18) as usize & 63] as char);
        out.push(TABLE[(val >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(val >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[val as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Go strings.EqualFold：按 rune SimpleFold（ſ/K/Å/µ 折叠轨道，dongpiandi 同款）。
fn fold_norm(c: char) -> char {
    match c {
        'ſ' => 's',                            // LONG S ↔ s
        '\u{212A}' => 'k',                     // KELVIN SIGN ↔ k
        '\u{212B}' => '\u{00E5}',              // ANGSTROM SIGN ↔ å
        '\u{00B5}' | '\u{039C}' => '\u{03BC}', // MICRO SIGN / CAPITAL MU ↔ μ
        other => other,
    }
}

/// Go strings.EqualFold：大小写折叠比较（SimpleFold 轨道内视为相等）。
pub fn go_equal_fold(a: &str, b: &str) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 与 Go base64.StdEncoding 对拍的基本样例。
    #[test]
    fn base64_roundtrip() {
        assert_eq!(base64_std(b""), "");
        assert_eq!(base64_std(b"f"), "Zg==");
        assert_eq!(base64_std(b"fo"), "Zm8=");
        assert_eq!(base64_std(b"foo"), "Zm9v");
        assert_eq!(b64_decode_strict(b"Zm9v").unwrap(), b"foo");
        assert_eq!(b64_decode_strict(b"Zg==").unwrap(), b"f");
        // 非法字符与坏填充按 Go 报 CorruptInputError 偏移。
        assert_eq!(b64_decode_strict(b"Zg=").unwrap_err(), 2);
        assert_eq!(b64_decode_strict(b"Zm9v!").unwrap_err(), 4);
    }

    /// 与 Go strings.EqualFold 对拍的基本样例。
    #[test]
    fn equal_fold_cases() {
        assert!(go_equal_fold("URL", "url"));
        assert!(go_equal_fold("ſ", "s"));
        assert!(!go_equal_fold("url", "ur1"));
    }
}
