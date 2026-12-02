//! 杂项小函数合并单元（第四批）的 Rust 移植：js_module.go 的模块 base64/AES
//! 主机原语与 fetchText 地址改写、provider/helpers.go 的 CSV/SourceFromDramaID/
//! SourceName/FriendlyError。语义坑：decodeModuleBase64 的补齐规则与 Go
//! StdEncoding 的 `==` 要求叠加（remainder 3 补单 `=` 仍可能报错）；jsAES
//! 恒补齐（len%16==0 时补 16 字节）；FriendlyError 关键词大小写敏感。

use go_compat::gob64::b64_decode_std;
use go_compat::gocrypto::{aes_decrypt_block, aes_encrypt_block, aes_expand_key, base64_std};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::url_parse;
use portapi_helpers_rs::port::redact_error_string;
use portapi_merge_rs::port::{provider_canonical, provider_source_name, provider_split_drama_id};

/// Go base64.StdEncoding.EncodeToString。
fn b64_encode(data: &[u8]) -> String {
    base64_std(data)
}

/// Go base64.StdEncoding.DecodeString：错误转 "illegal base64 data at input byte N"。
fn b64_decode_strict(text: &str) -> Result<Vec<u8>, String> {
    b64_decode_std(text.as_bytes()).map_err(|offset| format!("illegal base64 data at input byte {offset}"))
}

/// `func PortDecodeModuleBase64(text string) string`：模块侧 base64 宽容解码。
pub fn port_decode_module_base64(text: String) -> Result<String, String> {
    let mut t = text.trim().to_string();
    if t.is_empty() {
        // Go 返回 []byte{}，编码为空串。
        return Ok(String::new());
    }
    t = t.replace('-', "+").replace('_', "/");
    match t.len() % 4 {
        0 => {}
        2 => t.push_str("=="),
        3 => t.push('='),
        _ => return Ok("ERR:base64 长度无效".to_string()),
    }
    match b64_decode_strict(&t) {
        Ok(data) => Ok(b64_encode(&data)),
        Err(message) => Ok(format!("ERR:{message}")),
    }
}

/// Go crypto/aes NewCipher 的密钥长度校验：16/24/32 字节。
fn aes_block(key: &[u8]) -> Option<Vec<[u8; 16]>> {
    if !matches!(key.len(), 16 | 24 | 32) {
        return None;
    }
    Some(aes_expand_key(key))
}

/// `func PortJsAESCBCEncrypt(keyB64, ivB64, dataB64 string) string`。
pub fn port_js_aescbc_encrypt(key_b64: String, iv_b64: String, data_b64: String) -> Result<String, String> {
    let key = match b64_decode_strict(&key_b64) {
        Ok(k) => k,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    let iv = match b64_decode_strict(&iv_b64) {
        Ok(v) => v,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    let data = match b64_decode_strict(&data_b64) {
        Ok(d) => d,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    match js_aes_cbc_encrypt(&key, &iv, &data) {
        Some(out) => Ok(b64_encode(&out)),
        None => Ok("null".to_string()),
    }
}

/// Go jsAESCBCEncrypt：恒补齐（pad = 16 - len%16，len%16==0 时 pad=16），
/// 密钥长度非法或 IV 非 16 字节返回 nil。
fn js_aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let round_keys = aes_block(key)?;
    if iv.len() != 16 {
        return None;
    }
    let pad = 16 - data.len() % 16;
    let mut padded = data.to_vec();
    padded.resize(data.len() + pad, pad as u8);
    let mut prev = [0u8; 16];
    prev.copy_from_slice(iv);
    for block in padded.chunks_mut(16) {
        let mut buf = [0u8; 16];
        buf.copy_from_slice(block);
        for (b, p) in buf.iter_mut().zip(prev.iter()) {
            *b ^= p;
        }
        aes_encrypt_block(&round_keys, &mut buf);
        prev.copy_from_slice(&buf);
        block.copy_from_slice(&buf);
    }
    Some(padded)
}

/// `func PortJsAESCBCDecrypt(keyB64, ivB64, dataB64 string) string`。
pub fn port_js_aescbc_decrypt(key_b64: String, iv_b64: String, data_b64: String) -> Result<String, String> {
    let key = match b64_decode_strict(&key_b64) {
        Ok(k) => k,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    let iv = match b64_decode_strict(&iv_b64) {
        Ok(v) => v,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    let data = match b64_decode_strict(&data_b64) {
        Ok(d) => d,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    match js_aes_cbc_decrypt(&key, &iv, &data) {
        Some(out) => Ok(b64_encode(&out)),
        None => Ok("null".to_string()),
    }
}

/// Go jsAESCBCDecrypt：数据非空且块对齐才解；末字节作截断长度
///（pad>0 && pad<=16 && pad<=len 才收，否则原样返回）。
fn js_aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let round_keys = aes_block(key)?;
    if iv.len() != 16 || data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    let mut out = data.to_vec();
    let mut prev = [0u8; 16];
    prev.copy_from_slice(iv);
    for block in out.chunks_mut(16) {
        let mut buf = [0u8; 16];
        buf.copy_from_slice(block);
        let cipher_block = buf;
        aes_decrypt_block(&round_keys, &mut buf);
        for (b, p) in buf.iter_mut().zip(prev.iter()) {
            *b ^= p;
        }
        prev = cipher_block;
        block.copy_from_slice(&buf);
    }
    let pad = out[out.len() - 1] as usize;
    if pad > 0 && pad <= 16 && pad <= out.len() {
        out.truncate(out.len() - pad);
    }
    Some(out)
}

/// `func PortRewriteFetchTextURL(address, mirror string) string`：
/// 出参 JSON [地址, 是否改写]。
pub fn port_rewrite_fetch_text_url(address: String, mirror: String) -> Result<String, String> {
    let (url, ok) = rewrite_fetch_text_url(&address, &mirror);
    Ok(format!("[{},{}]", go_quote(&url), ok))
}

/// Go rewriteFetchTextURL：把 address 的 host 换成 mirror（保留
/// path/query/fragment）；mirror 只取 scheme+host。
fn rewrite_fetch_text_url(address: &str, mirror: &str) -> (String, bool) {
    let Ok(mut target) = url_parse(address) else {
        return (String::new(), false);
    };
    if target.scheme.is_empty() || target.host.is_empty() {
        return (String::new(), false);
    }
    let Ok(root) = url_parse(mirror) else {
        return (String::new(), false);
    };
    if root.host.is_empty() {
        return (String::new(), false);
    }
    let scheme = if root.scheme.is_empty() {
        target.scheme.clone()
    } else {
        root.scheme
    };
    target.scheme = scheme;
    target.host = root.host;
    (target.to_url_string(), true)
}

/// `func PortCSV(valuesJSON string) string`。
pub fn port_csv(values_json: String) -> Result<String, String> {
    let node = match parse(values_json.as_bytes()) {
        Ok(node) => node,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    let values = match decode_string_slice(&node) {
        Ok(values) => values,
        Err(message) => return Ok(format!("ERR:{message}")),
    };
    Ok(values.join(", "))
}

/// Go json.Unmarshal 到 []string：null → nil；元素错型报 ".i of type string"。
fn decode_string_slice(node: &Node) -> Result<Vec<String>, String> {
    match &node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => {
            let mut out = Vec::with_capacity(node.arr.len());
            for (index, item) in node.arr.iter().enumerate() {
                match &item.kind {
                    Kind::String => out.push(item.str_val.clone()),
                    other => {
                        return Err(format!(
                            "json: cannot unmarshal {} into .{index} of type string",
                            other.name()
                        ));
                    }
                }
            }
            Ok(out)
        }
        other => Err(format!(
            "json: cannot unmarshal {} into Go value of type []string",
            other.name()
        )),
    }
}

/// `func PortSourceFromDramaID(id string) string`。
pub fn port_source_from_drama_id(id: String) -> Result<String, String> {
    let (source, _, ok) = provider_split_drama_id(&id);
    Ok(if ok { source } else { String::new() })
}

/// `func PortSourceName(source string) string`。
pub fn port_source_name(source: String) -> Result<String, String> {
    Ok(provider_source_name(&source))
}

/// FriendlyError 的关键词表：顺序即匹配优先级，大小写敏感原文包含。
const FRIENDLY_ERROR_HINTS: &[(&str, &str)] = &[
    ("no such host", "域名无法解析，站点可能已更换地址或下线"),
    ("connection refused", "站点拒绝连接，服务可能已下线"),
    ("connection reset", "连接被站点重置，请稍后重试"),
    ("connection timed out", "连接超时，站点响应缓慢或不可达"),
    ("timeout awaiting response headers", "连接超时，站点响应缓慢或不可达"),
    ("context deadline exceeded", "连接超时，站点响应缓慢或不可达"),
    ("Client.Timeout", "连接超时，站点响应缓慢或不可达"),
    ("i/o timeout", "连接超时，站点响应缓慢或不可达"),
    ("network is unreachable", "网络不可达，请检查设备网络后重试"),
    ("no route to host", "网络不可达，请检查设备网络后重试"),
    ("tls:", "安全连接验证失败，站点证书异常"),
    ("x509:", "安全连接验证失败，站点证书异常"),
    ("EOF", "连接被中断，请稍后重试"),
    ("broken pipe", "连接被中断，请稍后重试"),
];

/// `func PortFriendlyError(errText string) string`：先脱敏再按关键词表翻译。
pub fn port_friendly_error(err_text: String) -> Result<String, String> {
    if err_text.is_empty() {
        return Ok(String::new());
    }
    let text = redact_error_string(&err_text);
    for (hint, friendly) in FRIENDLY_ERROR_HINTS {
        if text.contains(hint) {
            return Ok(friendly.to_string());
        }
    }
    Ok(text)
}

/// Go Canonical 供内部对齐（保留导入避免未用告警）。
#[allow(dead_code)]
fn canonical_of(source: &str) -> String {
    provider_canonical(source)
}
