//! 第 78 单元：收尾杂项（资源设置校验 + 落盘错误文案）的 Rust 移植。
//!
//! 对应 `core/portapi_misc_small4.go` 的 3 个导出。语义坑：
//! - validate 的 JSON 解码按 Go encoding/json 结构体语义：字段名精确匹配优先、
//!   大小写折叠兜底、未知字段忽略、后出现的键覆盖先前的；类型不匹配整体报错
//!   （包装层转「设置解析失败」）；
//! - int 字段仅接受整数字面量（3.0 / 3e2 / 溢出均报错），null 视为未出现（保持零值）；
//! - 顶层 null 是 no-op：所有字段保持零值，随后并发校验报「并发应为…」；
//! - 代理地址校验：url.Parse 失败、hostname 为空、带 fragment / query、
//!   path 非 "" 与 "/"、scheme 不在白名单 → 同一条「请输入有效的…」文案；
//! - 端口：parse 已保证 host 合法（端口段为空或纯数字），Go u.Port() 取
//!   最后一个冒号后的段；Atoi 失败或越界 1..=65535 → 「代理端口无效」；
//! - 落盘错误：isLimit=true 时两个限流哨兵分支都原样返回 causeMsg
//!   （catalogLimit / sourceLimit 的 Error() 都等于传入的 causeMsg）。

use go_compat::gocover::url_hostname;
use go_compat::json::{Kind, Node, parse};
use go_compat::stdlib::{equal_fold, url_parse};

/// Go: nativeResourceSettings 的可桥接字段（warning / systemProxyStatus 不参与校验）。
#[derive(Default)]
struct ResourceSettings {
    proxy_mode: String,
    proxy_url: String,
    catalog_concurrency: i64,
    catalog_interval_ms: i64,
    download_concurrency: i64,
    download_by_source: bool,
}

/// Go strconv.Atoi：严格十进制整数，可带 +/-，溢出报错（与 xbpq-rs 同实现）。
fn go_atoi(s: &str) -> Result<i64, ()> {
    let b = s.as_bytes();
    if b.is_empty() {
        return Err(());
    }
    let mut i = 0usize;
    let neg = b[0] == b'-';
    if b[0] == b'+' || b[0] == b'-' {
        i = 1;
    }
    if i >= b.len() {
        return Err(());
    }
    let mut acc: i128 = 0;
    for &c in &b[i..] {
        if !c.is_ascii_digit() {
            return Err(());
        }
        acc = acc * 10 + (c - b'0') as i128;
        if acc > (i64::MAX as i128) + 1 {
            return Err(());
        }
    }
    if neg {
        if acc > (i64::MAX as i128) + 1 {
            return Err(());
        }
        Ok((-acc) as i64)
    } else {
        if acc > i64::MAX as i128 {
            return Err(());
        }
        Ok(acc as i64)
    }
}

/// Go url.portOnly：parse 已保证 host 合法（端口段为空或纯数字）。
/// host 含 "["（IPv6）时以 "]" 结尾即无端口，否则取最后一个冒号后的段。
fn go_url_port(host: &[u8]) -> Vec<u8> {
    if host.contains(&b'[') {
        if host.last() == Some(&b']') {
            return Vec::new();
        }
        return match host.iter().rposition(|&c| c == b':') {
            Some(i) => host[i + 1..].to_vec(),
            None => Vec::new(),
        };
    }
    match host.iter().rposition(|&c| c == b':') {
        Some(i) => host[i + 1..].to_vec(),
        None => Vec::new(),
    }
}

/// 字符串字段解码：null 为 no-op（保持当前值），非字符串整体报错。
fn decode_string_field(slot: &mut String, node: &Node) -> Result<(), ()> {
    match node.kind {
        Kind::Null => Ok(()),
        Kind::String => {
            *slot = node.str_val.clone();
            Ok(())
        }
        _ => Err(()),
    }
}

/// 整数字段解码：null 为 no-op，仅接受整数字面量（Go json 对 int 用 ParseInt）。
fn decode_int_field(slot: &mut i64, node: &Node) -> Result<(), ()> {
    match node.kind {
        Kind::Null => Ok(()),
        Kind::Number => {
            *slot = go_atoi(&node.lit).map_err(|_| ())?;
            Ok(())
        }
        _ => Err(()),
    }
}

/// 布尔字段解码：null 为 no-op，非布尔整体报错。
fn decode_bool_field(slot: &mut bool, node: &Node) -> Result<(), ()> {
    match node.kind {
        Kind::Null => Ok(()),
        Kind::Bool => {
            *slot = node.bool_val;
            Ok(())
        }
        _ => Err(()),
    }
}

/// Go json.Unmarshal 到 nativeResourceSettings：零值起步，逐键按序覆盖。
/// 顶层 null 是 no-op；顶层非对象（含解析失败由调用方处理）报错。
fn decode_settings(node: &Node) -> Result<ResourceSettings, ()> {
    let mut s = ResourceSettings::default();
    match node.kind {
        Kind::Null => return Ok(s),
        Kind::Object => {}
        _ => return Err(()),
    }
    for (k, v) in &node.obj {
        // Go json：精确匹配优先，大小写折叠兜底；每个键独立定位字段，后键覆盖。
        if k == "proxyMode" || equal_fold(k, "proxyMode") {
            decode_string_field(&mut s.proxy_mode, v)?;
        } else if k == "proxyUrl" || equal_fold(k, "proxyUrl") {
            decode_string_field(&mut s.proxy_url, v)?;
        } else if k == "catalogConcurrency" || equal_fold(k, "catalogConcurrency") {
            decode_int_field(&mut s.catalog_concurrency, v)?;
        } else if k == "catalogIntervalMs" || equal_fold(k, "catalogIntervalMs") {
            decode_int_field(&mut s.catalog_interval_ms, v)?;
        } else if k == "downloadConcurrency" || equal_fold(k, "downloadConcurrency") {
            decode_int_field(&mut s.download_concurrency, v)?;
        } else if k == "downloadBySource" || equal_fold(k, "downloadBySource") {
            decode_bool_field(&mut s.download_by_source, v)?;
        }
        // warning / systemProxyStatus 与未知字段：忽略。
    }
    Ok(s)
}

/// Go: nativeResourceSettings.validate。错误文案逐字对齐。
fn validate(s: &ResourceSettings) -> Result<(), String> {
    if !(1..=6).contains(&s.catalog_concurrency)
        || !(0..=5000).contains(&s.catalog_interval_ms)
        || !(1..=6).contains(&s.download_concurrency)
    {
        return Err("并发应为 1 至 6，请求间隔应为 0 至 5000 毫秒".to_string());
    }
    if s.proxy_mode != "auto" && s.proxy_mode != "direct" && s.proxy_mode != "manual" {
        return Err("代理模式无效".to_string());
    }
    if s.proxy_mode == "manual" || !s.proxy_url.is_empty() {
        // Go len() 按字节计。
        if s.proxy_url.len() > 2048 {
            return Err("代理地址过长".to_string());
        }
        let parsed = match url_parse(&s.proxy_url) {
            Ok(p) => p,
            Err(_) => return Err("请输入有效的 HTTP、HTTPS 或 SOCKS5 代理地址".to_string()),
        };
        if url_hostname(&parsed).is_empty()
            || !parsed.fragment.is_empty()
            || !parsed.raw_query.is_empty()
            || (!parsed.path.is_empty() && parsed.path != b"/")
            || !matches!(
                parsed.scheme.as_str(),
                "http" | "https" | "socks5" | "socks5h"
            )
        {
            return Err("请输入有效的 HTTP、HTTPS 或 SOCKS5 代理地址".to_string());
        }
        let port = go_url_port(&parsed.host);
        if !port.is_empty() {
            let port = String::from_utf8_lossy(&port).into_owned();
            match go_atoi(&port) {
                Ok(n) if (1..=65535).contains(&n) => {}
                _ => return Err("代理端口无效".to_string()),
            }
        }
    }
    Ok(())
}

/// Go: defaultResourceSettings 的 JSON 序列化（omitempty 字段为空值时省略）。
pub fn port_default_resource_settings() -> Result<String, String> {
    Ok(r#"{"proxyMode":"auto","proxyUrl":"","catalogConcurrency":3,"catalogIntervalMs":250,"downloadConcurrency":2,"downloadBySource":false}"#.to_string())
}

/// Go: PortNativeResourceSettingsValidate——解析失败返回「设置解析失败」，
/// 校验失败返回错误文案，通过返回空串。
pub fn port_native_resource_settings_validate(settings_json: String) -> Result<String, String> {
    let node = match parse(settings_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("设置解析失败".to_string()),
    };
    let settings = match decode_settings(&node) {
        Ok(s) => s,
        Err(()) => return Ok("设置解析失败".to_string()),
    };
    Ok(validate(&settings).err().unwrap_or_default())
}

/// Go: PortNativeSaveErrorMessage——isLimit=true 时 cause 选限流哨兵：
/// causeMsg 恰为剧库上限文案则原样返回，否则 cause 换成站源上限哨兵，
/// 输出恒为站源上限文案（不是 causeMsg）；否则拼固定文案。
pub fn port_native_save_error_message(
    label: String,
    cause_msg: String,
    is_limit: bool,
) -> Result<String, String> {
    if is_limit {
        if cause_msg == "剧库超过本地保存上限，新内容尚未保存，已暂停继续加载"
        {
            return Ok(cause_msg);
        }
        return Ok("站源任务记录超过本地保存上限（4 MiB），最新记录尚未保存".to_string());
    }
    Ok(format!(
        "{label}尚未保存，最新结果仅在本次运行中保留；请检查剩余空间和存储权限后重试保存"
    ))
}
