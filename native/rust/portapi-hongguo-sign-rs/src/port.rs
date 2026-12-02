//! The Rust port of `core/portapi_hongguo_sign.go`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

use go_compat::gocrypto::{
    aes128_cbc_encrypt, append_uvarint, base64_std, go_hex_decode, hex_encode, hex_encode_upper,
    md5, sm3 as hongguo_sm3,
};

// ---------------------------------------------------------------------------
// 基础原语：hex / base64 / MD5 / AES-128-CBC（加密）/ uvarint
// 全部手写纯 Rust，对齐 Go encoding/hex、encoding/base64、crypto/md5、crypto/aes。
// ---------------------------------------------------------------------------

/// Go 侧 varint 闭包：追加 (field*8, value)。
fn varint_field(out: &mut Vec<u8>, field: u64, value: u64) {
    out.extend(append_uvarint(Vec::new(), field * 8));
    out.extend(append_uvarint(Vec::new(), value));
}

/// Go 侧 bytesField 闭包：追加 (field*8+2, len, value)。
fn bytes_field(out: &mut Vec<u8>, field: u64, value: &[u8]) {
    out.extend(append_uvarint(Vec::new(), field * 8 + 2));
    out.extend(append_uvarint(Vec::new(), value.len() as u64));
    out.extend_from_slice(value);
}

// ---------------------------------------------------------------------------
// Go 源函数的逐行移植
// ---------------------------------------------------------------------------

/// Port of `hongguoCommentPad`。
fn hongguo_comment_pad(data: &[u8]) -> Vec<u8> {
    let padding = 16 - data.len() % 16;
    let mut out = data.to_vec();
    out.extend(std::iter::repeat_n(padding as u8, padding));
    out
}

/// Port of `hongguoGorgonSig`（provider_hongguo_sign.go）：返回 (X-Gorgon hex, X-SS-STUB)。
fn hongguo_gorgon_sig(query: &[u8], body: Option<&[u8]>, stamp: u32) -> (String, String) {
    let query_hash = md5(query);
    let mut payload = [0u8; 20];
    payload[..4].copy_from_slice(&query_hash[..4]);
    let mut stub = String::new();
    if let Some(body) = body {
        let body_hash = md5(body);
        payload[4..8].copy_from_slice(&body_hash[..4]);
        stub = hex_encode_upper(&body_hash);
    }
    payload[12..16].copy_from_slice(&[0, 6, 11, 28]);
    payload[16..20].copy_from_slice(&stamp.to_be_bytes());
    let key: [u8; 20] = [
        0x44, 0xb9, 0xb9, 0xd9, 0xa4, 0xae, 0xf9, 0xfc, 0xa4, 0x93, 0xaa, 0x75, 0x7c, 0xa3, 0xc2,
        0xc4, 0xa4, 0x96, 0x93, 0x8f,
    ];
    for index in 0..payload.len() {
        payload[index] ^= key[index];
    }
    for index in 0..payload.len() {
        let mixed = payload[index].rotate_left(4) ^ payload[(index + 1) % payload.len()];
        payload[index] = mixed.reverse_bits() ^ 0xff ^ (payload.len() as u8);
    }
    let mut signature = vec![0x84, 0x04, 0x40, 0x1c, 0, 0];
    signature.extend_from_slice(&payload);
    (hex_encode(&signature), stub)
}

/// Port of `hongguoCommentGorgonSig`（provider_hongguo_comment_sign.go）。
fn hongguo_comment_gorgon_sig(query: &[u8], nonce: &[u8; 11], stamp: u32) -> String {
    let head2 = (nonce[0] % 7 + 1) << 5;
    let head3 = 0xe0 | (nonce[1] & 15);
    let mut seed = vec![0u8; 20];
    let hash = md5(query);
    seed[..4].copy_from_slice(&hash[..4]);
    seed[12..16].copy_from_slice(&[0, 1, 7, 4]);
    seed[16..20].copy_from_slice(&stamp.to_be_bytes());
    let key: [u8; 8] = [0x4a, 0, 0x16, head3, 0x47, 0x6c, 0, head2];
    let mut box_ = [0u8; 256];
    for (i, b) in box_.iter_mut().enumerate() {
        *b = i as u8;
    }
    let mut j: u8 = 0;
    for i in 0..256 {
        j = j.wrapping_add(box_[i]).wrapping_add(key[i & 7]);
        box_[i] = box_[j as usize];
    }
    j = 0;
    for (offset, b) in seed.iter_mut().enumerate() {
        let i = (offset + 1) as u8;
        j = j.wrapping_add(box_[i as usize]);
        box_[i as usize] = box_[j as usize];
        *b ^= box_[(box_[i as usize].wrapping_add(box_[j as usize])) as usize];
    }
    // Go: seed[i] = bits.Reverse8(bits.RotateLeft8(seed[i], 4)^seed[(i+1)%len(seed)]) ^ 0xeb
    for i in 0..seed.len() {
        let mixed = seed[i].rotate_left(4) ^ seed[(i + 1) % seed.len()];
        seed[i] = mixed.reverse_bits() ^ 0xeb;
    }
    let mut out = vec![0x84, 4, head2, head3, 0, 0];
    out.extend_from_slice(&seed);
    hex_encode(&out)
}

/// Argus/Ladon 共用的轮密钥派生（SM3(key+magic+key) → 72 轮常量）。
fn argus_rounds(key: &[u8; 32]) -> [u64; 72] {
    let mut seed = key.to_vec();
    seed.extend_from_slice(&[0x3c, 0xcc, 0x56, 0x7b]);
    seed.extend_from_slice(key);
    let derived = hongguo_sm3(&seed);
    let mut rounds = [0u64; 72];
    for i in 0..4 {
        rounds[i] = u64::from_le_bytes(derived[i * 8..i * 8 + 8].try_into().unwrap());
    }
    for i in 4..72 {
        let mixed = rounds[i - 1].rotate_right(3) ^ rounds[i - 3];
        // Go: mixed ^= bits.RotateLeft64(mixed, -1)（负数 = 右旋 1 位）
        let mixed = mixed ^ mixed.rotate_right(1);
        rounds[i] = !rounds[i - 4] ^ mixed ^ ((0x3dc94c3a046d678bu64 >> ((i - 4) % 62)) & 1) ^ 3;
    }
    rounds
}

/// Argus 共用的块加密 + 混淆 + 容器封装。
fn argus_seal(mut data: Vec<u8>, key: &[u8; 32], rounds: &[u64; 72]) -> String {
    for offset in (0..data.len()).step_by(16) {
        let mut left = u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap());
        let mut right = u64::from_le_bytes(data[offset + 8..offset + 16].try_into().unwrap());
        for round in rounds {
            // Go: left, right = right, left^(rotl(right,1)&rotl(right,8))^rotl(right,2)^round
            let new_left = right;
            right =
                left ^ (right.rotate_left(1) & right.rotate_left(8)) ^ right.rotate_left(2) ^ round;
            left = new_left;
        }
        data[offset..offset + 8].copy_from_slice(&left.to_le_bytes());
        data[offset + 8..offset + 16].copy_from_slice(&right.to_le_bytes());
    }
    let xor: [u8; 8] = [0xd0, 0x4f, 0xfd, 0xff, 0xd0, 0x4f, 0xfd, 0xff];
    for (i, b) in data.iter_mut().enumerate() {
        *b ^= xor[i % 8];
    }
    let mut full = xor.to_vec();
    full.extend_from_slice(&data);
    full.reverse();
    let mut container = vec![0xa6, 0xe7, 0x83, 0xee, 0x70, 0x01, 0x10, 0x09, 0x18];
    container.extend_from_slice(&full);
    container.push(0x56);
    container.push(0x7b);
    let mut container = hongguo_comment_pad(&container);
    let aes_key = md5(&key[..16]);
    let iv = md5(&key[16..]);
    aes128_cbc_encrypt(&aes_key, &iv, &mut container);
    let mut out = vec![0x3c, 0xcc];
    out.extend_from_slice(&container);
    base64_std(&out)
}

/// Go 侧 hongguoAppVersionName 常量（provider_hongguo_app.go）。
const HONGGUO_APP_VERSION_NAME: &[u8] = b"7.4.5.32";

/// Port of `hongguoPlayerArgus`（provider_hongguo_player_sign.go）。
fn hongguo_player_argus(
    query: &[u8],
    body: Option<&[u8]>,
    timestamp: u32,
    device_id: &[u8],
    nonce: &[u8; 11],
) -> String {
    let key: [u8; 32] =
        go_hex_decode(b"ac1adaae95a7af94a5114ab3b3a97dd80050aa0a39314c40528caec95256c28c")
            .try_into()
            .unwrap();
    let body_hash = match body {
        Some(body) => {
            let stub = md5(body);
            hongguo_sm3(&stub)
        }
        None => hongguo_sm3(&[0u8; 16]),
    };
    let query_hash = hongguo_sm3(query);
    // Go: varint(varint(varint(varint(nil, 1, 1), 2, 1), 3, 1), 7, 3348294860)
    let mut counters: Vec<u8> = Vec::new();
    varint_field(&mut counters, 1, 1);
    varint_field(&mut counters, 2, 1);
    varint_field(&mut counters, 3, 1);
    varint_field(&mut counters, 7, 3348294860);
    let mut environment: Vec<u8> = Vec::new();
    bytes_field(&mut environment, 1, b"25053RT47C");
    bytes_field(&mut environment, 2, b"16");
    bytes_field(&mut environment, 3, b"update_64");
    varint_field(&mut environment, 4, 2147483648);
    let mut message: Vec<u8> = Vec::new();
    varint_field(&mut message, 1, 0x20200929u64 * 2);
    varint_field(&mut message, 2, 2);
    varint_field(
        &mut message,
        3,
        u64::from(u32::from_le_bytes(nonce[6..10].try_into().unwrap())) & 0x7fffffff,
    );
    bytes_field(&mut message, 4, b"8662");
    bytes_field(&mut message, 5, device_id);
    bytes_field(&mut message, 6, b"1611921764");
    bytes_field(&mut message, 7, HONGGUO_APP_VERSION_NAME);
    bytes_field(&mut message, 8, b"v04.07.01-ml-android");
    varint_field(&mut message, 9, 135135744);
    bytes_field(&mut message, 10, &[0u8; 8]);
    varint_field(&mut message, 11, 0);
    varint_field(&mut message, 12, u64::from(timestamp) * 2);
    bytes_field(&mut message, 13, &body_hash[..6]);
    bytes_field(&mut message, 14, &query_hash[..6]);
    bytes_field(&mut message, 15, &counters);
    bytes_field(&mut message, 16, &[]);
    bytes_field(&mut message, 20, b"none");
    varint_field(&mut message, 21, 738);
    bytes_field(&mut message, 23, &environment);
    varint_field(&mut message, 25, 2);
    let data = hongguo_comment_pad(&message);
    let rounds = argus_rounds(&key);
    argus_seal(data, &key, &rounds)
}

/// Port of `hongguoPlayerLadon`（provider_hongguo_player_sign.go）。
fn hongguo_player_ladon(aid: &[u8], timestamp: u32, prefix: &[u8]) -> String {
    let mut hash_input = prefix.to_vec();
    hash_input.extend_from_slice(aid);
    let hash = md5(&hash_input);
    let digest = hex_encode(&hash).into_bytes();
    // Go: payload = timestamp + "-1611921764-" + aid
    let mut payload = timestamp.to_string().into_bytes();
    payload.extend_from_slice(b"-1611921764-");
    payload.extend_from_slice(aid);
    ladon_common(prefix, &digest, &payload)
}

/// Port of `hongguoCommentLadon`（provider_hongguo_comment_sign.go）。
fn hongguo_comment_ladon(aid: &[u8], timestamp: u32, prefix: &[u8]) -> String {
    let mut hash_input = prefix.to_vec();
    hash_input.extend_from_slice(aid);
    let hash = md5(&hash_input);
    let digest = hex_encode(&hash).into_bytes();
    // Go: payload = timestamp + "-1611921764-3019"（不含 aid）
    let mut payload = timestamp.to_string().into_bytes();
    payload.extend_from_slice(b"-1611921764-3019");
    ladon_common(prefix, &digest, &payload)
}

/// Ladon 共用主体：密钥调度 + 载荷加密（player 与 comment 仅载荷字面量不同）。
fn ladon_common(prefix: &[u8], digest: &[u8], payload: &[u8]) -> String {
    let mut left = u64::from_le_bytes(digest[..8].try_into().unwrap());
    let mut right = u64::from_le_bytes(digest[8..16].try_into().unwrap());
    let mut queue = vec![
        u64::from_le_bytes(digest[16..24].try_into().unwrap()),
        u64::from_le_bytes(digest[24..32].try_into().unwrap()),
    ];
    let mut keys = [0u64; 34];
    for (i, key) in keys.iter_mut().enumerate() {
        *key = left;
        let mixed = (right.rotate_right(8).wrapping_add(left)) ^ (i as u64);
        queue.push(mixed);
        left = mixed ^ left.rotate_left(3);
        // Go: right, queue = queue[0], queue[1:]
        right = queue[0];
        queue.remove(0);
    }
    let mut data = hongguo_comment_pad(payload);
    for offset in (0..data.len()).step_by(16) {
        let mut left = u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap());
        let mut right = u64::from_le_bytes(data[offset + 8..offset + 16].try_into().unwrap());
        for key in keys {
            // Go: right = key ^ (left + rotl(right, -8)); left = right ^ rotl(left, 3)
            right = key ^ (left.wrapping_add(right.rotate_right(8)));
            left = right ^ left.rotate_left(3);
        }
        data[offset..offset + 8].copy_from_slice(&left.to_le_bytes());
        data[offset + 8..offset + 16].copy_from_slice(&right.to_le_bytes());
    }
    let mut out = prefix.to_vec();
    out.extend_from_slice(&data);
    base64_std(&out)
}

/// Port of `hongguoCommentArgus`（provider_hongguo_comment_sign.go）。
fn hongguo_comment_argus(query: &[u8], timestamp: u32, nonce: &[u8; 11]) -> String {
    let key: [u8; 32] =
        go_hex_decode(b"ac1adaae95a7af94a5114ab3b3a97dd80050aa0a39314c40528caec95256c28c")
            .try_into()
            .unwrap();
    let mut message: Vec<u8> = Vec::new();
    varint_field(&mut message, 1, 0x20200929u64 * 2);
    varint_field(&mut message, 2, 2);
    varint_field(
        &mut message,
        3,
        u64::from(u32::from_le_bytes(nonce[6..10].try_into().unwrap())),
    );
    bytes_field(&mut message, 4, b"3019");
    bytes_field(&mut message, 6, b"1611921764");
    bytes_field(&mut message, 7, b"6.8.1.32");
    bytes_field(&mut message, 8, b"v04.07.01-ml-android");
    varint_field(&mut message, 9, 135135744);
    bytes_field(&mut message, 10, &[0u8; 8]);
    varint_field(&mut message, 12, u64::from(timestamp) * 2);
    let body_hash = hongguo_sm3(&[0u8; 16]);
    let query_hash = hongguo_sm3(query);
    bytes_field(&mut message, 13, &body_hash[..6]);
    bytes_field(&mut message, 14, &query_hash[..6]);
    let mut nested = vec![8u8, 2 + (nonce[10] % 49) * 2];
    for field in [2u64, 3, 4] {
        varint_field(&mut nested, field, 1388734);
    }
    bytes_field(&mut message, 15, &nested);
    bytes_field(&mut message, 20, b"none");
    varint_field(&mut message, 21, 738);
    let data = hongguo_comment_pad(&message);
    let rounds = argus_rounds(&key);
    argus_seal(data, &key, &rounds)
}

// ---------------------------------------------------------------------------
// 导出函数
// ---------------------------------------------------------------------------

/// Port of `PortHongguoSM3` (`core/portapi_hongguo_sign.go:13`).
pub fn port_hongguo_sm3(s: String) -> Result<String, String> {
    Ok(hex_encode(&hongguo_sm3(s.as_bytes())))
}

/// Port of `PortHongguoGorgon` (`core/portapi_hongguo_sign.go:21`).
pub fn port_hongguo_gorgon(
    query: String,
    body: String,
    has_body: bool,
    stamp: i64,
) -> Result<String, String> {
    let body_bytes = if has_body {
        Some(body.as_bytes())
    } else {
        None
    };
    let (gorgon, stub) = hongguo_gorgon_sig(query.as_bytes(), body_bytes, stamp as u32);
    // Go: json.Marshal(map[string]string{"gorgon":…, "stub":…})，键按字典序。
    Ok(format!("{{\"gorgon\":\"{gorgon}\",\"stub\":\"{stub}\"}}"))
}

/// Port of `PortHongguoCommentGorgon` (`core/portapi_hongguo_sign.go:32`).
pub fn port_hongguo_comment_gorgon(
    query: String,
    nonce_hex: String,
    stamp: i64,
) -> Result<String, String> {
    let decoded = go_hex_decode(nonce_hex.as_bytes());
    let mut nonce = [0u8; 11];
    let n = decoded.len().min(11);
    nonce[..n].copy_from_slice(&decoded[..n]);
    Ok(hongguo_comment_gorgon_sig(
        query.as_bytes(),
        &nonce,
        stamp as u32,
    ))
}

/// Port of `PortHongguoPlayerArgus` (`core/portapi_hongguo_sign.go:41`).
pub fn port_hongguo_player_argus(
    query: String,
    body: String,
    has_body: bool,
    timestamp: i64,
    device_id: String,
    nonce_hex: String,
) -> Result<String, String> {
    let body_bytes = if has_body {
        Some(body.as_bytes())
    } else {
        None
    };
    let decoded = go_hex_decode(nonce_hex.as_bytes());
    let mut nonce = [0u8; 11];
    let n = decoded.len().min(11);
    nonce[..n].copy_from_slice(&decoded[..n]);
    Ok(hongguo_player_argus(
        query.as_bytes(),
        body_bytes,
        timestamp as u32,
        device_id.as_bytes(),
        &nonce,
    ))
}

/// Port of `PortHongguoPlayerLadon` (`core/portapi_hongguo_sign.go:53`).
pub fn port_hongguo_player_ladon(
    aid: String,
    timestamp: i64,
    prefix_hex: String,
) -> Result<String, String> {
    let prefix = go_hex_decode(prefix_hex.as_bytes());
    Ok(hongguo_player_ladon(
        aid.as_bytes(),
        timestamp as u32,
        &prefix,
    ))
}

/// Port of `PortHongguoCommentArgus` (`core/portapi_hongguo_sign.go:59`).
pub fn port_hongguo_comment_argus(
    query: String,
    timestamp: i64,
    nonce_hex: String,
) -> Result<String, String> {
    let decoded = go_hex_decode(nonce_hex.as_bytes());
    let mut nonce = [0u8; 11];
    let n = decoded.len().min(11);
    nonce[..n].copy_from_slice(&decoded[..n]);
    Ok(hongguo_comment_argus(
        query.as_bytes(),
        timestamp as u32,
        &nonce,
    ))
}

/// Port of `PortHongguoCommentLadon` (`core/portapi_hongguo_sign.go:67`).
pub fn port_hongguo_comment_ladon(
    aid: String,
    timestamp: i64,
    prefix_hex: String,
) -> Result<String, String> {
    let prefix = go_hex_decode(prefix_hex.as_bytes());
    Ok(hongguo_comment_ladon(
        aid.as_bytes(),
        timestamp as u32,
        &prefix,
    ))
}
