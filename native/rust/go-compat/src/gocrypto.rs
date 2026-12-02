//! Go 标准库基础原语的手写纯 Rust 对齐层：hex / base64 / MD5 / AES-128-CBC / SM3 / uvarint。
//! 由 portapi-hongguo-sign-rs 单元下沉共享，供多个迁移单元复用。

/// Go hex.DecodeString：遇非法字符返回此前已解码的前缀（错误被包装层忽略）。
pub fn go_hex_decode(s: &[u8]) -> Vec<u8> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < s.len() {
        let (a, b) = match (val(s[i]), val(s[i + 1])) {
            (Some(a), Some(b)) => (a, b),
            _ => break,
        };
        out.push((a << 4) | b);
        i += 2;
    }
    out
}

/// Go hex.EncodeToString（小写）。
pub fn hex_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 2);
    for b in data {
        out.push(char::from_digit((b >> 4) as u32, 16).unwrap());
        out.push(char::from_digit((b & 0xf) as u32, 16).unwrap());
    }
    out
}

/// Go fmt.Sprintf("%X", hash)（大写 hex）。
pub fn hex_encode_upper(data: &[u8]) -> String {
    hex_encode(data).to_ascii_uppercase()
}

pub const B64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Go base64.StdEncoding.EncodeToString（带 padding）。
pub fn base64_std(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(B64_ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[(n >> 6) as usize & 63] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[n as usize & 63] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// MD5（RFC 1321），对齐 crypto/md5。
pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) =
        (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f2 = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f2.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

pub const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

pub fn xtime(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 != 0 { 0x1b } else { 0x00 }
}

/// AES-128 加密单个 16 字节块（原位改写）。
pub fn aes128_encrypt_block(round_keys: &[[u8; 16]; 11], block: &mut [u8; 16]) {
    // AddRoundKey(0)
    for i in 0..16 {
        block[i] ^= round_keys[0][i];
    }
    for (round, rk) in round_keys.iter().enumerate().skip(1) {
        // SubBytes
        for b in block.iter_mut() {
            *b = AES_SBOX[*b as usize];
        }
        // ShiftRows（行 r 左移 r；state 按列主序：block[col*4+row]）
        let mut t = [0u8; 16];
        for col in 0..4 {
            for row in 0..4 {
                t[col * 4 + row] = block[((col + row) % 4) * 4 + row];
            }
        }
        // MixColumns（最后一轮跳过）
        if round < 10 {
            for c in 0..4 {
                let a = [t[c * 4], t[c * 4 + 1], t[c * 4 + 2], t[c * 4 + 3]];
                let xor_all = a[0] ^ a[1] ^ a[2] ^ a[3];
                t[c * 4] = a[0] ^ xor_all ^ xtime(a[0] ^ a[1]);
                t[c * 4 + 1] = a[1] ^ xor_all ^ xtime(a[1] ^ a[2]);
                t[c * 4 + 2] = a[2] ^ xor_all ^ xtime(a[2] ^ a[3]);
                t[c * 4 + 3] = a[3] ^ xor_all ^ xtime(a[3] ^ a[0]);
            }
        }
        // AddRoundKey
        for i in 0..16 {
            t[i] ^= rk[i];
        }
        *block = t;
    }
}

/// AES-128-CBC 加密（对齐 crypto/aes CBC Encrypter，原位改写）。
pub fn aes128_cbc_encrypt(key: &[u8; 16], iv: &[u8; 16], data: &mut [u8]) {
    // 密钥扩展：11 组轮密钥
    let mut round_keys = [[0u8; 16]; 11];
    round_keys[0] = *key;
    let rcon = [0x01u8, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];
    let mut prev = *key;
    for r in 1..=10 {
        // temp = SubWord(RotWord(prev 末词)) ^ Rcon
        let mut temp = [prev[13], prev[14], prev[15], prev[12]];
        for b in temp.iter_mut() {
            *b = AES_SBOX[*b as usize];
        }
        temp[0] ^= rcon[r - 1];
        // 词递推：new_w0 = temp^w0；new_wk = new_w(k-1)^wk（链式异或）
        let mut w = [0u8; 16];
        for i in 0..4 {
            w[i] = temp[i] ^ prev[i];
        }
        for k in 1..4 {
            for i in 0..4 {
                w[k * 4 + i] = w[(k - 1) * 4 + i] ^ prev[k * 4 + i];
            }
        }
        round_keys[r] = w;
        prev = w;
    }
    let mut feedback = *iv;
    for block in data.as_chunks_mut::<16>().0 {
        let mut b: [u8; 16] = *block;
        for i in 0..16 {
            b[i] ^= feedback[i];
        }
        aes128_encrypt_block(&round_keys, &mut b);
        *block = b;
        feedback = b;
    }
}

/// AES 密钥扩展（128/192/256 位 → 11/13/15 组轮密钥）。
pub fn aes_expand_key(key: &[u8]) -> Vec<[u8; 16]> {
    let nk = key.len() / 4;
    let rounds = nk + 6;
    let total = 4 * (rounds + 1);
    let mut words = vec![[0u8; 4]; total];
    for (i, w) in words.iter_mut().enumerate().take(nk) {
        *w = [key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]];
    }
    let rcon = [
        0x01u8, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36, 0x6c,
    ];
    let mut rcon_i = 0;
    for i in nk..total {
        let mut temp = words[i - 1];
        if i % nk == 0 {
            temp.rotate_left(1);
            for b in temp.iter_mut() {
                *b = AES_SBOX[*b as usize];
            }
            temp[0] ^= rcon[rcon_i];
            rcon_i += 1;
        } else if nk > 6 && i % nk == 4 {
            for b in temp.iter_mut() {
                *b = AES_SBOX[*b as usize];
            }
        }
        for j in 0..4 {
            temp[j] ^= words[i - nk][j];
        }
        words[i] = temp;
    }
    words
        .chunks(4)
        .map(|c| {
            [
                c[0][0], c[0][1], c[0][2], c[0][3], c[1][0], c[1][1], c[1][2], c[1][3], c[2][0],
                c[2][1], c[2][2], c[2][3], c[3][0], c[3][1], c[3][2], c[3][3],
            ]
        })
        .collect()
}

/// AES 加密单个 16 字节块（原位改写；轮密钥组数决定 128/192/256）。
pub fn aes_encrypt_block(round_keys: &[[u8; 16]], block: &mut [u8; 16]) {
    let rounds = round_keys.len() - 1;
    for i in 0..16 {
        block[i] ^= round_keys[0][i];
    }
    for (round, rk) in round_keys.iter().enumerate().skip(1) {
        for b in block.iter_mut() {
            *b = AES_SBOX[*b as usize];
        }
        let mut t = [0u8; 16];
        for col in 0..4 {
            for row in 0..4 {
                t[col * 4 + row] = block[((col + row) % 4) * 4 + row];
            }
        }
        if round < rounds {
            for c in 0..4 {
                let a = [t[c * 4], t[c * 4 + 1], t[c * 4 + 2], t[c * 4 + 3]];
                let xor_all = a[0] ^ a[1] ^ a[2] ^ a[3];
                t[c * 4] = a[0] ^ xor_all ^ xtime(a[0] ^ a[1]);
                t[c * 4 + 1] = a[1] ^ xor_all ^ xtime(a[1] ^ a[2]);
                t[c * 4 + 2] = a[2] ^ xor_all ^ xtime(a[2] ^ a[3]);
                t[c * 4 + 3] = a[3] ^ xor_all ^ xtime(a[3] ^ a[0]);
            }
        }
        for i in 0..16 {
            t[i] ^= rk[i];
        }
        *block = t;
    }
}

/// AES 解密单个 16 字节块（通用轮密钥组数，128/192/256 均可；对齐 crypto/aes）。
pub fn aes_decrypt_block(round_keys: &[[u8; 16]], block: &mut [u8; 16]) {
    let inv_sbox = aes_inv_sbox();
    let last = round_keys.len() - 1;
    // AddRoundKey(last)
    for i in 0..16 {
        block[i] ^= round_keys[last][i];
    }
    for round in (1..last).rev() {
        // InvShiftRows（行 r 右移 r；state 按列主序：block[col*4+row]）
        let mut t = [0u8; 16];
        for col in 0..4 {
            for row in 0..4 {
                t[col * 4 + row] = block[((col + 4 - row) % 4) * 4 + row];
            }
        }
        // InvSubBytes
        for b in t.iter_mut() {
            *b = inv_sbox[*b as usize];
        }
        // AddRoundKey(round)
        for i in 0..16 {
            t[i] ^= round_keys[round][i];
        }
        // InvMixColumns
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
    // 末轮：InvShiftRows + InvSubBytes + AddRoundKey(0)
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

/// Go binary.AppendUvarint（LEB128 无符号）。
pub fn append_uvarint(mut out: Vec<u8>, mut value: u64) -> Vec<u8> {
    loop {
        let mut b = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            b |= 0x80;
        }
        out.push(b);
        if value == 0 {
            break;
        }
    }
    out
}

/// SM3（GB/T 32905-2016），对齐 hongguoSM3 实现。
pub fn sm3(input: &[u8]) -> [u8; 32] {
    let length = (input.len() as u64).wrapping_mul(8);
    let mut data = input.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&length.to_be_bytes());
    let mut state: [u32; 8] = [
        0x7380166f, 0x4914b2b9, 0x172442d7, 0xda8a0600, 0xa96f30bc, 0x163138aa, 0xe38dee4d,
        0xb0fb0e4e,
    ];
    for offset in (0..data.len()).step_by(64) {
        let mut words = [0u32; 68];
        for i in 0..16 {
            words[i] =
                u32::from_be_bytes(data[offset + i * 4..offset + i * 4 + 4].try_into().unwrap());
        }
        for i in 16..68 {
            let v = words[i - 16] ^ words[i - 9] ^ words[i - 3].rotate_left(15);
            words[i] = v
                ^ v.rotate_left(15)
                ^ v.rotate_left(23)
                ^ words[i - 13].rotate_left(7)
                ^ words[i - 6];
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
            state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7],
        );
        for i in 0..64 {
            let (t, ff, gg) = if i < 16 {
                (0x79cc4519u32, a ^ b ^ c, e ^ f ^ g)
            } else {
                (0x7a879d8a, (a & b) | (a & c) | (b & c), (e & f) | (!e & g))
            };
            let ss1 = (a
                .rotate_left(12)
                .wrapping_add(e)
                .wrapping_add(t.rotate_left(i as u32)))
            .rotate_left(7);
            let tt1 = ff
                .wrapping_add(d)
                .wrapping_add(ss1 ^ a.rotate_left(12))
                .wrapping_add(words[i] ^ words[i + 4]);
            let tt2 = gg.wrapping_add(h).wrapping_add(ss1).wrapping_add(words[i]);
            // Go: a, b, c, d = tt1, a, bits.RotateLeft32(b, 9), c
            let (na, nb, nc, nd) = (tt1, a, b.rotate_left(9), c);
            // Go: e, f, g, h = tt2^rotl(tt2,9)^rotl(tt2,17), e, rotl(f,19), g
            let (ne, nf, ng, nh) = (
                tt2 ^ tt2.rotate_left(9) ^ tt2.rotate_left(17),
                e,
                f.rotate_left(19),
                g,
            );
            a = na;
            b = nb;
            c = nc;
            d = nd;
            e = ne;
            f = nf;
            g = ng;
            h = nh;
        }
        for (i, value) in [a, b, c, d, e, f, g, h].iter().enumerate() {
            state[i] ^= *value;
        }
    }
    let mut result = [0u8; 32];
    for (i, value) in state.iter().enumerate() {
        result[i * 4..i * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }
    result
}

/// AES 逆 S 盒（由正向 S 盒求逆生成）。
pub fn aes_inv_sbox() -> [u8; 256] {
    let mut inv = [0u8; 256];
    for (i, &v) in AES_SBOX.iter().enumerate() {
        inv[v as usize] = i as u8;
    }
    inv
}

/// GF(2^8) 乘法（InvMixColumns 用）。
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0u8;
    while b > 0 {
        if b & 1 != 0 {
            out ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    out
}

/// AES-128 解密单个 16 字节块（FIPS-197 InvCipher，原位改写）。
pub fn aes128_decrypt_block(round_keys: &[[u8; 16]; 11], block: &mut [u8; 16]) {
    let inv_sbox = aes_inv_sbox();
    // AddRoundKey(10)
    for i in 0..16 {
        block[i] ^= round_keys[10][i];
    }
    for round in (1..=9).rev() {
        // InvShiftRows（行 r 右移 r；state 按列主序：block[col*4+row]）
        let mut t = [0u8; 16];
        for col in 0..4 {
            for row in 0..4 {
                t[col * 4 + row] = block[((col + 4 - row) % 4) * 4 + row];
            }
        }
        // InvSubBytes
        for b in t.iter_mut() {
            *b = inv_sbox[*b as usize];
        }
        // AddRoundKey(round)
        for i in 0..16 {
            t[i] ^= round_keys[round][i];
        }
        // InvMixColumns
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
    // 末轮：InvShiftRows + InvSubBytes + AddRoundKey(0)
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

/// AES-128-CBC 解密（对齐 crypto/aes CBC Decrypter，原位改写）。
pub fn aes128_cbc_decrypt(key: &[u8; 16], iv: &[u8; 16], data: &mut [u8]) {
    let mut round_keys = [[0u8; 16]; 11];
    let expanded = aes_expand_key(key);
    for (i, k) in expanded.iter().take(11).enumerate() {
        round_keys[i] = *k;
    }
    let mut feedback = *iv;
    for block in data.as_chunks_mut::<16>().0 {
        let cipher = *block; // 下一块反馈用原密文（本块即将被明文覆盖）
        let mut b: [u8; 16] = *block;
        aes128_decrypt_block(&round_keys, &mut b);
        for i in 0..16 {
            b[i] ^= feedback[i];
        }
        *block = b;
        feedback = cipher;
    }
}

// ---------- AES-GCM（crypto/cipher NewGCM.Open，96-bit nonce、空 AAD） ----------

/// GF(2^128) 乘法（GHASH 用，R = 0xE1 || 0^120）。
fn ghash_mul(x: &[u8; 16], y: &[u8; 16]) -> [u8; 16] {
    let mut z = [0u8; 16];
    let mut v = *y;
    for i in 0..128 {
        if (x[i / 8] >> (7 - (i % 8))) & 1 == 1 {
            for j in 0..16 {
                z[j] ^= v[j];
            }
        }
        let lsb = v[15] & 1;
        // v >>= 1
        for j in (1..16).rev() {
            v[j] = (v[j] >> 1) | (v[j - 1] << 7);
        }
        v[0] >>= 1;
        if lsb == 1 {
            v[0] ^= 0xE1;
        }
    }
    z
}

/// GHASH：逐块异或后乘 H；AAD 与密文各自补齐 16 字节，末尾追加
/// [len(A) u64 大端][len(C) u64 大端] 长度块（bit 长度）。
fn ghash(h: &[u8; 16], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut y = [0u8; 16];
    let step = |data: &[u8], y: &mut [u8; 16]| {
        let (full, tail) = data.as_chunks::<16>();
        for block in full {
            for j in 0..16 {
                y[j] ^= block[j];
            }
            *y = ghash_mul(y, h);
        }
        if !tail.is_empty() {
            let mut last = [0u8; 16];
            last[..tail.len()].copy_from_slice(tail);
            for j in 0..16 {
                y[j] ^= last[j];
            }
            *y = ghash_mul(y, h);
        }
    };
    step(aad, &mut y);
    step(ciphertext, &mut y);
    let mut lens = [0u8; 16];
    lens[..8].copy_from_slice(&((aad.len() as u64) * 8).to_be_bytes());
    lens[8..].copy_from_slice(&((ciphertext.len() as u64) * 8).to_be_bytes());
    for j in 0..16 {
        y[j] ^= lens[j];
    }
    ghash_mul(&y, h)
}

/// Go cipher.NewGCM(block).Open(nil, nonce, ciphertext+tag, aad)：
/// 96-bit nonce、任意 AAD；校验失败返回 Err（调用方固定报错文案）。
/// key 长度 16/24/32 均可（aes_expand_key 按长度派生轮数）。
pub fn gcm_open_aad(key: &[u8], nonce: &[u8], data: &[u8], aad: &[u8]) -> Result<Vec<u8>, ()> {
    if nonce.len() != 12 || data.len() < 16 {
        return Err(());
    }
    let expanded = aes_expand_key(key);
    let rk: Vec<[u8; 16]> = expanded.to_vec();
    let encrypt = |block: &[u8; 16]| -> [u8; 16] {
        let mut b = *block;
        aes_encrypt_block(&rk, &mut b);
        b
    };
    // H = AES(0^16)；J0 = nonce || 0x00000001
    let h = encrypt(&[0u8; 16]);
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    let (ciphertext, tag) = data.split_at(data.len() - 16);
    let expected = ghash(&h, aad, ciphertext);
    let mut tag_check = encrypt(&j0);
    for i in 0..16 {
        tag_check[i] ^= expected[i];
    }
    if tag_check.as_slice() != tag {
        return Err(());
    }
    // CTR 解密：计数器从 2 起（J0 计数 1 用于标签）；尾块按剩余长度异或
    let mut out = ciphertext.to_vec();
    let mut counter = u64::from_be_bytes([j0[8], j0[9], j0[10], j0[11], j0[12], j0[13], j0[14], j0[15]]) + 1;
    let (full, tail) = out.as_chunks_mut::<16>();
    for block in full {
        let mut ctr = [0u8; 16];
        ctr[..12].copy_from_slice(nonce);
        ctr[8..].copy_from_slice(&counter.to_be_bytes());
        let ks = encrypt(&ctr);
        for j in 0..16 {
            block[j] ^= ks[j];
        }
        counter = counter.wrapping_add(1);
    }
    if !tail.is_empty() {
        let mut ctr = [0u8; 16];
        ctr[..12].copy_from_slice(nonce);
        ctr[8..].copy_from_slice(&counter.to_be_bytes());
        let ks = encrypt(&ctr);
        for (j, b) in tail.iter_mut().enumerate() {
            *b ^= ks[j];
        }
    }
    Ok(out)
}

/// Go cipher.NewGCM(block).Open(nil, nonce, ciphertext+tag, nil)：
/// 96-bit nonce、空 AAD；校验失败返回 Err（调用方固定报错文案）。
/// key 长度 16/24/32 均可（aes_expand_key 按长度派生轮数）。
pub fn gcm_open(key: &[u8], nonce: &[u8], data: &[u8]) -> Result<Vec<u8>, ()> {
    gcm_open_aad(key, nonce, data, &[])
}

/// Go cipher.NewGCM(block).Seal(nil, nonce, plain, aad)：标准 GCM 封装，
/// 输出 = 密文 || tag（16 字节）。nonce 必须为 12 字节，key 16/24/32。
pub fn gcm_seal(key: &[u8], nonce: &[u8], plain: &[u8], aad: &[u8]) -> Result<Vec<u8>, ()> {
    if nonce.len() != 12 {
        return Err(());
    }
    let expanded = aes_expand_key(key);
    let rk: Vec<[u8; 16]> = expanded.to_vec();
    let encrypt = |block: &[u8; 16]| -> [u8; 16] {
        let mut b = *block;
        aes_encrypt_block(&rk, &mut b);
        b
    };
    // H = AES(0^16)；J0 = nonce || 0x00000001
    let h = encrypt(&[0u8; 16]);
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    // CTR 加密：计数器从 inc32(J0) 起（J0 的计数 1 留给标签）。
    let mut out = plain.to_vec();
    let mut counter = u64::from_be_bytes([j0[8], j0[9], j0[10], j0[11], j0[12], j0[13], j0[14], j0[15]]) + 1;
    let (full, tail) = out.as_chunks_mut::<16>();
    for block in full {
        let mut ctr = [0u8; 16];
        ctr[..12].copy_from_slice(nonce);
        ctr[8..].copy_from_slice(&counter.to_be_bytes());
        let ks = encrypt(&ctr);
        for j in 0..16 {
            block[j] ^= ks[j];
        }
        counter = counter.wrapping_add(1);
    }
    if !tail.is_empty() {
        let mut ctr = [0u8; 16];
        ctr[..12].copy_from_slice(nonce);
        ctr[8..].copy_from_slice(&counter.to_be_bytes());
        let ks = encrypt(&ctr);
        for (j, b) in tail.iter_mut().enumerate() {
            *b ^= ks[j];
        }
    }
    // tag = AES(J0) XOR GHASH(H, aad, ciphertext)
    let s = ghash(&h, aad, &out);
    let mut tag = encrypt(&j0);
    for i in 0..16 {
        tag[i] ^= s[i];
    }
    out.extend_from_slice(&tag);
    Ok(out)
}
