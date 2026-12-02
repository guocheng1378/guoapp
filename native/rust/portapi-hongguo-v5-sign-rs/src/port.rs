//! The Rust port of `core/portapi_hongguo_v5_sign.go`.
//!
//! 红果播放 V5 签名集群：X-Khronos / X-Helios / X-Medusa 全家族。
//! 随机性（process 状态、三组随机字节、Helios 前缀）由调用方以 hex 注入，
//! 本 crate 只做确定性计算；Sign 的成功路径内部用时间熵伪随机（不可录制）。
//! 逐行移植自 core/portapi_hongguo_v5_sign.go（包装层）与
//! provider_hongguo_playback_v5.go / provider_hongguo_playback_v5_sign.go（核心）。

#![forbid(unsafe_code)]

use go_compat::gocrypto::{append_uvarint, base64_std, go_hex_decode, hex_encode, hex_encode_upper, md5, sm3};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

/// hongguoPlaybackV5MagicHex：16 字节 magic。
const MAGIC_HEX: &str = "2d4b4fca49750d433fb5ae2c226dcc56";
/// hongguoPlaybackV5SignKeyHex：32 字节签名密钥。
const SIGN_KEY_HEX: &str = "b23c2a470a20d105dc3f8c4438f8272ed46d6c89ffdcdedd5108698d26e9489d";
/// hongguoPlaybackV5SboxHex：1024 字节，按 variant(ts&3) 切成 4 个 256 字节 S 盒。
const SBOX_HEX: &str = "53290fe9e51f316f90f74a7e034d367784ab49237cd0135cdc632c322fd3be0e2624a417ecd9151a7ff64f60730a87f9445ec6ada2f865d22b696c4188f24c0df37b75510b939f6bc2fe6883e68bc8c722181ba0bdb08c9871b50c9a16b46eea8eed20ba4b8a14e0fcf1468dbbef05a93e5a9d7dcf06898635c1fd99f5de287a80c594daaab19b6279fbd75070cb52eb2555c456e39e7839853874e2f0013ac0b64742d8ca10e4b79c955de8b843ce4ed464a6a72ed508091c92e7b3eedd1e1dd12afac321618fa3d65f9167c982f43d66a53c6a1997585b346dbf9672ff37cdbc073b2dae11453304df00815476b2a13fccdb30b957a8acafe127400248591238922563e36406d37a24100b7902a028044e218453c2a399199c9d13dc40c55ba67e502273850ebdc1a2e2188b8f2d9e3cb909b8c46a2a9f4a6dd93007eafa65b7b3a881aa908cc74f0ad76bbbb58617c37012ca05a469fd44e62eecf1e4272ce860c0ae5eadf99b20d8f0234174006f3f110d7657d01645d4eff8f71471cbfe1cb2f52648727bf3c9de55153e031b4d61757db63dbf7782eeafe9018a8891362fb14759ac32bab03b349aeb5a377c5156be4c8dfbe13a684bda39cf836697c894545fe0f2491acea9fc6252f4ff1e0fe72bd2df6e67a7f635e5bcc6d1a5dd951d89960887a18eb40c785cdb1f80ed42299333ab98cdd67f316cd54346585dccd759fb722789b08807cc0fda293f7e5e1819bb0353517020b31d3d00374952bea2c421e862040a9ec892a05b266b7a0d0cc316f483b81af39715657ffe32ad8de0c13077646035236ee5363e5f900e9a7cf850a81cd9960b6df73317226f99eaa6fff15cec34acb98246639b918ab2851466a7cdfc4ad1b52c2ae95a58d3734e47ddd5b7560193f644ef9c408b7dee39b4d6aabf4de761e3252d4c7ba3843187745d55e6a5db05d42b45caed43c0c5d0b64bfa9d94a4a9d8f2f0e1a108dcfd288fd2bc1fc7bd675412138169cb09249875ba3b68cfb11180afae104fc9789571c6dfce02413886796ae21e3c488cc21b9f423a066c2eabf98e2fdeeb5776e4f5d09a515ba58cbbab3e37b09fd4f6d9244df80512e84cd7956be301cf64f1429d58577cc241f3a2c655144f81aaf95a4e108da894b38970561ae9002619fbbac91fa922ed202bfc62cb08e0de2a7f3631435f8b47c8a3c563b4db4071ce74c46da6fa696a9e282d1e825d663b93bfd56c48dce1884bb10fccea063929f746443fd830a4232e53da21a1f2d1bdfebc3a02c10a1b8ad31d04fd616590d272ac737e98eb33af60528716bee78ec0ee8699031177277d9cff32542c67caf5f44591681335ae0e178f3409a7803db83892dde5b9b7f0c750e24aef077badd678a09b850b84ec1597e4963cb5e675df1c0d6fb618496ecd76c35c798325590c2fb27a5e";
/// hongguoPlaybackV5HashTable：96 轮类 SHA256 的 64 个轮常量（大端 u32）。
const HASH_TABLE_HEX: &str = "ebb64faf07aadcc2cf3187bfe01138ff6d0bfcff5a30a3beb41ad63834180eb8f233eb6fb1a584ccccc30dc747d1db51d55653de70a84fa157473c12f76f02882c077f0ada0dcad0fbb86f6cfdc4cf00688a020de676c6a68cd6338b1a3c8d0ecce8b06b6ad0ed0ba0522717dc71ac832285db71d5b4dda6736f86506560306c617ce2a6e423417e0a40e143544e403288dffb2a716c1ae04c467a8805b23bb3e1d0b866baa3dcb8ae3374d3c3381a501702f75bfe6da368f0b4cf484e0ffbb872aad10d26c53a3df2bce0f6b45575814a257fdd8c3182a2ab0b3b863d5dfb144f103634d37b52d7444eff16eb0a33d16ca86f6e00284ba708387cfa5fb37586";

/// 懒加载的 magic、签名密钥、S 盒与轮常量表。
#[allow(clippy::type_complexity)]
fn tables() -> &'static (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u32>) {
    static T: OnceLock<(Vec<u8>, Vec<u8>, Vec<u8>, Vec<u32>)> = OnceLock::new();
    T.get_or_init(|| { let raw = go_hex_decode(HASH_TABLE_HEX.as_bytes()); let table = raw.as_chunks::<4>().0.iter().map(|c| u32::from_be_bytes(*c)).collect(); (go_hex_decode(MAGIC_HEX.as_bytes()), go_hex_decode(SIGN_KEY_HEX.as_bytes()), go_hex_decode(SBOX_HEX.as_bytes()), table) })
}

/// hongguoV5Le32：u32 的小端字节序。
fn le32(value: u32) -> [u8; 4] { value.to_le_bytes() }
/// Go bits.RotateLeft32(x, k)：s = uint(k) & 31，即 k 的欧几里得模 32。
fn rotl32(x: u32, k: i64) -> u32 { x.rotate_left(k.rem_euclid(32) as u32) }
/// Go bits.RotateLeft64(x, k)：s = uint(k) & 63。
fn rotl64(x: u64, k: i64) -> u64 { x.rotate_left(k.rem_euclid(64) as u32) }
/// hongguoV5Xt：GF(2^8) 倍乘（xtime）。
fn xt(value: u8) -> u8 { (value << 1) ^ ((value >> 7) * 0x1b) }
/// hongguoCommentPad：16 字节 PKCS#7 风格 padding（len%16==0 也补 16）。
fn pad16(data: &[u8]) -> Vec<u8> { let mut out = data.to_vec(); let padding = 16 - data.len() % 16; out.extend(std::iter::repeat_n(padding as u8, padding)); out }

/// hongguoV5IV：奇偶混洗的 32 位折叠，用来挑选 _rticket。
fn v5_iv(query_hash: &[u8], body_md5: &[u8], ts: u32) -> u32 {
    let mut value: u32 = 0x20230928;
    for data in [query_hash, body_md5, &le32(ts)[..]] { for (index, &b) in data.iter().enumerate() { value = if index & 1 == 0 { (value >> 4) ^ value ^ (value << 6) ^ b as u32 } else { !((value >> 7) ^ value ^ (b as u32 | (value << 12))) }; } }
    value
}

/// hongguoV5Hash：自定义 96 轮类 SHA256，输出 20 字节（16 折叠 + 4 校验）。
fn v5_hash(query_hash: &[u8], body_md5: &[u8], ts: u32) -> Result<Vec<u8>, String> {
    if query_hash.len() != 32 || body_md5.len() != 16 { return Err("V5 hash requires a 32-byte query hash and a 16-byte body hash".into()); }
    if v5_iv(query_hash, body_md5, ts) & 15 != 12 { return Err("Unsupported V5 hash branch".into()); }
    const IV: u32 = 0x9d4a97c2;
    let count = IV.wrapping_add(ts) as i32;
    let rotate = -((count.wrapping_add(1) & 255) as i64);
    let table: Vec<u32> = tables().3.iter().map(|&v| rotl32(v, rotate)).collect();
    let shift = (count.wrapping_add(2) & 7) as u32;
    let padding: Vec<u8> = [0xfau32, 0x45, 0x61, 0xd7].iter().map(|&v| (((v | (v << 8)) >> shift) & 0xff) as u8).collect();
    let mut data = Vec::with_capacity(64);
    data.extend_from_slice(query_hash); data.extend_from_slice(body_md5); data.extend_from_slice(&le32(ts)); data.extend_from_slice(&padding); data.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1, 0xa0]);
    let mut words: Vec<u32> = data.as_chunks::<4>().0.iter().map(|c| u32::from_be_bytes(*c)).collect();
    for index in 0..112 {
        let (x, y) = (words[index + 1], words[index + 14]);
        words.push(words[index].wrapping_add(words[index + 9]).wrapping_add(x.rotate_left(14) ^ x.rotate_left(25) ^ (x >> 3)).wrapping_add(y.rotate_left(13) ^ y.rotate_left(15) ^ (y >> 10)));
    }
    let initial: Vec<u32> = [0x7aba4fc8u32, 0x67166507, 0x6403fa00, 0x340f512f, 984304912, 3005047866, 2874125293, 2152413264].iter().map(|&v| rotl32(v, -(count as i64))).collect();
    let mut state = initial.clone();
    for index in 0..96u32 {
        let choose = ((state[4] ^ state[0]) & state[1]) ^ state[4];
        let sigma1 = state[1].rotate_left(26) ^ state[1].rotate_left(21) ^ state[1].rotate_left(7);
        let mixed = words[((IV.wrapping_add(index)) as i32 & 127) as usize].wrapping_add(choose).wrapping_add(sigma1).wrapping_add(table[(IV.wrapping_add(index) as i32 & 63) as usize]).wrapping_add(state[6]);
        let sigma0 = state[3].rotate_left(30) ^ state[3].rotate_left(19) ^ state[3].rotate_left(10);
        let majority = (state[3] & state[5]) | ((state[3] | state[5]) & state[2]);
        let old = state[7];
        state.copy_within(0..7, 1); // Go: copy(state[1:], state[:7]) —— 右移一格（memmove 语义）
        state[7] = sigma0.wrapping_add(majority).wrapping_add(mixed);
        state[0] = old.wrapping_add(mixed);
    }
    let digest: Vec<u8> = state.iter().zip(initial.iter()).flat_map(|(&s, &v)| (s.wrapping_add(v)).to_be_bytes()).collect();
    let folded: Vec<u8> = (0..16).map(|k| digest[k] ^ digest[k + 16]).collect();
    let mut check: u32 = 0x20220420;
    for (index, &b) in folded.iter().take(12).enumerate() {
        let even = index & 1 == 0;
        let temp = if even { (check >> 3) ^ check } else { (check >> 5) ^ check };
        check = if even { (b as u32 ^ (check << 7)) ^ temp } else { !(b as u32 | (check << 11)) ^ temp }; // Go: ^x 是按位非
    }
    let mut final_value = (check | 4) ^ 0x1000000; final_value |= 0x20;
    Ok([folded, le32(final_value).to_vec()].concat())
}

/// hongguoV5Carrier：带 S 盒/行置换/列混淆变体的块加密。
fn v5_carrier(key: &[u8], iv: &[u8], source: &[u8], ts: u32) -> Result<Vec<u8>, String> {
    if key.len() != 16 || iv.len() != 16 || source.len() < 248 { return Err("V5 carrier requires 16-byte key/IV and at least 248 source bytes".into()); }
    let variant = (ts & 3) as usize;
    let sbox = &tables().2[variant * 256..(variant + 1) * 256];
    let rows_order = [[2usize, 0, 3, 1], [1, 3, 2, 0], [3, 2, 1, 0], [2, 3, 1, 0]][variant];
    let order = [
        [0usize, 9, 14, 15, 4, 13, 2, 7, 8, 1, 6, 3, 12, 5, 10, 11],
        [0, 9, 14, 11, 4, 13, 2, 3, 8, 1, 6, 15, 12, 5, 10, 7],
        [0, 9, 14, 3, 4, 13, 2, 15, 8, 1, 6, 11, 12, 5, 10, 7],
        [0, 9, 14, 15, 4, 13, 2, 3, 8, 1, 6, 11, 12, 5, 10, 7],
    ][variant];
    let initial = [0xbbb5de72u32, 0xd4638d5b, 0x92a5f73b, 0x89f8a1c9][variant];
    let initial_bytes = le32(initial);
    let mut expanded = [0u8; 48];
    for (index, cell) in expanded.iter_mut().enumerate().take(16) { *cell = initial_bytes[index & 3] ^ key[index]; }
    let mut rounds: u32 = 8;
    for index in 4..12 {
        let at = 4 * (index - 1);
        let (mut a, mut b, mut c, mut d) = (expanded[at], expanded[at + 1], expanded[at + 2], expanded[at + 3]);
        if index & 3 == 0 { // Go: next := byte((initial>>(rounds&24))^uint32(box[b])) & 255 —— 先算 next 再轮换
            let next = ((initial >> (rounds & 24)) ^ (sbox[b as usize] as u32)) as u8;
            b = sbox[c as usize]; c = sbox[d as usize]; d = sbox[a as usize]; a = next;
        }
        rounds += 2;
        expanded[at + 4] = a ^ expanded[at - 12]; expanded[at + 5] = b ^ expanded[at - 11]; expanded[at + 6] = c ^ expanded[at - 10]; expanded[at + 7] = d ^ expanded[at - 9];
    }
    let block = |value: &[u8; 16]| -> [u8; 16] {
        let mut rows: [[u8; 4]; 4] = std::array::from_fn(|k| value[k * 4..k * 4 + 4].try_into().unwrap_or([0; 4]));
        let add_con = |rows: &mut [[u8; 4]; 4], offset: usize| { for (k, cell) in rows.iter_mut().flatten().enumerate() { *cell ^= expanded[(offset + k / 4) * 4 + rows_order[k % 4]]; } }; // 轮常量加
        add_con(&mut rows, 0);
        for round in 1..=2usize {
            rows.iter_mut().flatten().for_each(|cell| *cell = sbox[*cell as usize]);
            let before = rows; // 行置换：reordered[i] = before[rowsOrder[i]]
            rows = std::array::from_fn(|k| before[rows_order[k]]);
            let flat: [u8; 16] = std::array::from_fn(|k| rows[k / 4][k % 4]);
            rows = std::array::from_fn(|k| std::array::from_fn(|j| flat[order[k * 4 + j]])); // 平铺后按 order 重排
            if round == 1 { // 列混淆：mixedRows[index][j] = rows[j][rowsOrder[index]]
                let old = rows;
                rows = std::array::from_fn(|index| std::array::from_fn(|j| old[j][rows_order[index]]));
                for index in 0..4 {
                    let mixed = rows[0][index] ^ rows[1][index] ^ rows[2][index] ^ rows[3][index];
                    let first = rows[0][index];
                    rows[0][index] ^= mixed ^ xt(rows[0][index] ^ rows[1][index]); rows[1][index] ^= mixed ^ xt(rows[1][index] ^ rows[2][index]);
                    rows[2][index] ^= mixed ^ xt(rows[2][index] ^ rows[3][index]); rows[3][index] ^= mixed ^ xt(rows[3][index] ^ first);
                }
            }
            add_con(&mut rows, round * 4);
        }
        std::array::from_fn(|k| rows[k / 4][k % 4] ^ expanded[(4 + k / 4) * 4 + k % 4])
    };
    // 位压缩：248 字节 source → 31 字节 plaintext（wire/compact 位表），plaintext[31]=1
    let wire = [6usize, 5, 3, 4, 2, 7, 1, 0];
    let compact = [1usize, 7, 3, 6, 2, 0, 4, 5];
    let mut plaintext = [0u8; 32];
    for k in 0..248 { plaintext[k / 8] |= ((source[k] >> wire[k % 8]) & 1) << compact[k % 8]; }
    plaintext[31] = 1;
    let mut input = [0u8; 16];
    input.iter_mut().zip(&plaintext[..16]).zip(iv).for_each(|((cell, &p), &v)| *cell = p ^ v);
    let first = block(&input);
    input.iter_mut().zip(&plaintext[16..]).zip(&first).for_each(|((cell, &p), &v)| *cell = p ^ v);
    let mut key_out = [0u8; 32];
    key_out[..16].copy_from_slice(&first); key_out[16..].copy_from_slice(&block(&input));
    // 输出：首字节 + source，再按位回写 keyOut（wire[j] 掩码位、compact[j] 取位）
    let mut out = Vec::with_capacity(source.len() + 1);
    out.push(key_out[31]); out.extend_from_slice(source);
    for k in 0..248 { let (i, j) = (k / 8, k % 8); out[1 + k] = (out[1 + k] & !(1 << wire[j])) | (((key_out[i] >> compact[j]) & 1) << wire[j]); }
    Ok(out)
}

/// hongguoV5Xmxor：字节级混洗加密。Go 对短输入 panic（data<3、key 不足），
/// Rust 侧返回 Err 对齐 panic（harness 先例：单元 20）。
fn v5_xmxor(data: &[u8], key: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 3 || key.len() < (((data.len() - 1) * 4) & 28) + 2 { return Err("xmxor: input too short (Go panics)".into()); }
    let mut encoded: Vec<u8> = data.iter().enumerate().map(|(index, &d)| { let at = (index * 4) & 28; let (d0, d1) = (key[at], key[at + 1]); let mut mixed = d.rotate_left(4).wrapping_add(d0); mixed = !mixed ^ d1; mixed = mixed.rotate_left(3).wrapping_add(d1) ^ d0; !mixed }).collect();
    let last_index = encoded.len() - 1; let last = encoded[last_index] ^ encoded[last_index - 1]; let first = encoded[0];
    encoded[0] = (!last).wrapping_add(first);
    encoded[1] = (encoded[0] ^ encoded[last_index] ^ 254).wrapping_add(encoded[1]);
    encoded[2] = encoded[2].wrapping_add(last.wrapping_sub(first) ^ encoded[1].rotate_left(3) ^ 2);
    for index in 0..encoded.len().saturating_sub(4) { let mixed = encoded[index + 2].rotate_left(3) ^ encoded[index + 1] ^ (index + 3) as u8; encoded[index + 3] = (!mixed).wrapping_add(encoded[index + 3]); }
    encoded[last_index] ^= encoded[last_index - 1];
    let sum: i64 = encoded[1..].iter().map(|&b| b as i64).sum();
    encoded[0] = (encoded[0] ^ encoded[1]).wrapping_add(sum as u8); // sum i64 累加后 as u8 截断
    Ok(encoded)
}

/// hongguoV5HeliosSig：license 646637794 的 Ladon 变体（prefix 由调用方注入）。
fn v5_helios_sig(ts: u32, prefix: &[u8]) -> String {
    let mut md5_input = prefix.to_vec(); md5_input.extend_from_slice(b"8662");
    let ascii = hex_encode(&md5(md5_input.as_slice())).into_bytes();
    let read_u64 = |at: usize| -> u64 { u64::from_le_bytes(ascii[at..at + 8].try_into().unwrap_or([0; 8])) };
    let mut left = read_u64(0); let mut right = read_u64(8);
    let mut queue: Vec<u64> = vec![read_u64(16), read_u64(24)];
    let mut keys = [0u64; 34];
    for (index, key) in keys.iter_mut().enumerate() {
        *key = left;
        let mixed = rotl64(right, -8).wrapping_add(left) ^ index as u64;
        queue.push(mixed); left = mixed ^ rotl64(left, 3); right = queue[0]; queue.remove(0);
    }
    let mut data = pad16(format!("{ts}-646637794-8662").as_bytes());
    for offset in (0..data.len()).step_by(16) {
        let mut a = u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap_or([0; 8]));
        let mut b = u64::from_le_bytes(data[offset + 8..offset + 16].try_into().unwrap_or([0; 8]));
        for &key in keys.iter() { b = key ^ a.wrapping_add(rotl64(b, -8)); a = b ^ rotl64(a, 3); }
        data[offset..offset + 8].copy_from_slice(&a.to_le_bytes()); data[offset + 8..offset + 16].copy_from_slice(&b.to_le_bytes());
    }
    base64_std(&[prefix, data.as_slice()].concat())
}

/// proto 字段值：int（varint）、string/[]byte（bytes 字段，线格式相同）。
enum ProtoValue { Int(i64), Bytes(Vec<u8>) }
fn i(v: i64) -> ProtoValue { ProtoValue::Int(v) }
fn s(v: &str) -> ProtoValue { ProtoValue::Bytes(v.as_bytes().to_vec()) }
fn b(v: &[u8]) -> ProtoValue { ProtoValue::Bytes(v.to_vec()) }

/// proto 字段速记：pf![tag => value, ...] 生成 (tag, ProtoValue) 列表。
macro_rules! pf { ($($t:expr => $v:expr),* $(,)?) => { vec![$(($t, $v)),*] }; }

/// hongguoV5Proto：最小 protobuf 编码器。
fn v5_proto(fields: &[(i64, ProtoValue)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    for (tag, value) in fields {
        let tag_wire = tag.wrapping_mul(8) as u64;
        match value {
            ProtoValue::Int(v) => { // Go: value >= 0 → uint64(value)*2；value < 0 → uint64(-value*2-1)
                let encoded = if *v >= 0 { (*v as u64).wrapping_mul(2) } else { v.wrapping_neg().wrapping_mul(2).wrapping_sub(1) as u64 };
                out = append_uvarint(out, tag_wire); out = append_uvarint(out, encoded);
            }
            ProtoValue::Bytes(bytes) => { if !bytes.is_empty() { out = append_uvarint(out, (tag_wire as i64).wrapping_add(2) as u64); out = append_uvarint(out, bytes.len() as u64); out.extend_from_slice(bytes); } }
        }
    }
    out
}

/// portV5ProtoValue：JSON 值 → proto 值。数字（整数）→ int；字符串 → bytes；
/// {"hex": "..."} → 原始字节（Go hex.DecodeString 前缀语义）；null → int 0。
fn proto_value(raw: &serde_json::Value) -> Option<ProtoValue> {
    match raw {
        serde_json::Value::Number(n) => n.as_i64().map(ProtoValue::Int),
        serde_json::Value::String(s) => Some(ProtoValue::Bytes(s.as_bytes().to_vec())),
        serde_json::Value::Null => Some(ProtoValue::Int(0)), // Go: json.Unmarshal(null, &int64) 是无操作 → 0
        serde_json::Value::Object(map) => match map.get("hex") {
            Some(serde_json::Value::String(s)) => Some(ProtoValue::Bytes(go_hex_decode(s.as_bytes()))),
            _ => None, // Go: hex 字段缺失/为 null → obj.Hex == "" → 判空失败 → 错误
        },
        _ => None, // Go: bool/浮点 → 类型错误 → 包装层返回空串
    }
}

/// hongguoV5MedusaSig：process 状态与三组随机字节由调用方注入。
/// Go 对空 queryHash/f13 或不足 4 字节的 rand1/rand2 panic → Rust 返回 Err。
#[allow(clippy::too_many_arguments, clippy::useless_vec)]
fn v5_medusa_sig(query_hash: &[u8], f13: &[u8], ts: u32, who: &HashMap<String, String>, process_nonce: &str, started: i64, rand1: &[u8], rand2: &[u8], rand3: &[u8]) -> Result<String, String> {
    if query_hash.is_empty() || f13.is_empty() || rand1.len() < 4 || rand2.len() < 4 { return Err("medusa: short input (Go panics)".into()); }
    let who_ref = |name: &str| who.get(name).map(String::as_str).unwrap_or("");
    let flags = [0u8; 8];
    let device_info = v5_proto(&pf![1 => i(1), 2 => i(2), 3 => s("8662"), 4 => b(who_ref("device_id").as_bytes()), 5 => b(process_nonce.as_bytes()), 6 => s("!noperm!"), 12 => s("Asia/Shanghai,8"), 13 => s("zh_CN"), 22 => b(who_ref("os_version").as_bytes()), 25 => i(started), 30 => b(who_ref("device_type").as_bytes()), 31 => b(who_ref("device_brand").as_bytes()), 32 => b(who_ref("device_type").as_bytes()), 34 => b(who_ref("device_brand").as_bytes())]);
    let env = v5_proto(&pf![6 => s("v04.10.03.04-bugfix"), 8 => b(who_ref("channel").as_bytes()), 12 => b(&device_info), 14 => b(who_ref("version_name").as_bytes())]);
    let nested = v5_proto(&pf![1 => i(1), 2 => i(1), 3 => i(1), 5 => i(1)]);
    let message = v5_proto(&pf![1 => b(&tables().0), 2 => i(5), 3 => i(u32::from_le_bytes(rand1[..4].try_into().unwrap_or([0; 4])) as i64), 4 => s("8662"), 5 => b(who_ref("device_id").as_bytes()), 6 => s("646637794"), 7 => b(who_ref("version_name").as_bytes()), 8 => s("v04.10.03-ml-android"), 9 => i(0x040a0300), 10 => b(&flags), 12 => i(ts as i64), 13 => b(f13), 14 => b(&query_hash[..query_hash.len().min(6)]), 15 => b(&nested), 17 => i(ts as i64), 20 => s("none"), 21 => i(377), 23 => b(&env), 24 => s("{\"cmr\":16777216,\"cmr2\":16777216,\"un_h\":11,\"vpn\":0,\"kd\":0,\"dyn\":\"\",\"do\":1,\"tk\":true}")]);
    let nonce = u32::from_le_bytes(rand2[..4].try_into().unwrap_or([0; 4]));
    let sign_key: &[u8] = &tables().1;
    let hash = sm3(&[sign_key, &le32(nonce)[..], sign_key].concat());
    let high = (nonce >> 16) & 255;
    let seed = le32(!(((high << 11) | (nonce >> 24)) ^ (high >> 5) ^ high)); // Go: seedValue := ^(((high << 11) | (nonce >> 24)) ^ (high >> 5) ^ high)
    let mut transformed = [flags.to_vec(), v5_xmxor(&message, &hash).unwrap_or_default()].concat();
    transformed.reverse();
    transformed.iter_mut().enumerate().for_each(|(index, cell)| *cell ^= seed[((!index) as u8 & 3) as usize]); // Go: seed[byte(^index)&3]
    let check = 0x18000001u32 | (((query_hash[0] as u32) & 63) << 14) | (((f13[0] as u32) & 63) << 8);
    let packed = [[0xcau8].as_slice(), rand3, &le32(check), &transformed, &[(nonce >> 16) as u8, (nonce >> 24) as u8]].concat();
    let encrypted = match v5_carrier(&md5(&sign_key[..16]), &md5(&sign_key[16..32]), &packed, ts) { Ok(out) => out, Err(_) => return Ok(String::new()) }; // carrier 失败 → Go 返回空串
    let mut prefix = [le32(5).as_slice(), &tables().0[..]].concat();
    let stamp = le32(ts);
    prefix.iter_mut().enumerate().for_each(|(index, cell)| *cell ^= stamp[index & 3]);
    let out = [prefix, vec![nonce as u8, (nonce >> 8) as u8, 0, 1], encrypted].concat();
    Ok(base64_std(&out))
}

/// Go url.QueryEscape：空格 → '+'，保留字母数字与 -_.~，其余 %XX 大写。
fn query_escape(s: &str) -> String { s.bytes().map(|c| match c { b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => c.to_string(), b' ' => "+".to_string(), c => format!("%{c:02X}") }).collect() }

fn hex_digit(c: u8) -> u8 { match c { b'0'..=b'9' => c - b'0', b'a'..=b'f' => c - b'a' + 10, _ => c - b'A' + 10 } }

/// Go url.QueryUnescape（query 模式）：'+' → 空格，%XX 解码；非法转义报错。
fn query_unescape(s: &str) -> Result<String, ()> {
    let mut out = Vec::with_capacity(s.len());
    let mut rest = s.as_bytes();
    while !rest.is_empty() {
        match rest[0] {
            b'+' => out.push(b' '),
            b'%' if rest.len() >= 3 && rest[1].is_ascii_hexdigit() && rest[2].is_ascii_hexdigit() => { out.push((hex_digit(rest[1]) << 4) | hex_digit(rest[2])); rest = &rest[2..]; }
            b'%' => return Err(()), // Go: % 后不足两位十六进制 → EscapeError
            c => out.push(c),
        }
        rest = &rest[1..];
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Go url.Values.Encode：键按字节序排序，值按序，k=v 用 & 连接；空列表键省略。
fn encode_values(values: &BTreeMap<String, Vec<String>>) -> String { values.iter().flat_map(|(k, list)| list.iter().map(|v| format!("{}={}", query_escape(k), query_escape(v)))).collect::<Vec<_>>().join("&") }

/// Go url.ParseQuery：按 & 切、首个 = 切键值、QueryUnescape；分号/非法转义
/// 整体报错（调用方 Get 返回空串）。
fn parse_query(query: &str) -> Result<HashMap<String, Vec<String>>, ()> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for part in query.split('&') {
        if part.contains(';') { return Err(()); }
        if part.is_empty() { continue; }
        let (raw_key, raw_value) = match part.find('=') { Some(k) => (&part[..k], &part[k + 1..]), None => (part, "") };
        map.entry(query_unescape(raw_key)?).or_default().push(query_unescape(raw_value)?);
    }
    Ok(map)
}

/// hongguoV5QueryValue：ParseQuery 后 Get（错误 → 空串）。
fn hongguo_v5_query_value(query: &str, name: &str) -> String { parse_query(query).ok().and_then(|v| v.get(name).and_then(|l| l.first().cloned())).unwrap_or_default() }

/// Sign 成功路径的伪随机字节：时间熵 xorshift（Go 侧为 crypto/rand）。
fn pseudo_random_bytes(count: usize) -> Vec<u8> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut state = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9E3779B97F4A7C15) | 1;
    (0..count).map(|_| { state ^= state << 13; state ^= state >> 7; state ^= state << 17; state as u8 }).collect()
}

/// Go encoding/json 的字符串转义（含 HTML 转义 < > & 与 U+2028/2029）。
fn go_json_string(s: &str) -> String {
    let mut out = String::from("\"");
    out.extend(s.chars().map(|c| match c {
        '"' => "\\\"".into(), '\\' => "\\\\".into(), '\n' => "\\n".into(), '\r' => "\\r".into(), '\t' => "\\t".into(),
        '<' => "\\u003c".into(), '>' => "\\u003e".into(), '&' => "\\u0026".into(), '\u{2028}' => "\\u2028".into(), '\u{2029}' => "\\u2029".into(),
        c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32),
        c => c.to_string(),
    }));
    out.push('"');
    out
}

/// hongguoV5Base64URL：标准 base64 后 + → -、/ → _、去尾部 =。
fn base64_url(data: &[u8]) -> String { base64_std(data).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string() }

/// Go json.Unmarshal 进 map[string][]string：null → nil map；null 元素 → ""。
fn json_values(value: serde_json::Value) -> Option<BTreeMap<String, Vec<String>>> {
    match value {
        serde_json::Value::Object(map) => map.into_iter().map(|(k, v)| match v {
            serde_json::Value::Array(items) => items.into_iter().map(|x| match x { serde_json::Value::String(s) => Some(s), serde_json::Value::Null => Some(String::new()), _ => None }).collect::<Option<Vec<_>>>().map(|list| (k, list)),
            serde_json::Value::Null => Some((k, Vec::new())),
            _ => None,
        }).collect(),
        serde_json::Value::Null => Some(BTreeMap::new()),
        _ => None,
    }
}

/// Port of `PortHongguoV5Iv` (`core/portapi_hongguo_v5_sign.go:22`).
pub fn port_hongguo_v5_iv(query_hash_hex: String, body_md5_hex: String, ts: i64) -> Result<String, String> { Ok(v5_iv(&go_hex_decode(query_hash_hex.as_bytes()), &go_hex_decode(body_md5_hex.as_bytes()), ts as u32).to_string()) }

/// Port of `PortHongguoV5Hash` (`core/portapi_hongguo_v5_sign.go:28`).
pub fn port_hongguo_v5_hash(query_hash_hex: String, body_md5_hex: String, ts: i64) -> Result<String, String> { Ok(hex_encode(&v5_hash(&go_hex_decode(query_hash_hex.as_bytes()), &go_hex_decode(body_md5_hex.as_bytes()), ts as u32)?)) }

/// Port of `PortHongguoV5Carrier` (`core/portapi_hongguo_v5_sign.go:37`).
pub fn port_hongguo_v5_carrier(key_hex: String, iv_hex: String, source_hex: String, ts: i64) -> Result<String, String> { Ok(hex_encode(&v5_carrier(&go_hex_decode(key_hex.as_bytes()), &go_hex_decode(iv_hex.as_bytes()), &go_hex_decode(source_hex.as_bytes()), ts as u32)?)) }

/// Port of `PortHongguoV5Xmxor` (`core/portapi_hongguo_v5_sign.go:47`).
pub fn port_hongguo_v5_xmxor(data_hex: String, key_hex: String) -> Result<String, String> { Ok(hex_encode(&v5_xmxor(&go_hex_decode(data_hex.as_bytes()), &go_hex_decode(key_hex.as_bytes()))?)) }

/// Port of `PortHongguoV5Helios` (`core/portapi_hongguo_v5_sign.go:52`).
pub fn port_hongguo_v5_helios(ts: i64, prefix_hex: String) -> Result<String, String> { Ok(v5_helios_sig(ts as u32, &go_hex_decode(prefix_hex.as_bytes()))) }

/// Port of `PortHongguoV5Proto` (`core/portapi_hongguo_v5_sign.go:59`).
pub fn port_hongguo_v5_proto(fields_json: String) -> Result<String, String> {
    let arr = match serde_json::from_str::<serde_json::Value>(&fields_json) { Ok(serde_json::Value::Array(arr)) => arr, _ => return Ok(String::new()) }; // Go: 解析失败 / null / 非数组 → 包装层返回空串
    let fields: Option<Vec<(i64, ProtoValue)>> = arr.into_iter().map(|pair| -> Option<(i64, ProtoValue)> {
        let items = match pair { serde_json::Value::Array(items) => items, _ => return None };
        if items.len() != 2 { return None; }
        let tag = match &items[0] { serde_json::Value::Number(n) => n.as_i64()?, serde_json::Value::Null => 0, _ => return None }; // Go: json.Unmarshal(pair[0], &tag) —— null 无操作保持 0，非整数报错
        Some((tag, proto_value(&items[1])?))
    }).collect();
    match fields { Some(fields) => Ok(hex_encode(&v5_proto(&fields))), None => Ok(String::new()) }
}

/// Port of `PortHongguoV5Medusa` (`core/portapi_hongguo_v5_sign.go:104`).
#[allow(clippy::too_many_arguments)]
pub fn port_hongguo_v5_medusa(query_hash_hex: String, f13_hex: String, ts: i64, who_json: String, process_nonce: String, started_json: String, rand1_hex: String, rand2_hex: String, rand3_hex: String) -> Result<String, String> {
    // Go: json.Unmarshal(whoJSON, &who) —— null → nil map 无操作；其他失败 → 空串
    let who = match serde_json::from_str::<serde_json::Value>(&who_json) {
        Ok(serde_json::Value::Object(map)) => map.into_iter().map(|(k, v)| match v { serde_json::Value::String(s) => Some((k, s)), serde_json::Value::Null => Some((k, String::new())), _ => None }).collect::<Option<HashMap<_, _>>>(), // Go: null 进 string → 零值（键保留）
        Ok(serde_json::Value::Null) => Some(HashMap::new()),
        _ => None,
    };
    // Go: json.Unmarshal(startedJSON, &started) —— null → 0；非整数报错
    let started = match serde_json::from_str::<serde_json::Value>(&started_json) { Ok(serde_json::Value::Number(n)) => n.as_i64(), Ok(serde_json::Value::Null) => Some(0), _ => None };
    match (who, started) {
        (Some(who), Some(started)) => v5_medusa_sig(&go_hex_decode(query_hash_hex.as_bytes()), &go_hex_decode(f13_hex.as_bytes()), ts as u32, &who, &process_nonce, started, &go_hex_decode(rand1_hex.as_bytes()), &go_hex_decode(rand2_hex.as_bytes()), &go_hex_decode(rand3_hex.as_bytes())),
        _ => Ok(String::new()),
    }
}

/// Port of `PortHongguoV5Sign` (`core/portapi_hongguo_v5_sign.go:124`).
pub fn port_hongguo_v5_sign(base: String, values_json: String, body_hex: String, has_body: bool, now_ms: i64) -> Result<String, String> {
    // Go: json.Unmarshal(valuesJSON, &values) —— null → nil map；失败 → 参数无效
    let values = match serde_json::from_str::<serde_json::Value>(&values_json).ok().and_then(json_values) { Some(values) => values, None => return Err("V5 签名参数无效".to_string()) };
    let ts = (now_ms / 1000) as u32;
    let body = if has_body { go_hex_decode(body_hex.as_bytes()) } else { Vec::new() }; // Go: hasBody := body != nil —— has_body=true 时即使空 hex 也是非 nil 空切片
    let body_md5: [u8; 16] = if has_body { md5(body.as_slice()) } else { [0u8; 16] };
    for offset in 0..1024i64 {
        let mut params = values.clone();
        params.insert("_rticket".to_string(), vec![now_ms.wrapping_add(offset).to_string()]); // Go: strconv.FormatInt(nowMs+int64(offset), 10) —— 溢出回绕
        let query = encode_values(&params);
        let query_hash = sm3(query.as_bytes());
        if v5_iv(&query_hash, &body_md5, ts) & 15 != 12 { continue; }
        let mut who: HashMap<String, String> = HashMap::new();
        for name in ["device_id", "version_name", "os_version", "device_type", "channel"] {
            let value = hongguo_v5_query_value(&query, name);
            if value.is_empty() { return Err(format!("播放签名缺少设备字段：{name}")); }
            who.insert(name.to_string(), value);
        }
        let brand = hongguo_v5_query_value(&query, "device_brand");
        who.insert("device_brand".to_string(), if brand.is_empty() { "HONOR".to_string() } else { brand });
        let f13 = v5_hash(&query_hash, &body_md5, ts)?;
        let mut headers: BTreeMap<String, String> = BTreeMap::new();
        headers.insert("X-Khronos".to_string(), (ts as u64).to_string());
        headers.insert("X-Helios".to_string(), v5_helios_sig(ts, &pseudo_random_bytes(4)));
        headers.insert("X-Medusa".to_string(), v5_medusa_sig(&query_hash, &f13, ts, &who, &base64_url(&pseudo_random_bytes(18)), now_ms, &pseudo_random_bytes(4), &pseudo_random_bytes(4), &pseudo_random_bytes(4)).unwrap_or_default());
        if has_body { headers.insert("X-SS-STUB".to_string(), hex_encode_upper(&body_md5)); headers.insert("Content-Type".to_string(), "application/json; charset=utf-8".to_string()); }
        let json_headers = headers.iter().map(|(k, v)| format!("{}:{}", go_json_string(k), go_json_string(v))).collect::<Vec<_>>().join(","); // Go: json.Marshal —— map 键按字节序输出
        return Ok(format!("{{\"url\":{},\"headers\":{{{}}}}}", go_json_string(&format!("{base}?{query}")), json_headers));
    }
    Err("无法在 1024 次 ticket 尝试内生成 V5 播放签名".to_string())
}
