//! Rust port of `core/app_stream.go` 清单改写与缓存集群：
//! nativeAsset / nativeRewrite（app_stream.go）与
//! nativeManifestValidator / nativeManifestVOD / nativeCachedManifest /
//! nativeStoreManifest（app_stream_manifest_cache.go）。
//!
//! 桥接口径：会话快照 DTO（token/origin/key/assets）进、改写结果与资产表出；
//! 清单缓存状态平铺为 manifests/bytes/seq。解码错误按 Go 1.27 encoding/json
//! 文案逐字对齐（首错返回、null 零值、[]byte base64、int 字面量校验）；
//! 业务错误走 Ok("ERR:...")（Err 被桥接转 panic，第 60/65/73 单元先例）。

#![forbid(unsafe_code)]

use go_compat::gohttp::{decode_http_header, header_get};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{resolve_reference, url_parse};
use portapi_helpers_rs::port::port_http_media_url;
use portapi_stream_rs::port::port_native_prune_ad_segments;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

// ---------- 缓存常量（自 core/app_stream_manifest_cache.go 复制） ----------

/// 单会话最多缓存的清单份数。
const MANIFEST_CACHE_ENTRIES: usize = 24;
/// 单份清单的缓存上限。
const MANIFEST_CACHE_ENTRY_MAX: usize = 256 << 10;
/// 单会话清单缓存的总字节预算。
const MANIFEST_CACHE_TOTAL_MAX: usize = 2 << 20;

// ---------- Go encoding/json 解码助手（Go 1.27 文案口径） ----------

fn decode_string_field(value: &Node, path: &str, field: &str) -> Result<String, String> {
    match &value.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(value.str_val.clone()),
        other => Err(format!(
            "json: cannot unmarshal {} into Go struct field {}.{} of type string",
            other.name(),
            path,
            field
        )),
    }
}

/// Go json []byte：null → nil；字符串按 StdEncoding 解码（\r\n 跳过、
/// 错误偏移对齐 Go base64 decodeQuantum）；其余报 []uint8。
fn decode_bytes_field(value: &Node, path: &str, field: &str) -> Result<Option<Vec<u8>>, String> {
    match &value.kind {
        Kind::Null => Ok(None),
        Kind::String => match b64_decode_go(value.str_val.as_bytes()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(offset) => Err(format!(
                "json: cannot unmarshal string into Go struct field {}.{} of type []uint8: illegal base64 data at input byte {}",
                path, field, offset
            )),
        },
        other => Err(format!(
            "json: cannot unmarshal {} into Go struct field {}.{} of type []uint8",
            other.name(),
            path,
            field
        )),
    }
}

/// Go json int/int64：仅接受整数字面量（含 . e E 一律报错）、溢出报错带字面量。
fn decode_int_field(value: &Node, path: &str, field: &str, go_type: &str) -> Result<i64, String> {
    match &value.kind {
        Kind::Null => Ok(0),
        Kind::Number => {
            let lit = &value.lit;
            if lit.contains(['.', 'e', 'E']) {
                return Err(format!(
                    "json: cannot unmarshal number {} into Go struct field {}.{} of type {}",
                    lit, path, field, go_type
                ));
            }
            lit.parse::<i64>().map_err(|_| {
                format!(
                    "json: cannot unmarshal number {} into Go struct field {}.{} of type {}",
                    lit, path, field, go_type
                )
            })
        }
        other => Err(format!(
            "json: cannot unmarshal {} into Go struct field {}.{} of type {}",
            other.name(),
            path,
            field,
            go_type
        )),
    }
}

// Go base64 StdEncoding 解码已下沉 go-compat::gob64。
use go_compat::gob64::b64_decode_std as b64_decode_go;

// ---------- 会话快照 DTO ----------

#[derive(Default)]
struct AssetView {
    address: String,
    data: Option<Vec<u8>>,
    content_type: String,
    total: i64,
    etag: String,
    modified: String,
}

#[derive(Default)]
struct SessionView {
    token: String,
    origin: String,
    key: Option<Vec<u8>>,
    assets: BTreeMap<String, AssetView>,
}

fn decode_asset_node(node: &Node, path: &str) -> Result<AssetView, String> {
    if node.kind == Kind::Null {
        return Ok(AssetView::default());
    }
    if node.kind != Kind::Object {
        return Err(format!(
            "json: cannot unmarshal {} into Go struct field {} of type core.streamAssetView",
            node.kind.name(),
            path
        ));
    }
    let mut out = AssetView::default();
    for (key, value) in &node.obj {
        match key.as_str() {
            "address" => decode_string_field(value, path, "address").map(|v| out.address = v)?,
            "data" => decode_bytes_field(value, path, "data").map(|v| out.data = v)?,
            "contentType" => decode_string_field(value, path, "contentType").map(|v| out.content_type = v)?,
            "total" => decode_int_field(value, path, "total", "int64").map(|v| out.total = v)?,
            "etag" => decode_string_field(value, path, "etag").map(|v| out.etag = v)?,
            "modified" => decode_string_field(value, path, "modified").map(|v| out.modified = v)?,
            _ => {}
        }
    }
    Ok(out)
}

fn decode_session_view(data: &[u8]) -> Result<SessionView, String> {
    let node = parse(data)?;
    if node.kind == Kind::Null {
        return Ok(SessionView::default());
    }
    if node.kind != Kind::Object {
        return Err(format!(
            "json: cannot unmarshal {} into Go value of type core.streamSessionView",
            node.kind.name()
        ));
    }
    let mut out = SessionView::default();
    for (key, value) in &node.obj {
        match key.as_str() {
            "token" => decode_string_field(value, "streamSessionView", "token").map(|v| out.token = v)?,
            "origin" => decode_string_field(value, "streamSessionView", "origin").map(|v| out.origin = v)?,
            "key" => decode_bytes_field(value, "streamSessionView", "key").map(|v| out.key = v)?,
            "assets" => match &value.kind {
                Kind::Null => out.assets = BTreeMap::new(),
                Kind::Object => {
                    let mut assets = BTreeMap::new();
                    for (akey, entry) in &value.obj {
                        let asset = decode_asset_node(entry, &format!("streamSessionView.assets.{}", akey))?;
                        assets.insert(akey.clone(), asset);
                    }
                    out.assets = assets;
                }
                other => {
                    return Err(format!(
                        "json: cannot unmarshal {} into Go struct field streamSessionView.assets of type map[string]core.streamAssetView",
                        other.name()
                    ));
                }
            },
            _ => {}
        }
    }
    Ok(out)
}

// ---------- 清单缓存状态 DTO ----------

#[derive(Clone)]
struct CacheEntry {
    validator: String,
    rewritten: String,
    seq: i64,
}

struct ManifestState {
    manifests: BTreeMap<String, CacheEntry>,
    bytes: i64,
    seq: i64,
}

fn decode_cache_node(node: &Node, path: &str) -> Result<CacheEntry, String> {
    if node.kind == Kind::Null {
        return Ok(CacheEntry {
            validator: String::new(),
            rewritten: String::new(),
            seq: 0,
        });
    }
    if node.kind != Kind::Object {
        return Err(format!(
            "json: cannot unmarshal {} into Go struct field {} of type core.manifestCacheView",
            node.kind.name(),
            path
        ));
    }
    let mut out = CacheEntry {
        validator: String::new(),
        rewritten: String::new(),
        seq: 0,
    };
    for (key, value) in &node.obj {
        match key.as_str() {
            "validator" => decode_string_field(value, path, "validator").map(|v| out.validator = v)?,
            "rewritten" => decode_string_field(value, path, "rewritten").map(|v| out.rewritten = v)?,
            "seq" => decode_int_field(value, path, "seq", "int64").map(|v| out.seq = v)?,
            _ => {}
        }
    }
    Ok(out)
}

fn decode_state_view(data: &[u8]) -> Result<ManifestState, String> {
    let node = parse(data)?;
    if node.kind == Kind::Null {
        return Ok(ManifestState {
            manifests: BTreeMap::new(),
            bytes: 0,
            seq: 0,
        });
    }
    if node.kind != Kind::Object {
        return Err(format!(
            "json: cannot unmarshal {} into Go value of type core.manifestStateView",
            node.kind.name()
        ));
    }
    let mut state = ManifestState {
        manifests: BTreeMap::new(),
        bytes: 0,
        seq: 0,
    };
    for (key, value) in &node.obj {
        match key.as_str() {
            "manifests" => match &value.kind {
                Kind::Null => state.manifests = BTreeMap::new(),
                Kind::Object => {
                    let mut manifests = BTreeMap::new();
                    for (mkey, entry) in &value.obj {
                        let cache = decode_cache_node(entry, &format!("manifestStateView.manifests.{}", mkey))?;
                        manifests.insert(mkey.clone(), cache);
                    }
                    state.manifests = manifests;
                }
                other => {
                    return Err(format!(
                        "json: cannot unmarshal {} into Go struct field manifestStateView.manifests of type map[string]core.manifestCacheView",
                        other.name()
                    ));
                }
            },
            "bytes" => decode_int_field(value, "manifestStateView", "bytes", "int").map(|v| state.bytes = v)?,
            "seq" => decode_int_field(value, "manifestStateView", "seq", "int64").map(|v| state.seq = v)?,
            _ => {}
        }
    }
    Ok(state)
}

// ---------- 出参 marshal（Go json.Marshal 口径：字段声明序、map 键字节序） ----------

fn marshal_assets(assets: &BTreeMap<String, AssetView>) -> String {
    let mut parts = Vec::new();
    for (id, asset) in assets {
        let data = match &asset.data {
            Some(d) => format!("\"{}\"", go_b64_std(d)),
            None => "null".to_string(),
        };
        parts.push(format!(
            "{}:{{\"address\":{},\"data\":{},\"contentType\":{},\"total\":{},\"etag\":{},\"modified\":{}}}",
            go_quote(id),
            go_quote(&asset.address),
            data,
            go_quote(&asset.content_type),
            asset.total,
            go_quote(&asset.etag),
            go_quote(&asset.modified),
        ));
    }
    format!("{{{}}}", parts.join(","))
}

fn marshal_state(state: &ManifestState) -> String {
    let mut parts = Vec::new();
    for (key, entry) in &state.manifests {
        parts.push(format!(
            "{}:{{\"validator\":{},\"rewritten\":{},\"seq\":{}}}",
            go_quote(key),
            go_quote(&entry.validator),
            go_quote(&entry.rewritten),
            entry.seq
        ));
    }
    format!(
        "{{\"manifests\":{{{}}},\"bytes\":{},\"seq\":{}}}",
        parts.join(","),
        state.bytes,
        state.seq
    )
}

/// Go encoding/json 的 base64 标准编码。
fn go_b64_std(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let val = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((val >> 18) & 63) as usize] as char);
        out.push(TABLE[((val >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((val >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(val & 63) as usize] as char);
        }
    }
    let pad = (4 - out.len() % 4) % 4;
    for _ in 0..pad {
        out.push('=');
    }
    out
}

// ---------- 导出实现 ----------

/// Go: nativeManifestValidator —— ETag 优先，其次 Last-Modified。
pub fn port_native_manifest_validator(headers_json: String) -> Result<String, String> {
    let node = match parse(headers_json.as_bytes()) {
        Ok(node) => node,
        Err(msg) => return Ok(format!("ERR:{}", msg)),
    };
    let header = match decode_http_header(&node) {
        Ok(header) => header,
        Err(msg) => return Ok(format!("ERR:{}", msg)),
    };
    let etag = header_get(&header, "ETag").trim().to_string();
    if !etag.is_empty() {
        return Ok(format!("etag:{}", etag));
    }
    let modified = header_get(&header, "Last-Modified").trim().to_string();
    if !modified.is_empty() {
        return Ok(format!("modified:{}", modified));
    }
    Ok(String::new())
}

/// Go: nativeManifestVOD —— 含 #EXT-X-ENDLIST 即点播。
pub fn port_native_manifest_vod(manifest: String) -> Result<bool, String> {
    Ok(manifest.contains("#EXT-X-ENDLIST"))
}

/// Go: path.Ext —— 最后一个路径元素内最后一个点起的后缀（含点）。
fn go_path_ext(p: &[u8]) -> String {
    for i in (0..p.len()).rev() {
        if p[i] == b'/' {
            break;
        }
        if p[i] == b'.' {
            return String::from_utf8_lossy(&p[i..]).to_string();
        }
    }
    String::new()
}

fn hex_lower(data: &[u8]) -> String {
    data.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Go: nativeAsset —— 资产注册与播放地址拼装。
fn native_asset(token: &str, origin: &str, assets: &mut BTreeMap<String, AssetView>, asset: AssetView) -> String {
    let digest = Sha256::digest(format!("{}\x00{}", asset.address, asset.content_type).as_bytes());
    let mut extension = ".ts".to_string();
    if let Ok(parsed) = url_parse(&asset.address) {
        let candidate = go_path_ext(&parsed.path).to_ascii_lowercase();
        if matches!(
            candidate.as_str(),
            ".m3u8" | ".ts" | ".m4s" | ".mp4" | ".aac" | ".m4a" | ".mp3" | ".vtt" | ".webvtt" | ".key"
        ) {
            extension = candidate;
        }
    }
    match asset.content_type.as_str() {
        "application/vnd.apple.mpegurl" => extension = ".m3u8".to_string(),
        "application/octet-stream" => extension = ".key".to_string(),
        "video/mp4" => extension = ".mp4".to_string(),
        _ => {}
    }
    let id = format!("{}{}", hex_lower(&digest[..12]), extension);
    let overwrite = match assets.get(&id) {
        None => true,
        Some(previous) => {
            previous.data.as_ref().is_none_or(|d| d.is_empty()) || asset.data.as_ref().is_some_and(|d| !d.is_empty())
        }
    };
    if overwrite {
        assets.insert(id.clone(), asset);
    }
    format!("{}/{}/{}", origin, token, id)
}

/// 改写路径消费的会话快照字段（token/origin/key）。
struct SessionCtx<'a> {
    token: &'a str,
    origin: &'a str,
    key: &'a [u8],
}

/// Go: nativeRewrite 内层的地址改写闭包。
fn rewrite_ref(
    ctx: &SessionCtx,
    assets: &mut BTreeMap<String, AssetView>,
    base: &str,
    reference: &str,
    key_flag: bool,
    content_type: &str,
) -> Option<String> {
    if reference.starts_with("data:") {
        return Some(reference.to_string());
    }
    let parsed = url_parse(base).ok()?;
    let relative = url_parse(reference).ok()?;
    let address = resolve_reference(&parsed, &relative).to_url_string();
    if !port_http_media_url(address.clone()).unwrap_or(false) {
        return None;
    }
    let mut asset = AssetView {
        address: address.clone(),
        data: None,
        content_type: content_type.to_string(),
        total: 0,
        etag: String::new(),
        modified: String::new(),
    };
    if key_flag && ctx.key.len() == 16 {
        asset.data = Some(ctx.key.to_vec());
        asset.content_type = "application/octet-stream".to_string();
    }
    Some(native_asset(ctx.token, ctx.origin, assets, asset))
}

/// Go: nativeRewrite —— VOD 先剪广告再逐行改写地址。
fn rewrite_impl(
    ctx: &SessionCtx,
    assets: &mut BTreeMap<String, AssetView>,
    body: &str,
    base: &str,
) -> Result<String, String> {
    let mut current = body.replace("\r\n", "\n");
    if current.contains("#EXT-X-ENDLIST") {
        let lines: Vec<String> = current.split('\n').map(String::from).collect();
        current = port_native_prune_ad_segments(lines, base.to_string())?.join("\n");
    }
    let uri_re = Regex::new("URI=\"([^\"]+)\"").map_err(|e| e.to_string())?;
    let mut output: Vec<String> = Vec::new();
    let mut next_playlist = false;
    for line in current.split('\n') {
        let text = line.trim();
        let mut new_line: Option<String> = None;
        if !text.is_empty() && !text.starts_with('#') {
            let content_type = if next_playlist {
                "application/vnd.apple.mpegurl"
            } else {
                ""
            };
            next_playlist = false;
            match rewrite_ref(ctx, assets, base, text, false, content_type) {
                Some(address) => new_line = Some(address),
                None => return Err("播放列表中的媒体地址无效".to_string()),
            }
        } else if text.contains("URI=") {
            // 对齐 Go ReplaceAllStringFunc：非重叠左最先匹配逐个改写，
            // 未匹配文本原样保留；任一替换失败仍替换为 URI="" 后整体报错。
            let mut new_text = String::new();
            let mut last = 0usize;
            let mut invalid = false;
            for caps in uri_re.captures_iter(line) {
                let whole = caps.get(0).unwrap();
                new_text.push_str(&line[last..whole.start()]);
                let reference = caps.get(1).unwrap().as_str();
                let key_flag = text.starts_with("#EXT-X-KEY:") || text.starts_with("#EXT-X-SESSION-KEY:");
                let content_type = if key_flag {
                    "application/octet-stream"
                } else if text.starts_with("#EXT-X-MAP:") {
                    "video/mp4"
                } else if text.starts_with("#EXT-X-MEDIA:")
                    || text.starts_with("#EXT-X-I-FRAME-STREAM-INF:")
                    || text.starts_with("#EXT-X-RENDITION-REPORT:")
                {
                    "application/vnd.apple.mpegurl"
                } else {
                    ""
                };
                match rewrite_ref(ctx, assets, base, reference, key_flag, content_type) {
                    Some(updated) => new_text.push_str(&format!("URI=\"{}\"", updated)),
                    None => {
                        invalid = true;
                        new_text.push_str("URI=\"\"");
                    }
                }
                last = whole.end();
            }
            new_text.push_str(&line[last..]);
            if invalid {
                return Err("播放列表中的附属地址无效".to_string());
            }
            new_line = Some(new_text);
        }
        if text.starts_with("#EXT-X-STREAM-INF:") {
            next_playlist = true;
        }
        output.push(new_line.unwrap_or_else(|| line.to_string()));
    }
    Ok(output.join("\n"))
}

pub fn port_native_rewrite(view_json: String, body: String, base: String) -> Result<String, String> {
    let view = match decode_session_view(view_json.as_bytes()) {
        Ok(view) => view,
        Err(msg) => return Ok(format!("ERR:{}", msg)),
    };
    let mut assets = view.assets;
    let ctx = SessionCtx {
        token: &view.token,
        origin: &view.origin,
        key: view.key.as_deref().unwrap_or_default(),
    };
    let result = rewrite_impl(&ctx, &mut assets, &body, &base);
    match result {
        Ok(output) => Ok(format!(
            "{{\"output\":{},\"assets\":{}}}",
            go_quote(&output),
            marshal_assets(&assets)
        )),
        Err(msg) => Ok(format!("ERR:{}", msg)),
    }
}

/// Go: nativeStoreManifest —— 双预算逐出后写入。
pub fn port_native_manifest_store(
    state_json: String,
    base: String,
    validator: String,
    rewritten: String,
) -> Result<String, String> {
    let mut state = match decode_state_view(state_json.as_bytes()) {
        Ok(state) => state,
        Err(msg) => return Ok(format!("ERR:{}", msg)),
    };
    store_manifest(&mut state, &base, &validator, &rewritten);
    Ok(marshal_state(&state))
}

fn store_manifest(state: &mut ManifestState, base: &str, validator: &str, rewritten: &str) {
    if validator.is_empty() || base.is_empty() || !rewritten.contains("#EXT-X-ENDLIST") {
        return;
    }
    let size = rewritten.len();
    if size == 0 || size > MANIFEST_CACHE_ENTRY_MAX {
        return;
    }
    if let Some(previous) = state.manifests.get(base) {
        state.bytes = state.bytes.wrapping_sub(previous.rewritten.len() as i64);
    }
    loop {
        if state.manifests.len() < MANIFEST_CACHE_ENTRIES && state.bytes as usize + size <= MANIFEST_CACHE_TOTAL_MAX {
            break;
        }
        // Go map 遍历无序，但 seq 唯一故最小者确定；空键条目永不入选
        // （Go 的 victimKey=="" 哨兵语义），仅剩空键时直接停。
        let mut victim: Option<(String, i64)> = None;
        for (key, entry) in &state.manifests {
            if key == base || key.is_empty() {
                continue;
            }
            match victim {
                None => victim = Some((key.clone(), entry.seq)),
                Some((_, seq)) if entry.seq < seq => victim = Some((key.clone(), entry.seq)),
                _ => {}
            }
        }
        match victim {
            None => break,
            Some((key, _)) => {
                let entry = &state.manifests[&key];
                state.bytes = state.bytes.wrapping_sub(entry.rewritten.len() as i64);
                state.manifests.remove(&key);
            }
        }
    }
    state.seq = state.seq.wrapping_add(1);
    let seq = state.seq;
    state.manifests.insert(
        base.to_string(),
        CacheEntry {
            validator: validator.to_string(),
            rewritten: rewritten.to_string(),
            seq,
        },
    );
    state.bytes = state.bytes.wrapping_add(size as i64);
}

/// Go: nativeCachedManifest —— 命中回放，非 VOD 旧缓存命中即弃。
pub fn port_native_manifest_cached(state_json: String, base: String, validator: String) -> Result<String, String> {
    let mut state = match decode_state_view(state_json.as_bytes()) {
        Ok(state) => state,
        Err(msg) => return Ok(format!("ERR:{}", msg)),
    };
    let (rewritten, found) = cached_manifest(&mut state, &base, &validator);
    Ok(format!(
        "{{\"found\":{},\"rewritten\":{},\"state\":{}}}",
        found,
        go_quote(&rewritten),
        marshal_state(&state)
    ))
}

fn cached_manifest(state: &mut ManifestState, base: &str, validator: &str) -> (String, bool) {
    if validator.is_empty() || base.is_empty() {
        return (String::new(), false);
    }
    let entry = match state.manifests.get(base) {
        Some(entry) => entry.clone(),
        None => return (String::new(), false),
    };
    if entry.validator != validator {
        return (String::new(), false);
    }
    if !entry.rewritten.contains("#EXT-X-ENDLIST") {
        let existing = &state.manifests[base];
        state.bytes = state.bytes.wrapping_sub(existing.rewritten.len() as i64);
        state.manifests.remove(base);
        return (String::new(), false);
    }
    state.seq = state.seq.wrapping_add(1);
    let seq = state.seq;
    state.manifests.insert(
        base.to_string(),
        CacheEntry {
            validator: entry.validator.clone(),
            rewritten: entry.rewritten.clone(),
            seq,
        },
    );
    (entry.rewritten.clone(), true)
}
