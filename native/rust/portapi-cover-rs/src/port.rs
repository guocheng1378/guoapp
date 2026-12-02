#![forbid(unsafe_code)]

use go_compat::gocrypto::{aes128_cbc_decrypt, base64_std};
use go_compat::json::Kind;
use go_compat::stdlib::url_parse;

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}
use serde_json::{Value, json};

// ---------- base64（Go encoding/base64 语义） ----------

/// Go base64 字符表值；非法字符返回 None。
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

/// Go base64 解码（StdEncoding / RawStdEncoding）：跳过 \r\n；Std 要求
/// padding 且必须整组；Raw 允许缺省 padding；非法字符/位置报错。
fn b64_decode(s: &str, raw: bool) -> Result<Vec<u8>, ()> {
    let chars: Vec<u8> = s.bytes().filter(|&b| b != b'\r' && b != b'\n').collect();
    let n = chars.len();
    let mut out = Vec::with_capacity(n / 4 * 3 + 3);
    let mut i = 0usize;
    while i < n {
        let rem = n - i;
        if rem >= 4 {
            let q = &chars[i..i + 4];
            let eq = q.iter().position(|&c| c == b'=');
            match eq {
                None => {
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    let v2 = b64_val(q[2]).ok_or(())?;
                    let v3 = b64_val(q[3]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                    out.push((v2 << 6) | v3);
                    i += 4;
                }
                Some(2) => {
                    if raw || q[3] != b'=' || i + 4 != n {
                        return Err(());
                    }
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    i += 4;
                }
                Some(3) => {
                    if raw || i + 4 != n {
                        return Err(());
                    }
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    let v2 = b64_val(q[2]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                    i += 4;
                }
                Some(_) => return Err(()),
            }
        } else {
            // 尾组不足 4：Std 必须是 2+1 padding 或 3+1 padding；Raw 允许 2/3
            match (raw, rem) {
                (true, 2) | (true, 3) => {
                    let v0 = b64_val(chars[i]).ok_or(())?;
                    let v1 = b64_val(chars[i + 1]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    if rem == 3 {
                        let v2 = b64_val(chars[i + 2]).ok_or(())?;
                        out.push((v1 << 4) | (v2 >> 2));
                    }
                }
                (false, 4) => {}
                _ => return Err(()),
            }
            break;
        }
    }
    Ok(out)
}

/// 包装层 base64 入口解码：失败返回 None（对应 "ERR:illegal base64 data"）。
fn wrapper_decode(data_b64: &str) -> Option<Vec<u8>> {
    b64_decode(data_b64, false).ok()
}

// ---------- validNativeCoverURL ----------

/// Go u.Hostname()：splitHostPort——最后一个冒号若构成合法可选端口则剥离
/// 端口；方括号 IPv6 去括号。
fn url_hostname(host: &[u8]) -> String {
    let host_str = String::from_utf8_lossy(host).to_string();
    let mut host = host_str.as_str();
    if let Some(colon) = host.rfind(':') {
        let port = &host[colon..];
        // validOptionalPort：空串或 ":数字*"
        let valid = port == ":" || port[1..].bytes().all(|b| b.is_ascii_digit());
        if valid {
            host = &host[..colon];
        }
    }
    if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
        host = &host[1..host.len() - 1];
    }
    host.to_string()
}

/// validNativeCoverURL：非 nil 且 scheme 为 http/https、Hostname 非空、
/// 无 userinfo。
fn valid_native_cover_url(address: Option<&go_compat::stdlib::GoUrl>) -> bool {
    let Some(address) = address else {
        return false;
    };
    (address.scheme == "https" || address.scheme == "http")
        && !url_hostname(&address.host).is_empty()
        && address.user.is_none()
}

// ---------- nativeIsCoverImage / isHEICImage ----------

/// isHEICImage：ftyp box 且声明 size ≤ 256，box 内品牌含 heic 族。
fn is_heic_image(data: &[u8]) -> bool {
    if data.len() < 16 || &data[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as u64;
    if size < 16 || size > data.len() as u64 || size > 256 {
        return false;
    }
    let mut offset = 8usize;
    while offset + 4 <= size as usize {
        if offset != 12 {
            match &data[offset..offset + 4] {
                b"heic" | b"heix" | b"hevc" | b"hevx" => return true,
                _ => {}
            }
        }
        offset += 4;
    }
    false
}

/// nativeIsCoverImage：HEIC/PNG/JPEG/GIF/WEBP/AVIF/HEIF 魔数判断。
fn native_is_cover_image(data: &[u8]) -> bool {
    if is_heic_image(data) {
        return true;
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'])
        || data.starts_with(&[0xff, 0xd8, 0xff])
        || data.starts_with(b"GIF87a")
        || data.starts_with(b"GIF89a")
    {
        return true;
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return true;
    }
    if data.len() >= 16 && &data[4..8] == b"ftyp" {
        match &data[8..12] {
            b"avif" | b"avis" | b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" => return true,
            _ => {}
        }
    }
    false
}

// ---------- decodeBeaboxDataURLCover ----------

/// decodeBeaboxDataURLCover：前 4096 字节逐字节 XOR 18 还原
/// 「data:image/...;base64,...」文本，解析出图片字节；非该格式返回 None。
fn decode_beabox_data_url_cover(data: &[u8]) -> Option<Vec<u8>> {
    const BEABOX_COVER_XOR_KEY: u8 = 18;
    const BEABOX_COVER_XOR_BYTES: usize = 4096;
    if data.len() < 16 {
        return None;
    }
    let mut plain = data.to_vec();
    for byte in plain.iter_mut().take(BEABOX_COVER_XOR_BYTES) {
        *byte ^= BEABOX_COVER_XOR_KEY;
    }
    if !plain.starts_with(b"data:") {
        return None;
    }
    let comma = plain.iter().position(|&c| c == b',')?;
    if comma > 256 || !plain[..comma].windows(6).any(|w| w == b"base64") {
        return None;
    }
    let payload_text = String::from_utf8_lossy(&plain[comma + 1..]).to_string();
    let payload = go_trim(&payload_text);
    if payload.is_empty() {
        return None;
    }
    // base64.StdEncoding 失败再试 RawStdEncoding；均失败返回 None。
    match b64_decode(payload, false) {
        Ok(decoded) => Some(decoded),
        Err(_) => b64_decode(payload, true).ok(),
    }
}

// ---------- nativeDecodeCover ----------

/// pkcs7Unpad：长度须为块大小整数倍，pad 值 1..=blockSize 且尾部全为 pad。
fn pkcs7_unpad(src: &[u8], block_size: usize) -> Option<&[u8]> {
    if src.is_empty() || !src.len().is_multiple_of(block_size) {
        return None;
    }
    let pad = src[src.len() - 1] as usize;
    if pad == 0 || pad > block_size || pad > src.len() {
        return None;
    }
    if src[src.len() - pad..].iter().any(|&v| v as usize != pad) {
        return None;
    }
    Some(&src[..src.len() - pad])
}

/// nativeDecodeCover：依次尝试原样 / 笔盒 data URL 还原 / Salted__ 前缀
/// AES-CBC 解密 / 前 100 字节 XOR；全部失败返回原数据。
fn native_decode_cover(data: &[u8]) -> Vec<u8> {
    if native_is_cover_image(data) {
        return data.to_vec();
    }
    if let Some(decoded) =
        decode_beabox_data_url_cover(data).filter(|decoded| native_is_cover_image(decoded))
    {
        return decoded;
    }
    let mut encrypted: &[u8] = data;
    if encrypted.starts_with(b"Salted__") && encrypted.len() > 16 {
        encrypted = &encrypted[16..];
    }
    if !encrypted.is_empty() {
        // 零填充到块大小整数倍后 CBC 解密，再截回原长度。
        let padded_len = encrypted.len().div_ceil(16) * 16;
        let mut plain = encrypted.to_vec();
        plain.resize(padded_len, 0);
        aes128_cbc_decrypt(b"f5d965df75336270", b"97b60394abc2fbe1", &mut plain);
        plain.truncate(encrypted.len());
        if let Some(unpadded) =
            pkcs7_unpad(&plain, 16).filter(|unpadded| native_is_cover_image(unpadded))
        {
            return unpadded.to_vec();
        }
        if native_is_cover_image(&plain) {
            return plain;
        }
    }
    let mut plain = data.to_vec();
    let key = b"2019ysapp7527";
    for index in 0..plain.len().min(100) {
        plain[index] ^= key[index % key.len()];
    }
    if native_is_cover_image(&plain) {
        return plain;
    }
    data.to_vec()
}

// ---------- hongguoCoverAddress ----------

/// hongguoCoverAddress：TrimSpace 后跳过空串与超长（8192 字节），"//" 前缀
/// 补 "https:"，url.Parse 成功且合法即返回（补前缀后的值）。
fn hongguo_cover_address(values: &[String]) -> String {
    for value in values {
        let value = go_trim(value);
        if value.is_empty() || value.len() > 8192 {
            continue;
        }
        // Go 是 "https:" + value（保留 "//"），不是去掉后再拼。
        let value = if value.starts_with("//") {
            format!("https:{}", value)
        } else {
            value.to_string()
        };
        if url_parse(&value)
            .ok()
            .filter(|parsed| valid_native_cover_url(Some(parsed)))
            .is_some()
        {
            return value;
        }
    }
    String::new()
}

// ---------- 端口函数 ----------

/// PortValidNativeCoverURL：URL 字符串合法性；解析失败按 nil 处理。
pub fn port_valid_native_cover_url(raw_url: String) -> Result<Value, String> {
    let parsed = url_parse(&raw_url).ok();
    Ok(json!(valid_native_cover_url(parsed.as_ref())))
}

/// PortNativeDecodeCover：base64 入/出；解码失败为包装层约定错误。
pub fn port_native_decode_cover(data_b64: String) -> Result<Value, String> {
    let Some(data) = wrapper_decode(&data_b64) else {
        return Ok(json!("ERR:illegal base64 data"));
    };
    Ok(json!(base64_std(&native_decode_cover(&data))))
}

/// PortDecodeBeaboxDataURLCover：base64 入/出；非该格式返回空串。
pub fn port_decode_beabox_data_url_cover(data_b64: String) -> Result<Value, String> {
    let Some(data) = wrapper_decode(&data_b64) else {
        return Ok(json!("ERR:illegal base64 data"));
    };
    Ok(json!(match decode_beabox_data_url_cover(&data) {
        Some(decoded) => base64_std(&decoded),
        None => String::new(),
    }))
}

/// PortNativeIsCoverImage：base64 入，魔数判断。
pub fn port_native_is_cover_image(data_b64: String) -> Result<Value, String> {
    let Some(data) = wrapper_decode(&data_b64) else {
        return Ok(json!(false));
    };
    Ok(json!(native_is_cover_image(&data)))
}

/// PortHongguoCoverAddress：JSON 字符串数组入参；解码错误以 "ERR:"+msg
/// 普通返回（与 Go 包装一致）。
pub fn port_hongguo_cover_address(values_json: String) -> Result<Value, String> {
    let node = match go_compat::json::parse(values_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(json!(format!("ERR:{e}"))),
    };
    // Go json：顶层 null 解进切片是 no-op（零值 nil）。
    if node.kind == Kind::Null {
        return Ok(json!(hongguo_cover_address(&[])));
    }
    if node.kind != Kind::Array {
        return Ok(json!(format!(
            "ERR:{}",
            go_compat::gostruct::err_top(&node, "[]string")
        )));
    }
    let mut values = Vec::with_capacity(node.arr.len());
    for item in &node.arr {
        match item.kind {
            Kind::String => values.push(item.str_val.clone()),
            Kind::Null => values.push(String::new()),
            _ => {
                return Ok(json!(format!(
                    "ERR:{}",
                    go_compat::gostruct::err_elem(item, ".0", "string")
                )));
            }
        }
    }
    Ok(json!(hongguo_cover_address(&values)))
}
