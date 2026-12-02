//! Go encoding/base64 StdEncoding 解码（对齐 decodeQuantum 的错误偏移口径）。

/// base64 字符表取值；非法字符返回 None。
#[expect(clippy::must_use)]
pub fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Go base64.StdEncoding.Decode：返回 Err(offset) 对应 CorruptInputError。
#[expect(clippy::must_use)]
pub fn b64_decode_std(src: &[u8]) -> Result<Vec<u8>, usize> {
    let mut out = Vec::new();
    let mut si = 0usize;
    while si < src.len() {
        let mut dbuf = [0u8; 4];
        let mut dlen = 4usize;
        let mut j = 0usize;
        let mut trailing_err: Option<usize> = None;
        let mut padded = false;
        while j < 4 {
            if si == src.len() {
                if j == 0 {
                    return Ok(out);
                }
                // StdEncoding 恒带 padding：j != 0 一律报错。
                return Err(si - j);
            }
            let inb = src[si];
            si += 1;
            if let Some(v) = b64_val(inb) {
                dbuf[j] = v;
                j += 1;
                continue;
            }
            if inb == b'\n' || inb == b'\r' {
                // Go for 循环的 j-- 与自增相抵，j 不变直接重试。
                continue;
            }
            if inb != b'=' {
                return Err(si - 1);
            }
            match j {
                0 | 1 => return Err(si - 1),
                2 => {
                    while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                        si += 1;
                    }
                    if si == src.len() {
                        return Err(src.len());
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
                trailing_err = Some(si);
            }
            dlen = j;
            padded = true;
            break;
        }
        let val = ((dbuf[0] as u32) << 18) | ((dbuf[1] as u32) << 12) | ((dbuf[2] as u32) << 6) | (dbuf[3] as u32);
        out.push((val >> 16) as u8);
        if dlen >= 3 {
            out.push((val >> 8) as u8);
        }
        if dlen >= 4 {
            out.push(val as u8);
        }
        if padded {
            if let Some(offset) = trailing_err {
                return Err(offset);
            }
            return Ok(out);
        }
    }
    Ok(out)
}
