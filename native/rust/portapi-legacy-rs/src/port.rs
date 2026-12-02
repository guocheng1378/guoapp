//! Port of `core/provider_legacy.go`：黄果 legacy API 加密集群。
//! 网络路径（fetchAPI/legacyRequest/legacyAPIError）依赖 Downloader 与
//! HTTP 栈，不在迁移范围；本单元覆盖全部纯函数：Tab 列表双形态解码、
//! hash 开关三级判定、详情响应 Drama 字段映射、PKCS7、AES-CBC 参数加密、
//! SHA-256 与三段派生解密。

use std::sync::OnceLock;

use go_compat::gocrypto::{aes_encrypt_block, aes_expand_key, base64_std};
use go_compat::gostruct::{Chapter, decode_string, err_elem, err_field, err_top, marshal_chapter};
use go_compat::json::{Kind, Node, go_float_json, go_quote, parse};
use regex::Regex;

// ---------- SHA-256（机械复制自 huangdou 单元） ----------

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

// ---------- base64（机械复制自 drpy 单元的 decodeQuantum 移植） ----------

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
/// Err 携带 CorruptInputError 的原始偏移；返回 (解码字节, 是否 trailing garbage)。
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

/// StdEncoding 严格解码：trailing garbage 同样报 CorruptInputError
/// （Go 的 DecodeString 对非流式输入不容忍尾部垃圾）。
fn std_b64_decode(s: &str) -> Result<Vec<u8>, usize> {
    let (data, trailing) = b64_decode(s)?;
    if trailing {
        return Err(s.len());
    }
    Ok(data)
}

// ---------- AES-CBC（机械复制自 drpy 单元） ----------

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

/// AES 解密单块：gocrypto 只有 128 位快速路径，24/32 字节密钥走通用逆轮。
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

/// Go cipher.NewCBCEncrypter：逐块异或前一密文块（首块用 IV）。
fn cbc_encrypt(round_keys: &[[u8; 16]], iv: &[u8], data: &[u8], out: &mut [u8]) {
    let mut prev: [u8; 16] = iv[..16].try_into().unwrap_or([0u8; 16]);
    for (chunk, out_chunk) in data.chunks(16).zip(out.chunks_mut(16)) {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = chunk[i] ^ prev[i];
        }
        aes_encrypt_block(round_keys, &mut block);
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

// ---------- PKCS7 ----------

fn pkcs7_pad(src: &[u8], block_size: usize) -> Vec<u8> {
    let pad = block_size - src.len() % block_size;
    let mut out = src.to_vec();
    out.resize(src.len() + pad, pad as u8);
    out
}

fn pkcs7_unpad(src: &[u8], block_size: i64) -> Result<Vec<u8>, String> {
    if src.is_empty() {
        return Err("invalid pkcs7 length".to_string());
    }
    if block_size == 0 {
        // Go：len(src)%0 触发运行时除零 panic（桥接层逐字对齐）
        return Err("runtime error: integer divide by zero".to_string());
    }
    if src.len() as i64 % block_size != 0 {
        return Err("invalid pkcs7 length".to_string());
    }
    let pad = src[src.len() - 1] as i64;
    if pad == 0 || pad > block_size || pad > src.len() as i64 {
        return Err("invalid pkcs7 padding".to_string());
    }
    for v in &src[src.len() - pad as usize..] {
        if (*v as i64) != pad {
            return Err("invalid pkcs7 padding bytes".to_string());
        }
    }
    Ok(src[..src.len() - pad as usize].to_vec())
}

// ---------- Tab 列表双形态解码 ----------

struct Tab {
    id: String,
    name: String,
}

fn marshal_tab(t: &Tab) -> String {
    format!(
        "{{\"ID\":{},\"Name\":{}}}",
        go_quote(&t.id),
        go_quote(&t.name)
    )
}

/// Tab 字段解码：键大小写不敏感匹配（Go encoding/json 方言），错误路径
/// 用 JSON 键原文（Go 实测 `.0.iD` 保留原写法）。
fn decode_tab_fields(node: &Node, prefix: &str) -> Result<Tab, String> {
    let mut t = Tab {
        id: String::new(),
        name: String::new(),
    };
    for (k, v) in &node.obj {
        if k.eq_ignore_ascii_case("ID") {
            t.id = decode_string(v, &format!("{prefix}.{k}"))?;
        } else if k.eq_ignore_ascii_case("Name") {
            t.name = decode_string(v, &format!("{prefix}.{k}"))?;
        }
    }
    Ok(t)
}

/// legacyTabList.UnmarshalJSON：`[...]` 数组形态或 `{"list":[...]}` 包裹形态。
/// 输出 json.Marshal([]Tab)（nil 切片 → "null"，空切片 → "[]"）。
fn port_tab_list_unmarshal(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let data = trimmed.as_bytes();
    if !data.is_empty() && data[0] == b'[' {
        // 数组形态：json.Unmarshal(raw, *[]Tab)
        let node = parse(data)?;
        let mut tabs: Vec<Tab> = Vec::new();
        let mut count = 0usize;
        if let Kind::Array = node.kind {
            count = node.arr.len();
            for (i, elem) in node.arr.iter().enumerate() {
                let prefix = format!(".{i}");
                match elem.kind {
                    Kind::Null => {}
                    Kind::Object => tabs.push(decode_tab_fields(elem, &prefix)?),
                    _ => return Err(err_elem(elem, &prefix, "core.Tab")),
                }
            }
        }
        let parts: Vec<String> = tabs.iter().map(marshal_tab).collect();
        let _ = count;
        return Ok(format!("[{}]", parts.join(",")));
    }
    // 包裹形态：json.Unmarshal(raw, &struct{ List []Tab })
    let node = parse(data)?;
    match node.kind {
        Kind::Null => Ok("null".to_string()),
        Kind::Object => {
            let mut list: Option<Vec<Tab>> = None;
            for (k, v) in &node.obj {
                if k.eq_ignore_ascii_case("list") {
                    match v.kind {
                        Kind::Null => list = None,
                        Kind::Array => {
                            let mut tabs = Vec::new();
                            for (i, elem) in v.arr.iter().enumerate() {
                                let prefix = format!(".{k}.{i}");
                                match elem.kind {
                                    Kind::Null => {}
                                    Kind::Object => tabs.push(decode_tab_fields(elem, &prefix)?),
                                    _ => return Err(err_elem(elem, &prefix, "core.Tab")),
                                }
                            }
                            list = Some(tabs);
                        }
                        _ => {
                            return Err(err_field(v, &format!(".{k}"), "[]core.Tab"));
                        }
                    }
                }
            }
            match list {
                None => Ok("null".to_string()),
                Some(tabs) => {
                    let parts: Vec<String> = tabs.iter().map(marshal_tab).collect();
                    Ok(format!("[{}]", parts.join(",")))
                }
            }
        }
        _ => Err(err_top(
            &node,
            "struct { List []core.Tab \"json:\\\"list\\\"\" }",
        )),
    }
}

// ---------- hash 开关三级判定 ----------

/// apiHashEnabled：空/null → false；bool 直取；字符串 trim+lower 后非
/// ""/false/0/null → true；其余（数字、对象等）→ true。
fn port_api_hash_enabled(raw: &str) -> bool {
    if raw.is_empty() || raw == "null" {
        return false;
    }
    let data = raw.as_bytes();
    if let Ok(node) = parse(data) {
        match node.kind {
            Kind::Bool => return node.bool_val,
            Kind::String => {
                let s = node.str_val.to_lowercase();
                let s = s.trim();
                return !s.is_empty() && s != "false" && s != "0" && s != "null";
            }
            _ => {}
        }
    }
    true
}

// ---------- Drama 字段映射 ----------

/// mapString：string（trim 非空才取）/bool/json.Number（字面量）三分支；
/// 其余类型跳过继续下一个键。
fn map_string(fields: &[(String, Node)], keys: &[&str]) -> String {
    for key in keys {
        if let Some((_, v)) = fields.iter().find(|(k, _)| k == key) {
            match v.kind {
                Kind::String => {
                    let text = v.str_val.trim();
                    if !text.is_empty() {
                        return text.to_string();
                    }
                }
                Kind::Bool => {
                    return if v.bool_val { "true" } else { "false" }.to_string();
                }
                Kind::Number => return v.lit.clone(),
                _ => {}
            }
        }
    }
    String::new()
}

/// fmt.Sprint(any) 语义（UseNumber 解码视图：数字是 json.Number）。
fn go_sprint(node: &Node) -> String {
    match node.kind {
        Kind::Null => "<nil>".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => node.lit.clone(),
        Kind::String => node.str_val.clone(),
        Kind::Array => {
            let items: Vec<String> = node.arr.iter().map(go_sprint).collect();
            format!("[{}]", items.join(" "))
        }
        Kind::Object => {
            // Go fmt 按 key 排序输出 map
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = go_sprint(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{k}:{v}"))
                .collect();
            format!("map[{}]", parts.join(" "))
        }
    }
}

/// mapStringSlice：string 按 , / ，、 切分；[]any 逐项 fmt.Sprint；
/// trim + 去重，空结果保持 nil（Marshal 时 omitempty）。
fn map_string_slice(fields: &[(String, Node)], keys: &[&str]) -> Option<Vec<String>> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for key in keys {
        let Some((_, v)) = fields.iter().find(|(k, _)| k == key) else {
            continue;
        };
        match v.kind {
            Kind::String => {
                for part in split_fields(&v.str_val) {
                    add_tag(&mut seen, &mut out, &part);
                }
            }
            Kind::Array => {
                for item in &v.arr {
                    add_tag(&mut seen, &mut out, &go_sprint(item));
                }
            }
            _ => {}
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

/// strings.FieldsFunc：按 , / ，、 切分，丢弃空段。
fn split_fields(s: &str) -> Vec<String> {
    s.split([',', '/', '，', '、'])
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

fn add_tag(seen: &mut Vec<String>, out: &mut Vec<String>, s: &str) {
    let s = s.trim();
    if !s.is_empty() && !seen.iter().any(|x| x == s) {
        seen.push(s.to_string());
        out.push(s.to_string());
    }
}

/// Go: ui_tasks.go releaseStatusFromRemark（机械复制自 dongpiandi 单元）。
fn release_status_from_remark(remark: &str) -> String {
    if remark.contains("未完结") || remark.contains("更新至") || remark.contains("连载") {
        return "ongoing".to_string();
    }
    if finished_episode_remark().is_match(remark) || remark.contains("完结") {
        return "finished".to_string();
    }
    "unknown".to_string()
}

fn finished_episode_remark() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:全(?-u:\s)*(?-u:\d)+(?-u:\s)*集|(?-u:\d)+(?-u:\s)*集全|已完结|大结局)")
            .expect("valid regex")
    })
}

/// any 字段的 Marshal 输出（UseNumber 视图）：数字输出原始字面量
/// （json.Number 直写）、对象键排序去重、HTML 转义。
fn marshal_any_lit(node: &Node) -> String {
    match node.kind {
        Kind::Null => "null".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => node.lit.clone(),
        Kind::String => go_quote(&node.str_val),
        Kind::Array => {
            let items: Vec<String> = node.arr.iter().map(marshal_any_lit).collect();
            format!("[{}]", items.join(","))
        }
        Kind::Object => {
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = marshal_any_lit(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{}:{}", go_quote(&k), v))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

/// Drama 中由 mapString/any 赋值的字段集合（remark/score/area/year 未赋值）。
struct DramaFields {
    id: String,
    desc: String,
    intro: String,
    any_fields: Vec<(&'static str, Option<Node>)>,
    category_name: String,
    heat: String,
    views: String,
    online_date: String,
    tags: Option<Vec<String>>,
    release_status: String,
}

/// detailResponse 的 Marshal：内嵌 Drama 字段声明序（title/name 被外层
/// 同名字段遮蔽，只输出一份），any 字段恒输出（无 omitempty）。
fn marshal_detail(
    vip: Option<bool>,
    drama: &DramaFields,
    title: &str,
    name: &str,
    chapters: &[Chapter],
    chapters_nil: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(v) = vip {
        parts.push(format!("\"vip\":{v}"));
    }
    parts.push(format!("\"id\":{}", go_quote(&drama.id)));
    // source/sourceId 未赋值，omitempty 跳过
    // Drama 的 title/name 被外层遮蔽，跳过
    parts.push(format!("\"desc\":{}", go_quote(&drama.desc)));
    parts.push(format!("\"intro\":{}", go_quote(&drama.intro)));
    for (fname, node) in &drama.any_fields {
        let rendered = node
            .as_ref()
            .map(marshal_any_lit)
            .unwrap_or_else(|| "null".to_string());
        parts.push(format!("\"{fname}\":{rendered}"));
    }
    parts.push("\"channelName\":\"\"".to_string());
    parts.push("\"category\":\"\"".to_string());
    parts.push(format!(
        "\"categoryName\":{}",
        go_quote(&drama.category_name)
    ));
    parts.push("\"category_name\":\"\"".to_string());
    parts.push("\"typeName\":\"\"".to_string());
    parts.push("\"type_name\":\"\"".to_string());
    parts.push("\"sortName\":\"\"".to_string());
    parts.push("\"sort_name\":\"\"".to_string());
    // remark/score/area/year 未赋值，omitempty 跳过
    if !drama.views.is_empty() {
        parts.push(format!("\"views\":{}", go_quote(&drama.views)));
    }
    if !drama.heat.is_empty() {
        parts.push(format!("\"heat\":{}", go_quote(&drama.heat)));
    }
    if !drama.online_date.is_empty() {
        parts.push(format!("\"onlineDate\":{}", go_quote(&drama.online_date)));
    }
    if let Some(tags) = &drama.tags
        && !tags.is_empty()
    {
        let items: Vec<String> = tags.iter().map(|t| go_quote(t)).collect();
        parts.push(format!("\"tags\":[{}]", items.join(",")));
    }
    if !drama.release_status.is_empty() {
        parts.push(format!(
            "\"releaseStatus\":{}",
            go_quote(&drama.release_status)
        ));
    }
    // contentKind/sortMetadata 未赋值，omitempty 跳过
    parts.push(format!("\"title\":{}", go_quote(title)));
    parts.push(format!("\"name\":{}", go_quote(name)));
    if chapters_nil {
        parts.push("\"chapters\":null".to_string());
    } else {
        let items: Vec<String> = chapters.iter().map(marshal_chapter).collect();
        parts.push(format!("\"chapters\":[{}]", items.join(",")));
    }
    format!("{{{}}}", parts.join(","))
}

/// detailResponse.UnmarshalJSON：core 结构体先解（title/name/chapters），
/// 再用 UseNumber 的 map 构建 Drama 字段映射。
fn port_detail_unmarshal(body: &str) -> Result<String, String> {
    let data = body.as_bytes();
    let node = parse(data)?;

    // core 结构体解码（匿名结构体，错误路径以 "." 开头）
    let mut core_title = String::new();
    let mut core_name = String::new();
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut chapters_nil = true;
    match node.kind {
        Kind::Null => {}
        Kind::Object => {
            for (k, v) in &node.obj {
                if k.eq_ignore_ascii_case("title") {
                    core_title = decode_string(v, &format!(".{k}"))?;
                } else if k.eq_ignore_ascii_case("name") {
                    core_name = decode_string(v, &format!(".{k}"))?;
                } else if k.eq_ignore_ascii_case("chapters") {
                    match v.kind {
                        Kind::Null => {}
                        Kind::Array => {
                            chapters_nil = false;
                            for (i, elem) in v.arr.iter().enumerate() {
                                let prefix = format!(".{k}.{i}");
                                match elem.kind {
                                    Kind::Null => chapters.push(Chapter::default()),
                                    Kind::Object => {
                                        chapters.push(decode_chapter_ci(elem, data, &prefix)?)
                                    }
                                    _ => return Err(err_elem(elem, &prefix, "provider.Chapter")),
                                }
                            }
                        }
                        _ => return Err(err_field(v, &format!(".{k}"), "[]provider.Chapter")),
                    }
                }
            }
        }
        _ => {
            return Err(err_top(
                &node,
                "struct { Title string \"json:\\\"title\\\"\"; Name string \"json:\\\"name\\\"\"; Chapters []provider.Chapter \"json:\\\"chapters\\\"\" }",
            ));
        }
    }

    // fields map：顶层键去重（后值覆盖）
    let mut fields: Vec<(String, Node)> = Vec::new();
    if let Kind::Object = node.kind {
        for (k, v) in &node.obj {
            if let Some(existing) = fields.iter_mut().find(|(ek, _)| ek == k) {
                existing.1 = v.clone();
            } else {
                fields.push((k.clone(), v.clone()));
            }
        }
    }

    // Drama 字段映射（与 Go 结构体字面量逐字段对应）
    let any_field = |key: &str| -> Option<Node> {
        fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let remark = map_string(&fields, &["remark"]);
    let mut release_status = map_string(&fields, &["releaseStatus", "release_status"]);
    if release_status.is_empty() {
        release_status = release_status_from_remark(&remark);
    }
    let vip = match fields.iter().find(|(k, _)| k == "vip") {
        Some((_, v)) if v.kind == Kind::Bool => Some(v.bool_val),
        _ => None,
    };
    let drama = DramaFields {
        id: map_string(&fields, &["id"]),
        desc: map_string(&fields, &["desc", "description", "summary"]),
        intro: map_string(&fields, &["intro"]),
        any_fields: vec![
            ("cover", any_field("cover")),
            ("coverUrl", any_field("coverUrl")),
            ("cover_url", any_field("cover_url")),
            ("image", any_field("image")),
            ("imageUrl", any_field("imageUrl")),
            ("image_url", any_field("image_url")),
            ("img", any_field("img")),
            ("pic", any_field("pic")),
            ("picture", any_field("picture")),
            ("poster", any_field("poster")),
            ("thumb", any_field("thumb")),
            ("thumbnail", any_field("thumbnail")),
            ("totalEpisode", any_field("totalEpisode")),
            ("total_episode", any_field("total_episode")),
            ("chapterCount", any_field("chapterCount")),
            ("chapter_count", any_field("chapter_count")),
            ("episodeCount", any_field("episodeCount")),
            ("episode_count", any_field("episode_count")),
            ("total", any_field("total")),
            ("episodes", any_field("episodes")),
            // duration 未赋值，恒 null
            ("duration", None),
        ],
        category_name: map_string(
            &fields,
            &[
                "categoryName",
                "category_name",
                "typeName",
                "type_name",
                "sortName",
                "sort_name",
                "category",
            ],
        ),
        heat: map_string(&fields, &["heat"]),
        views: map_string(&fields, &["views", "play_count"]),
        online_date: map_string(&fields, &["onlineDate", "online_date", "issue_date"]),
        tags: map_string_slice(&fields, &["tags"]),
        release_status,
    };

    Ok(marshal_detail(
        vip,
        &drama,
        &core_title,
        &core_name,
        &chapters,
        chapters_nil,
    ))
}

// ---------- AES 参数加密 / 三段派生解密 ----------

/// Chapter 字段解码（Go encoding/json 键大小写不敏感方言）：与 go-compat
/// decode_chapter 相同，但键匹配不区分大小写，错误路径用 JSON 键原文
/// （Go 实测 `.chapters.0.ID` 保留原写法）。
fn decode_chapter_ci(node: &Node, data: &[u8], prefix: &str) -> Result<Chapter, String> {
    let mut c = Chapter::default();
    match node.kind {
        Kind::Null => Ok(c),
        Kind::Object => {
            for (k, v) in &node.obj {
                let key = k.as_str();
                if key.eq_ignore_ascii_case("vip") {
                    c.vip = go_compat::gostruct::decode_bool(v, &format!("{prefix}.{k}"))?;
                } else if key.eq_ignore_ascii_case("id") {
                    c.id = decode_string(v, &format!("{prefix}.{k}"))?;
                } else if key.eq_ignore_ascii_case("source") {
                    c.source = decode_string(v, &format!("{prefix}.{k}"))?;
                } else if key.eq_ignore_ascii_case("title") {
                    c.title = decode_string(v, &format!("{prefix}.{k}"))?;
                } else if key.eq_ignore_ascii_case("videoUrl") {
                    c.video_url = decode_string(v, &format!("{prefix}.{k}"))?;
                } else if key.eq_ignore_ascii_case("currentEpisode") {
                    // json.RawMessage：接受任何合法 JSON（含 null）；保留原文字节
                    c.current_episode = Some(v.clone());
                    c.current_episode_raw = go_compat::json::compact_raw(&data[v.start..v.end]);
                } else if key.eq_ignore_ascii_case("mediaSize") {
                    c.media_size =
                        go_compat::gostruct::decode_int(v, &format!("{prefix}.{k}"), "int64")?;
                } else if key.eq_ignore_ascii_case("pageUrl") {
                    c.page_url = decode_string(v, &format!("{prefix}.{k}"))?;
                } else if key.eq_ignore_ascii_case("referer") {
                    c.referer = decode_string(v, &format!("{prefix}.{k}"))?;
                } else if key.eq_ignore_ascii_case("vertical") {
                    c.vertical = match v.kind {
                        Kind::Null => None,
                        Kind::Bool => Some(v.bool_val),
                        _ => return Err(err_field(v, &format!("{prefix}.{k}"), "bool")),
                    };
                }
            }
            Ok(c)
        }
        _ => Err(err_top(node, "provider.Chapter")),
    }
}

/// json.Marshal(any)（标准解码视图：数字经 float64 往返、对象键排序）。
/// 独立副本以区分 UseNumber 的字面量视图（marshal_any_lit）。
fn marshal_any_std(node: &Node) -> String {
    match node.kind {
        Kind::Null => "null".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => go_float_json(node.num).unwrap_or_else(|| "0".to_string()),
        Kind::String => go_quote(&node.str_val),
        Kind::Array => {
            let items: Vec<String> = node.arr.iter().map(marshal_any_std).collect();
            format!("[{}]", items.join(","))
        }
        Kind::Object => {
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = marshal_any_std(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{}:{}", go_quote(&k), v))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

/// encryptParam：json.Marshal(obj) → PKCS7 → AES-CBC → base64。
/// key 长度非法报错（原函数顺序），iv 长度非法 panic（桥接层逐字对齐）。
/// Err 携带 (文案, 是否 panic)：panic 级错误直接透传给桥接层。
fn port_encrypt_param(obj: &str, key: &[u8], iv: &[u8]) -> Result<String, (String, bool)> {
    let node = parse(obj.as_bytes()).map_err(|e| (e, false))?;
    let plain = marshal_any_std(&node);
    if key.len() != 16 && key.len() != 24 && key.len() != 32 {
        return Err((format!("crypto/aes: invalid key size {}", key.len()), false));
    }
    if iv.len() != 16 {
        return Err((
            "cipher.NewCBCEncrypter: IV length must equal block size".to_string(),
            true,
        ));
    }
    let round_keys = aes_expand_key(key);
    let padded = pkcs7_pad(plain.as_bytes(), 16);
    let mut out = vec![0u8; padded.len()];
    cbc_encrypt(&round_keys, iv, &padded, &mut out);
    Ok(base64_std(&out))
}

/// decryptResponse：base64 → 前 12 字节为 i → r=interfaceKey+i →
/// s=sha256(r)[8:24] → c=s+r[:l]、a=r[l:]+s → d=sha256(c)、f=sha256(a) →
/// key m=d[:8]+f[8:24]+d[24:]、iv p=f[:4]+d[12:20]+f[28:] → AES-256-CBC
/// 解密 → PKCS7 去填充。
fn port_decrypt_response(data_str: &str, interface_key: &[u8]) -> Result<Vec<u8>, String> {
    let trimmed = data_str.trim();
    let (o, _) = b64_decode(trimmed)
        .map_err(|offset| format!("illegal base64 data at input byte {offset}"))?;
    if o.len() < 12 {
        return Err("encrypted payload too short".to_string());
    }
    let i = &o[..12];
    let mut r = interface_key.to_vec();
    r.extend_from_slice(i);
    let l = r.len() >> 1;
    let s = &sha256(&r)[8..24];
    let mut c = s.to_vec();
    c.extend_from_slice(&r[..l]);
    let mut a = r[l..].to_vec();
    a.extend_from_slice(s);
    let d = sha256(&c);
    let f = sha256(&a);
    let mut m = d[..8].to_vec();
    m.extend_from_slice(&f[8..24]);
    m.extend_from_slice(&d[24..]);
    let mut p = f[..4].to_vec();
    p.extend_from_slice(&d[12..20]);
    p.extend_from_slice(&f[28..]);
    let g = &o[12..];
    if g.len() % 16 != 0 {
        return Err("ciphertext is not block aligned".to_string());
    }
    let round_keys = aes_expand_key(&m);
    let mut plain = vec![0u8; g.len()];
    cbc_decrypt(&round_keys, &p, g, &mut plain);
    pkcs7_unpad(&plain, 16)
}

// ---------- 导出入口 ----------

/// Port of `PortLegacyTabListUnmarshal`：成功输出 json.Marshal([]Tab)，
/// 错误输出 "ERR:" 前缀文案。
pub fn port_legacy_tab_list_unmarshal(raw: String) -> Result<String, String> {
    match port_tab_list_unmarshal(&raw) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

/// Port of `PortLegacyAPIHashEnabled`。
pub fn port_legacy_api_hash_enabled(raw: String) -> Result<bool, String> {
    Ok(port_api_hash_enabled(&raw))
}

/// Port of `PortLegacyDetailUnmarshal`：错误输出 "ERR:" 前缀文案。
pub fn port_legacy_detail_unmarshal(body: String) -> Result<String, String> {
    match port_detail_unmarshal(&body) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

/// Port of `PortLegacyPkcs7Pad`：入参/出参 base64；blockSize 非法时以
/// Go 侧一致的文案 panic（Err 透传给桥接层）。
pub fn port_legacy_pkcs7_pad(src_b64: String, block_size: i64) -> Result<String, String> {
    let src = match std_b64_decode(&src_b64) {
        Ok(s) => s,
        Err(offset) => return Ok(format!("ERR:illegal base64 data at input byte {offset}")),
    };
    if block_size == 0 {
        return Err("runtime error: integer divide by zero".to_string());
    }
    if block_size < 0 {
        return Err("bytes.Repeat: negative count".to_string());
    }
    if block_size > 4096 {
        return Err("pkcs7Pad: blockSize too large".to_string());
    }
    Ok(base64_std(&pkcs7_pad(&src, block_size as usize)))
}

/// Port of `PortLegacyPkcs7Unpad`：入参/出参 base64；blockSize 为 0 时
/// Go 触发运行时除零 panic（桥接层逐字对齐），其余错误输出 "ERR:" 文案。
pub fn port_legacy_pkcs7_unpad(src_b64: String, block_size: i64) -> Result<String, String> {
    let src = match std_b64_decode(&src_b64) {
        Ok(s) => s,
        Err(offset) => return Ok(format!("ERR:illegal base64 data at input byte {offset}")),
    };
    if !src.is_empty() && block_size == 0 {
        return Err("runtime error: integer divide by zero".to_string());
    }
    match pkcs7_unpad(&src, block_size) {
        Ok(out) => Ok(base64_std(&out)),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

/// Port of `PortLegacyEncryptParam`：obj 为 JSON 文本，key/iv 为原始字节；
/// iv 长度非法 panic（桥接层逐字对齐），其余错误输出 "ERR:" 文案。
pub fn port_legacy_encrypt_param(obj: String, key: String, iv: String) -> Result<String, String> {
    match port_encrypt_param(&obj, key.as_bytes(), iv.as_bytes()) {
        Ok(s) => Ok(s),
        Err((msg, panic_level)) => {
            if panic_level {
                Err(msg)
            } else {
                Ok(format!("ERR:{msg}"))
            }
        }
    }
}

/// Port of `PortLegacySHA256`：输出 base64。
pub fn port_legacy_sha256(data: String) -> Result<String, String> {
    Ok(base64_std(&sha256(data.as_bytes())))
}

/// Port of `PortLegacyDecryptResponse`：interfaceKey 为原始字节，输出 base64。
pub fn port_legacy_decrypt_response(
    data_str: String,
    interface_key: String,
) -> Result<String, String> {
    match port_decrypt_response(&data_str, interface_key.as_bytes()) {
        Ok(out) => Ok(base64_std(&out)),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}
