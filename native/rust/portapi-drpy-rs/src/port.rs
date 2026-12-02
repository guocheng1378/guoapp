//! Port of `core/provider_drpy.go`：drpy 源运行时的 AES 加解密集群
//! （drpyAESCBC/drpyAESECB/drpyPad/drpyUnpad）+ aesCall 参数处理路径。
//!
//! 其余函数全是 goja 运行时方法（依赖 Downloader/锁/上下文），按范围跳过。
//! 包装层的 base64 解码走 decodeModuleBase64 语义（补 padding + url-safe
//! 字符替换），AES 核心复用 go-compat gocrypto 的原语。

#![forbid(unsafe_code)]

use go_compat::gocrypto::{aes_expand_key, base64_std};

/// Go base64.StdEncoding 解码（decodeModuleBase64 已补齐 padding 并替换
/// url-safe 字符，此处只处理标准字母表）。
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
/// Err 携带 CorruptInputError 的原始偏移（\r\n 跳过但偏移按原始位置累计）。
/// 返回 (解码字节, 是否有 trailing garbage)。
fn b64_decode(s: &str) -> Result<(Vec<u8>, bool), usize> {
    let src = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(src.len() / 4 * 3 + 3);
    let mut si = 0usize;
    loop {
        // decodeQuantum
        let mut dbuf = [0u8; 4];
        let mut dlen = 4usize;
        let mut j = 0usize;
        let mut trailing = false;
        while j < 4 {
            if src.len() == si {
                if j == 0 {
                    return Ok((out, false));
                }
                // j==1 或 padChar != NoPadding（Std 恒有 padding）
                return Err(si - j);
            }
            let in_byte = src[si];
            si += 1;
            let decoded = b64_val(in_byte);
            if let Some(v) = decoded {
                dbuf[j] = v;
                j += 1;
                continue;
            }
            if in_byte == b'\n' || in_byte == b'\r' {
                continue; // j-- 与 j++ 相消
            }
            if in_byte != b'=' {
                return Err(si - 1);
            }
            // 已到末尾且有 padding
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
                        return Err(si - 1); // incorrect padding
                    }
                    si += 1;
                }
                _ => {}
            }
            while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                si += 1;
            }
            if si < src.len() {
                trailing = true; // trailing garbage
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
        if trailing {
            return Ok((out, true));
        }
        if si >= src.len() {
            return Ok((out, false));
        }
    }
}

/// decodeModuleBase64：TrimSpace、url-safe 字符替换、补 padding 后标准解码。
/// 错误文案与 Go 对齐：长度 %4==1 报「base64 长度无效」，其余报
/// 「illegal base64 data at input byte N」（N 为首个非法字符的字节偏移）。
fn decode_module_base64(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let text = text.replace('-', "+").replace('_', "/");
    let padded = match text.len() % 4 {
        0 => text,
        2 => format!("{}==", text),
        3 => format!("{}=", text),
        _ => return Err("base64 长度无效".to_string()),
    };
    b64_decode(&padded)
        .map(|(bytes, _)| bytes)
        .map_err(|offset| format!("illegal base64 data at input byte {}", offset))
}

/// Go crypto/aes.NewCipher：密钥 16/24/32 字节，其余报错并带实际长度。
fn aes_expand_round_keys(key: &[u8]) -> Result<Vec<[u8; 16]>, String> {
    match key.len() {
        16 | 24 | 32 => Ok(aes_expand_key(key)),
        _ => Err(format!("crypto/aes: invalid key size {}", key.len())),
    }
}

/// drpyPad：按 PKCS7/Zero 补齐到块大小。
fn drpy_pad(data: &[u8], size: usize, padding: &str) -> Vec<u8> {
    if padding == "NOPADDING" {
        return data.to_vec();
    }
    let remainder = data.len() % size;
    if remainder == 0 && padding == "PKCS7" {
        let mut padded = data.to_vec();
        padded.resize(data.len() + size, size as u8);
        return padded;
    }
    let filled = size - remainder;
    let mut padded = data.to_vec();
    padded.resize(data.len() + filled, 0);
    if padding == "PKCS7" {
        for b in &mut padded[data.len()..] {
            *b = filled as u8;
        }
    }
    padded
}

/// drpyUnpad：去除 PKCS7/Zero padding；非法 padding 原样返回。
fn drpy_unpad(data: &[u8], padding: &str) -> Vec<u8> {
    if data.is_empty() {
        return data.to_vec();
    }
    if padding == "PKCS7" {
        let filled = data[data.len() - 1] as usize;
        if filled > 0 && filled <= 16 && filled <= data.len() {
            let valid = data[data.len() - filled..]
                .iter()
                .all(|&b| b as usize == filled);
            if valid {
                return data[..data.len() - filled].to_vec();
            }
        }
        return data.to_vec();
    }
    if padding == "ZERO" {
        for i in (0..data.len()).rev() {
            if data[i] != 0 {
                return data[..i + 1].to_vec();
            }
        }
        return Vec::new();
    }
    data.to_vec()
}

/// AES 块解密：gocrypto 的 aes128_decrypt_block 只支持 128 位（11 轮），
/// 24/32 位密钥在此按 FIPS-197 逆轮展开（复用 inv_sbox 与 gmul）。
fn aes_decrypt_block(round_keys: &[[u8; 16]], block: &mut [u8; 16]) {
    let rounds = round_keys.len() - 1;
    if rounds == 10 {
        if let Ok(keys) = <&[[u8; 16]; 11]>::try_from(round_keys) {
            go_compat::gocrypto::aes128_decrypt_block(keys, block);
        }
        return;
    }
    let inv_sbox = go_compat::gocrypto::aes_inv_sbox();
    // AddRoundKey(rounds)
    for i in 0..16 {
        block[i] ^= round_keys[rounds][i];
    }
    for round in (1..rounds).rev() {
        let mut t = [0u8; 16];
        for col in 0..4 {
            for row in 0..4 {
                t[col * 4 + row] = block[((col + 4 - row) % 4) * 4 + row];
            }
        }
        for b in t.iter_mut() {
            *b = inv_sbox[*b as usize];
        }
        for i in 0..16 {
            t[i] ^= round_keys[round][i];
        }
        let mut out = [0u8; 16];
        for c in 0..4 {
            let a = [t[c * 4], t[c * 4 + 1], t[c * 4 + 2], t[c * 4 + 3]];
            out[c * 4] = gmul(a[0], 0x0e) ^ gmul(a[1], 0x0b) ^ gmul(a[2], 0x0d) ^ gmul(a[3], 0x09);
            out[c * 4 + 1] =
                gmul(a[0], 0x09) ^ gmul(a[1], 0x0e) ^ gmul(a[2], 0x0b) ^ gmul(a[3], 0x0d);
            out[c * 4 + 2] =
                gmul(a[0], 0x0d) ^ gmul(a[1], 0x09) ^ gmul(a[2], 0x0e) ^ gmul(a[3], 0x0b);
            out[c * 4 + 3] =
                gmul(a[0], 0x0b) ^ gmul(a[1], 0x0d) ^ gmul(a[2], 0x09) ^ gmul(a[3], 0x0e);
        }
        *block = out;
    }
    let mut t = [0u8; 16];
    for col in 0..4 {
        for row in 0..4 {
            t[col * 4 + row] = block[((col + 4 - row) % 4) * 4 + row];
        }
    }
    for b in t.iter_mut() {
        *b = inv_sbox[*b as usize];
    }
    for i in 0..16 {
        t[i] ^= round_keys[0][i];
    }
    *block = t;
}

/// GF(2^8) 乘法（与 gocrypto gmul 一致）。
fn gmul(a: u8, b: u8) -> u8 {
    let mut p = 0u8;
    let mut a = a;
    let mut b = b;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

/// AES 错误通道：BlockLen 走包装层 "ERR:" 前缀；IvPanic 对齐 Go 标准库
/// cipher.NewCBCEncrypter/NewCBCDecrypter 的 panic 文案（Rust 侧以 Err 透传，
/// Go 桥接 panic(err) 输出原文，与 Go 原生 panic 逐字一致）。
enum AesFail {
    BlockLen,
    IvPanic(&'static str),
}

/// AES-CBC 加解密核心（对齐 Go drpyAESCBC：pad → 块对齐校验 → 空数据 nil →
/// NewCBCEncrypter/Decrypter（IV 校验 panic）→ 解密后 unpad）。
fn aes_cbc(
    round_keys: &[[u8; 16]],
    iv: &[u8],
    data: &[u8],
    encrypt: bool,
    padding: &str,
) -> Result<Option<Vec<u8>>, AesFail> {
    let block_size = 16usize;
    let data: Vec<u8> = if encrypt {
        drpy_pad(data, block_size, padding)
    } else if !data.len().is_multiple_of(block_size) {
        return Err(AesFail::BlockLen); // AES 密文长度不是块大小的整数倍
    } else {
        data.to_vec()
    };
    if data.is_empty() {
        return Ok(None);
    }
    if iv.len() != block_size {
        return Err(AesFail::IvPanic(if encrypt {
            "cipher.NewCBCEncrypter"
        } else {
            "cipher.NewCBCDecrypter"
        }));
    }
    let mut out = vec![0u8; data.len()];
    if encrypt {
        cbc_encrypt(round_keys, iv, &data, &mut out);
    } else {
        cbc_decrypt(round_keys, iv, &data, &mut out);
    }
    if !encrypt {
        out = drpy_unpad(&out, padding);
    }
    Ok(Some(out))
}

/// AES-ECB 加解密核心（标准库不直接提供，逐块实现；无 nil 路径，空数据得空切片）。
fn aes_ecb(
    round_keys: &[[u8; 16]],
    data: &[u8],
    encrypt: bool,
    padding: &str,
) -> Result<Option<Vec<u8>>, AesFail> {
    let size = 16usize;
    let data: Vec<u8> = if encrypt {
        drpy_pad(data, size, padding)
    } else if !data.len().is_multiple_of(size) {
        return Err(AesFail::BlockLen); // AES 密文长度不是块大小的整数倍
    } else {
        data.to_vec()
    };
    let mut out = vec![0u8; data.len()];
    for offset in (0..data.len()).step_by(size) {
        let mut block = [0u8; 16];
        block.copy_from_slice(&data[offset..offset + size]);
        if encrypt {
            go_compat::gocrypto::aes_encrypt_block(round_keys, &mut block);
        } else {
            aes_decrypt_block(round_keys, &mut block);
        }
        out[offset..offset + size].copy_from_slice(&block);
    }
    if !encrypt {
        out = drpy_unpad(&out, padding);
    }
    Ok(Some(out))
}

/// Go cipher.NewCBCEncrypter：逐块异或前一密文块（首块用 IV）。
fn cbc_encrypt(round_keys: &[[u8; 16]], iv: &[u8], data: &[u8], out: &mut [u8]) {
    let mut prev: [u8; 16] = iv[..16].try_into().unwrap_or([0u8; 16]);
    for (chunk, out_chunk) in data.chunks(16).zip(out.chunks_mut(16)) {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = chunk[i] ^ prev[i];
        }
        go_compat::gocrypto::aes_encrypt_block(round_keys, &mut block);
        out_chunk.copy_from_slice(&block);
        prev = block;
    }
}

/// Go cipher.NewCBCDecrypter：先解密当前块，再与前密文块异或（首块用 IV）。
fn cbc_decrypt(round_keys: &[[u8; 16]], iv: &[u8], data: &[u8], out: &mut [u8]) {
    let mut prev: [u8; 16] = iv[..16].try_into().unwrap_or([0u8; 16]);
    for (chunk, out_chunk) in data.chunks(16).zip(out.chunks_mut(16)) {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);
        aes_decrypt_block(round_keys, &mut block);
        for i in 0..16 {
            out_chunk[i] = block[i] ^ prev[i];
        }
        prev = chunk.try_into().unwrap_or([0u8; 16]);
    }
}

/// 包装层参数处理路径：逐字转写 aesCall 的 base64 解码、mode/padding 默认值
/// 与块构造逻辑。返回 (结果 base64 或 "null"，或 (文案, 是否 panic 级))。
/// ecb=true 走 drpyAESECB（iv 不用），false 走 drpyAESCBC。
fn aes_run(
    key_b64: &str,
    iv_b64: &str,
    data_b64: &str,
    encrypt: bool,
    padding: &str,
    ecb: bool,
) -> Result<String, (String, bool)> {
    let data: Vec<u8> = if encrypt {
        data_b64.as_bytes().to_vec()
    } else {
        match decode_module_base64(data_b64) {
            Ok(d) => d,
            Err(e) => return Err((e, false)),
        }
    };
    let key = match decode_module_base64(key_b64) {
        Ok(k) => k,
        Err(e) => return Err((e, false)),
    };
    let iv: Vec<u8> = if !iv_b64.is_empty() {
        match decode_module_base64(iv_b64) {
            Ok(v) => v,
            Err(e) => return Err((e, false)),
        }
    } else {
        vec![0u8; 16]
    };
    let round_keys = match aes_expand_round_keys(&key) {
        Ok(k) => k,
        Err(e) => return Err((e, false)),
    };
    let result = if ecb {
        aes_ecb(&round_keys, &data, encrypt, padding)
    } else {
        aes_cbc(&round_keys, &iv, &data, encrypt, padding)
    };
    match result {
        Err(AesFail::BlockLen) => Err(("AES 密文长度不是块大小的整数倍".to_string(), false)),
        Err(AesFail::IvPanic(name)) => {
            Err((format!("{}: IV length must equal block size", name), true))
        }
        // Go 包装层加解密统一 base64.StdEncoding.EncodeToString 输出。
        Ok(None) => Ok("null".to_string()),
        Ok(Some(bytes)) => Ok(base64_std(&bytes)),
    }
}

/// Port of `PortDrpyAESCBC`：CBC 模式加解密（包装层口径：成功输出 base64，
/// nil 结果输出 "null"，错误输出 "ERR:" 前缀文案；Go 标准库 panic 文案以
/// Err 原文透传，Go 桥接 panic(err) 与原生 panic 逐字一致）。
pub fn port_drpy_aescbc(
    key_b64: String,
    iv_b64: String,
    data_b64: String,
    encrypt: bool,
    padding: String,
) -> Result<String, String> {
    match aes_run(&key_b64, &iv_b64, &data_b64, encrypt, &padding, false) {
        Ok(s) => Ok(s),
        Err((e, panic_level)) => {
            if panic_level {
                Err(e)
            } else {
                Ok(format!("ERR:{}", e))
            }
        }
    }
}

/// Port of `PortDrpyAESECB`：ECB 模式加解密（iv 仅用于接口对齐）。
pub fn port_drpy_aesecb(
    key_b64: String,
    iv_b64: String,
    data_b64: String,
    encrypt: bool,
    padding: String,
) -> Result<String, String> {
    match aes_run(&key_b64, &iv_b64, &data_b64, encrypt, &padding, true) {
        Ok(s) => Ok(s),
        Err((e, panic_level)) => {
            if panic_level {
                Err(e)
            } else {
                Ok(format!("ERR:{}", e))
            }
        }
    }
}
