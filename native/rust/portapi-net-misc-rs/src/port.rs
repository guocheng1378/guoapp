//! The Rust port of core 网络杂项小函数集群（network_browser.go /
//! app_download_transfer.go / provider_media.go / provider_discovery.go /
//! app_recommendations.go）。
//!
//! Go 标准库语义（Sscanf / ParseTime / MIME 规范化 / json→http.Header /
//! 大小写折叠 / URL Hostname）已下沉到共享 crate go-compat。

#![forbid(unsafe_code)]

use go_compat::gohttp::{HeaderMap, decode_http_header, header_get, set_entry};
use go_compat::goscan::ScanState;
use go_compat::gotime::parse_http_time;
use go_compat::json::{go_quote, parse};
use go_compat::stdlib::{equal_fold, go_to_lower, url_hostname_bytes, url_parse};

#[path = "../tables/host_tables.rs"]
pub mod host_tables;
#[path = "../tables/huangguo_headers.rs"]
pub mod huangguo_headers;

use host_tables::{HOST_INDEX, SUFFIX_HOSTS};

/// Go `or` 惯用法：前者为空取后者。
fn first_non_empty(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else {
        a.to_string()
    }
}

/// nativeDownloadRange 的 Sscanf 主体：全格式匹配成功才返回三个值。
fn sscanf_bytes_range(value: &str) -> Option<(i64, i64, i64)> {
    let mut s = ScanState::new(value);
    // "bytes "
    for c in "bytes".chars() {
        s.match_literal(c).ok()?;
    }
    s.match_format_space().ok()?;
    let start = s.scan_int()?;
    s.match_literal('-').ok()?;
    let end = s.scan_int()?;
    s.match_literal('/').ok()?;
    let total = s.scan_int()?;
    Some((start, end, total))
}

// ---------- 导出实现 ----------

/// Go browserTransportMatchesHost（network_browser.go）：按后缀表匹配。
pub fn port_browser_transport_matches_host(host: String) -> Result<String, String> {
    const SUFFIXES: [&str; 1] = [".doubanio.com"];
    let ok = !host.is_empty() && SUFFIXES.iter().any(|s| host.ends_with(s));
    Ok(if ok {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

/// Go nativeDownloadValidator（app_download_transfer.go）：ETag 非 W/ 前缀优先，
/// 否则 Last-Modified 须能被 http.ParseTime 解析。
pub fn port_native_download_validator(
    etag: String,
    last_modified: String,
) -> Result<String, String> {
    if !etag.is_empty() && !etag.starts_with("W/") {
        return Ok(etag);
    }
    if !last_modified.is_empty() && parse_http_time(&last_modified) {
        return Ok(last_modified);
    }
    Ok(String::new())
}

/// Go nativeDownloadRange（app_download_transfer.go）：Sscanf 全格式匹配后
/// 校验 start >= 0 && end >= start && total > end；输出 JSON 信封。
pub fn port_native_download_range(value: String) -> Result<String, String> {
    let (start, end, total, ok) = match sscanf_bytes_range(&value) {
        Some((s, e, t)) => (s, e, t, s >= 0 && e >= s && t > e),
        None => (0, 0, 0, false),
    };
    Ok(format!(
        "{{\"start\":{},\"end\":{},\"total\":{},\"ok\":{}}}",
        start, end, total, ok
    ))
}

/// Go providerMediaReferer（provider_media.go）：TrimSpace 后解析，scheme 为
/// http/https 且 Host 非空时返回 scheme://Host/，否则兜底。
pub fn port_provider_media_referer(media_url: String, fallback: String) -> Result<String, String> {
    let trimmed = media_url.trim();
    if let Ok(parsed) = url_parse(trimmed)
        && (parsed.scheme == "http" || parsed.scheme == "https")
        && !parsed.host.is_empty()
    {
        return Ok(format!(
            "{}://{}/",
            parsed.scheme,
            String::from_utf8_lossy(&parsed.host)
        ));
    }
    Ok(fallback)
}

/// Go parseAPIHosts（provider_discovery.go）：cloudfront 正则命中、剔除
/// legacy 域、按序去重、封顶 8；空结果输出 null。
pub fn port_parse_api_hosts(script: String) -> Result<String, String> {
    const LEGACY_FRONTEND_URL: &str = "https://d2pypzndaqisk.cloudfront.net";
    let re = regex::Regex::new(r"https://[a-z0-9]+\.cloudfront\.net").unwrap();
    let mut seen: Vec<String> = Vec::new();
    for m in re.find_iter(&script) {
        let host = m.as_str();
        if host != LEGACY_FRONTEND_URL && !seen.iter().any(|s| s == host) {
            seen.push(host.to_string());
            if seen.len() == 8 {
                break;
            }
        }
    }
    if seen.is_empty() {
        return Ok("null".to_string());
    }
    let parts: Vec<String> = seen.iter().map(|s| go_quote(s)).collect();
    Ok(format!("[{}]", parts.join(",")))
}

/// Go nativeRecommendationKey（app_recommendations.go）：纯字符串拼接。
pub fn port_native_recommendation_key(source: String, genre: String) -> Result<String, String> {
    Ok(format!("{}|recommendation:{}", source, genre))
}

/// Go huangguoBrowserHeaders（network_browser.go:157-192）：固定 12 头 +
/// HeaderOrderKey；Sec-Fetch-Mode 非 navigate 时改写 accept/mode/dest 并删除
/// upgrade-insecure-requests 与 sec-fetch-user（删除后请求头同名键可回填）；
/// 遍历请求头小写化追加（固定键/host/connection 跳过）；Referer 决定
/// sec-fetch-site。输出为键排序的 JSON map。
pub fn port_huangguo_browser_headers(
    headers_json: String,
    request_host: String,
) -> Result<String, String> {
    let node = match parse(headers_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let decoded = match decode_http_header(&node) {
        Ok(m) => m,
        Err(e) => return Ok(format!("ERR:{e}")),
    };

    let mut headers: HeaderMap = huangguo_headers::default_headers();

    let mode = header_get(&decoded, "Sec-Fetch-Mode");
    if !mode.is_empty() && mode != "navigate" {
        let accept = header_get(&decoded, "Accept");
        set_entry(
            &mut headers,
            "accept".to_string(),
            Some(vec![first_non_empty(&accept, "*/*")]),
        );
        set_entry(&mut headers, "sec-fetch-mode".to_string(), Some(vec![mode]));
        let dest = header_get(&decoded, "Sec-Fetch-Dest");
        set_entry(
            &mut headers,
            "sec-fetch-dest".to_string(),
            Some(vec![first_non_empty(&dest, "empty")]),
        );
        headers.retain(|(k, _)| k != "upgrade-insecure-requests" && k != "sec-fetch-user");
    }

    for (key, values) in &decoded {
        let lower = go_to_lower(key);
        if headers.iter().any(|(k, _)| *k == lower) || lower == "host" || lower == "connection" {
            continue;
        }
        // append([]string(nil), values...)：空/nil 输入 → nil 切片。
        let copied = match values {
            Some(v) if !v.is_empty() => Some(v.clone()),
            _ => None,
        };
        set_entry(&mut headers, lower, copied);
    }

    let referer = header_get(&decoded, "Referer");
    if referer.is_empty() {
        set_entry(
            &mut headers,
            "sec-fetch-site".to_string(),
            Some(vec!["none".to_string()]),
        );
    } else if let Ok(parsed) = url_parse(&referer) {
        let parsed_host = String::from_utf8_lossy(&parsed.host).to_string();
        if !equal_fold(&parsed_host, &request_host) {
            set_entry(
                &mut headers,
                "sec-fetch-site".to_string(),
                Some(vec!["cross-site".to_string()]),
            );
        }
    }

    // json.Marshal(map)：键按字节序排序。
    headers.sort_by(|a, b| a.0.cmp(&b.0));
    let parts: Vec<String> = headers
        .iter()
        .map(|(k, v)| {
            let val = match v {
                None => "null".to_string(),
                Some(vs) => format!(
                    "[{}]",
                    vs.iter().map(|s| go_quote(s)).collect::<Vec<_>>().join(",")
                ),
            };
            format!("{}:{}", go_quote(k), val)
        })
        .collect();
    Ok(format!("{{{}}}", parts.join(",")))
}

/// Go provider.ForHost（provider/registry.go）：TrimSpace + ToLower 后先精确
/// 查表，再按切片序后缀匹配；空 host 返回空串。
fn provider_for_host(host: &str) -> String {
    let host = go_to_lower(host.trim());
    if host.is_empty() {
        return String::new();
    }
    for (h, id) in HOST_INDEX {
        if *h == host {
            return id.to_string();
        }
    }
    for (id, suffix) in SUFFIX_HOSTS {
        if host.ends_with(suffix) {
            return id.to_string();
        }
    }
    String::new()
}

/// Go providerSourceForURL（provider_media.go）：解析失败返回空串。
pub fn port_provider_source_for_url(raw: String) -> Result<String, String> {
    match url_parse(&raw) {
        Ok(parsed) => Ok(provider_for_host(&url_hostname_bytes(&parsed.host))),
        Err(()) => Ok(String::new()),
    }
}
