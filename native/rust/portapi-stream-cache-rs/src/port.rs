//! Rust port of `core/app_stream_cache.go` 流缓存纯函数集群：
//! nativeCacheableAsset / nativeCacheTotal / parseNativeRange。
//!
//! 桥接口径：nativeStreamAsset 拆成 data/contentType/address 三个平铺入参
//! （结构体字段未导出，JSON 解码不可行）；nativeCacheTotal 的
//! http.Response 拆成 Content-Range 头原值 + ContentLength 两个入参，
//! Content-Range 解析复用第 10 单元 portapi-cluster-b-rs（同一实现，
//! 避免正则漂移）；parseNativeRange 为纯字符串解析逐行移植。

#![forbid(unsafe_code)]

use go_compat::stdlib::url_parse;
use portapi_cluster_b_rs::port::port_native_content_range;

/// Go path.Ext（path 包，分隔符固定 '/'）：取最后一个路径元素中
/// 最后一个点起的后缀；没有点返回空。
fn path_ext(p: &[u8]) -> &[u8] {
    let mut i = p.len() as isize - 1;
    while i >= 0 && p[i as usize] != b'/' {
        if p[i as usize] == b'.' {
            return &p[i as usize..];
        }
        i -= 1;
    }
    &[]
}

/// Go strings.EqualFold 对 ASCII 目标的等价判断：目标 ".mp4" 全 ASCII，
/// 且 Unicode 简单大小写折叠中没有非 ASCII 字符折叠到 m/p/4/.，
/// ASCII 忽略大小写比较即可（'K'→'k'、'ſ'→'s' 等特例不涉及）。
fn eq_fold_mp4(ext: &[u8]) -> bool {
    ext.eq_ignore_ascii_case(b".mp4")
}

/// Go: nativeCacheableAsset —— 只有直链 mp4 才做整集预读；
/// HLS 清单（mpegurl）、带内联数据的资产都太小，预读没有意义。
pub fn port_native_cacheable_asset(
    data: Vec<i64>,
    content_type: String,
    address: String,
) -> Result<serde_json::Value, String> {
    let data: Vec<u8> = data.iter().map(|&b| b as u8).collect();
    if !data.is_empty() || content_type.contains("mpegurl") {
        return Ok(serde_json::Value::Bool(false));
    }
    // Go url.Parse 失败（控制字符、非法转义等）→ 不预读。
    let parsed = match url_parse(&address) {
        Ok(u) => u,
        Err(_) => return Ok(serde_json::Value::Bool(false)),
    };
    Ok(serde_json::Value::Bool(eq_fold_mp4(path_ext(&parsed.path))))
}

/// Go: nativeCacheTotal —— 优先取 Content-Range 的 total（end >= start
/// 才有效），否则取 ContentLength（>0 才有效），否则 0。
pub fn port_native_cache_total(
    content_range: String,
    content_length: i64,
) -> Result<serde_json::Value, String> {
    // 复用第 10 单元的 nativeContentRange 移植（返回 [start, end, total, ok]）。
    let parsed = port_native_content_range(content_range)?;
    if let serde_json::Value::Array(ref arr) = parsed
        && let [s, e, t, ok] = arr.as_slice()
    {
        let (start, end, total) = (
            s.as_i64().unwrap_or(0),
            e.as_i64().unwrap_or(0),
            t.as_i64().unwrap_or(0),
        );
        if ok.as_bool().unwrap_or(false) && end >= start {
            return Ok(serde_json::json!(total));
        }
    }
    if content_length > 0 {
        return Ok(serde_json::json!(content_length));
    }
    Ok(serde_json::json!(0))
}

/// Go: parseNativeRange —— 解析 Range 头。返回 (start, end, hasRange, valid)；
/// end = -1 表示到末尾。空头 = 无 Range 且合法；非 "bytes=" 前缀、多段、
/// 后缀 Range（bytes=-N）、负 start、end < start 都不合法。
pub fn port_parse_native_range(header: String) -> Result<serde_json::Value, String> {
    let header = header.trim();
    if header.is_empty() {
        return Ok(serde_json::json!([0i64, -1i64, false, true]));
    }
    if !header.starts_with("bytes=") {
        return Ok(serde_json::json!([0i64, 0i64, false, false]));
    }
    let spec = header["bytes=".len()..].trim();
    if spec.contains(',') {
        // 多段 Range 本地缓存不处理，交给回源路径。
        return Ok(serde_json::json!([0i64, 0i64, false, false]));
    }
    // Go strings.SplitN(spec, "-", 2)：最多两段，多余的 '-' 留在第二段。
    let parts: Vec<&str> = match spec.split_once('-') {
        Some((first, second)) => vec![first, second],
        None => vec![spec],
    };
    if parts.len() != 2 {
        return Ok(serde_json::json!([0i64, 0i64, false, false]));
    }
    if parts[0].trim().is_empty() {
        // 后缀 Range（bytes=-N）：取文件末尾 N 字节，交给回源路径。
        return Ok(serde_json::json!([0i64, 0i64, false, false]));
    }
    // Go strconv.ParseInt(…, 10, 64)：符号 + 纯数字，溢出/空串/杂字符报错。
    let start = match parts[0].trim().parse::<i64>() {
        Ok(v) if v >= 0 => v,
        _ => return Ok(serde_json::json!([0i64, 0i64, false, false])),
    };
    let mut end: i64 = -1;
    let trimmed = parts[1].trim();
    if !trimmed.is_empty() {
        let parsed = match trimmed.parse::<i64>() {
            Ok(v) => v,
            Err(_) => return Ok(serde_json::json!([0i64, 0i64, false, false])),
        };
        if parsed < start {
            return Ok(serde_json::json!([0i64, 0i64, false, false]));
        }
        end = parsed;
    }
    Ok(serde_json::json!([start, end, true, true]))
}
