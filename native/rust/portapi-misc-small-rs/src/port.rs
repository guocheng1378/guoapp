//! 杂项小函数合并单元（第三批）的 Rust 移植，源见 core/portapi_misc_small.go。
//! 桥接口径：布尔导出 "true"/"false"；错误路径 "ERR:"+文案；moduleDecrypt 入出参均 base64。

#![forbid(unsafe_code)]

use go_compat::gonetip::{netip_parse_addr, prefix_contains};
use go_compat::gostruct::{Chapter, marshal_chapter};
use go_compat::json::go_quote;
use go_compat::stdlib::{
    go_path_clean, go_path_is_abs, go_path_join, go_to_lower, url_hostname_bytes, url_parse,
};
use portapi_go_std::{b64_decode_strict, base64_std};
use portapi_helpers_rs::port::{port_chapter_id, port_truncate};
use regex::Regex;

/// 布尔导出的统一 JSON 文案。
fn go_bool(ok: bool) -> String {
    if ok { "true" } else { "false" }.to_string()
}

/// Port of `PortCencRequestRange` (`core/portapi_misc_small.go:37`)；cencRequestRange
/// 解析 Range 头（app_stream_cenc.go:143）：空 header → 全量，仅支持单区间。
pub fn port_cenc_request_range(header: String, total: i64) -> Result<String, String> {
    let (start, end, ok) = cenc_parse(&header, total).unwrap_or((0, 0, false));
    Ok(format!(
        "{{\"start\":{start},\"end\":{end},\"ok\":{}}}",
        go_bool(ok)
    ))
}

/// cencRequestRange 内核：None 即解析失败；支持 "bytes=start-end" / "bytes=-suffix"。
fn cenc_parse(header: &str, total: i64) -> Option<(i64, i64, bool)> {
    if header.is_empty() {
        return Some((0, total - 1, true));
    }
    let value = header.strip_prefix("bytes=")?;
    if value.contains(',') || !value.contains('-') {
        return None;
    }
    let (first, last) = value.split_once('-')?;
    if first.is_empty() {
        // 后缀区间：最后 suffix 字节
        let suffix: i64 = last.parse().ok()?;
        (suffix > 0).then(|| (0i64.max(total.wrapping_sub(suffix)), total - 1, true))
    } else {
        let start: i64 = first.parse().ok()?;
        if start < 0 || start >= total {
            return None;
        }
        let mut end = total - 1;
        if !last.is_empty() {
            let e: i64 = last.parse().ok().filter(|e| *e >= start)?;
            end = e.min(total - 1);
        }
        Some((start, end, true))
    }
}

/// Port of `PortLanURLHost` (`core/portapi_misc_small.go:44`)；lanURLHost（app_lan_http.go:23）
/// 把 zone 里的空格转 %20、裸 % 转 %25，已是 %25 的序列豁免避免双重转义。
pub fn port_lan_url_host(address: String) -> Result<String, String> {
    if !address.contains('%') {
        return Ok(address);
    }
    let bytes = address.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() + 8);
    for (i, &c) in bytes.iter().enumerate() {
        match c {
            b' ' => out.extend_from_slice(b"%20"),
            b'%' if bytes.get(i + 1..i + 3) != Some(b"25") => out.extend_from_slice(b"%25"),
            _ => out.push(c),
        }
    }
    Ok(String::from_utf8(out).unwrap_or_default())
}

/// Port of `PortNativeLANPath` (`core/portapi_misc_small.go:47`)；nativeLANPath
/// 为局域网接口路径白名单（app_lan_http.go:182）。
pub fn port_native_lan_path(path: String) -> Result<String, String> {
    Ok(go_bool(matches!(
        path.as_str(),
        "hello"
            | "pair"
            | "status"
            | "sync/summary"
            | "sync/records"
            | "sync/begin"
            | "sync/chunk"
            | "sync/commit"
            | "sync/cancel"
            | "sync/receipt"
            | "play/prepare"
            | "play/start"
            | "play/status"
            | "play/cancel"
    )))
}

/// Port of `PortProtectedCDNHost` (`core/portapi_misc_small.go:55`)；protectedCDNHost
/// 做受保护 CDN 域名的精确/后缀匹配（network_dns_addresses.go:20）。
pub fn port_protected_cdn_host(host: String) -> Result<String, String> {
    let host = go_to_lower(host.strip_suffix('.').unwrap_or(host.as_str()));
    Ok(go_bool(
        ["tuafjz.cn", "zdmhyg.cn", "lkkwip.cn", "bnfuiu.cn"]
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}"))),
    ))
}

/// 保留网段表（network_dns_addresses.go:10）：CDN 地址不得落在这些网段。
const NON_PUBLIC_CDN_NETWORKS: [(&str, u32); 14] = [
    ("0.0.0.0", 8),
    ("100.64.0.0", 10),
    ("192.0.0.0", 24),
    ("192.0.2.0", 24),
    ("198.18.0.0", 15),
    ("198.51.100.0", 24),
    ("203.0.113.0", 24),
    ("240.0.0.0", 4),
    ("64:ff9b::", 96),
    ("64:ff9b:1::", 48),
    ("100::", 64),
    ("2001::", 32),
    ("2001:db8::", 32),
    ("2002::", 16),
];

/// Port of `PortValidateCDNAddresses` (`core/portapi_misc_small.go:64`)；
/// validateCDNAddresses 逐个校验地址为非保留公网地址（network_dns_addresses.go:30）。
pub fn port_validate_cdn_addresses(raw: String) -> Result<String, String> {
    let addresses: Vec<String> = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Ok("ERR:地址列表解码失败".to_string()),
    };
    let check = || -> Result<(), String> {
        if addresses.is_empty() {
            return Err("CDN 没有可用的公网地址".to_string());
        }
        for value in &addresses {
            let Some(address) = netip_parse_addr(value).filter(|a| a.zone.is_empty()) else {
                return Err("CDN 返回无效地址".to_string());
            };
            let address = address.unmap();
            if !address.is_global_unicast() || address.is_private() {
                return Err(format!("CDN 返回非公网地址：{}", address.to_go_string()));
            }
            for (base, bits) in NON_PUBLIC_CDN_NETWORKS {
                if netip_parse_addr(base).is_some_and(|n| prefix_contains(&n, bits, &address)) {
                    return Err(format!("CDN 返回保留地址：{}", address.to_go_string()));
                }
            }
        }
        Ok(())
    };
    check()
        .map(|_| String::new())
        .map_err(|msg| format!("ERR:{msg}"))
}

/// Port of `PortValidLegacyToken` (`core/portapi_misc_small.go:76`)；validLegacyToken
/// 校验长度上限 + 禁空白字符（provider_legacy_session.go:127）。
pub fn port_valid_legacy_token(token: String) -> Result<String, String> {
    Ok(go_bool(
        token.len() <= 4096 && !token.contains(['\r', '\n', '\t', ' ']),
    ))
}

/// Port of `PortParseLegacyProtocol` (`core/portapi_misc_small.go:85`)；
/// parseLegacyProtocol 从官网脚本里抓协议字段（provider_legacy_session.go:211），
/// Go \s 为 ASCII 空白，Rust 侧用 (?-u:\s*) 对齐。
pub fn port_parse_legacy_protocol(script: String) -> Result<String, String> {
    let value = |name: &str| -> String {
        let pattern = format!("[\"']{name}[\"'](?-u:\\s*)[:,](?-u:\\s*)[\"']([^\"'\\\r\n]+)[\"']");
        Regex::new(&pattern)
            .ok()
            .and_then(|re| re.captures(&script))
            .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
            .unwrap_or_default()
    };
    let (interface_key, param_key, param_iv) = (
        value("interfaceKey"),
        value("parameterKey"),
        value("parameterIv"),
    );
    // validLegacyProtocol（provider_legacy_session.go:207）：interfaceKey 非空 ≤512B，
    // paramKey/paramIV 恰 16B。
    let ok = !interface_key.is_empty()
        && interface_key.len() <= 512
        && param_key.len() == 16
        && param_iv.len() == 16;
    if !ok {
        return Ok("ERR:黄果官网协议已变化，无法识别当前接口参数".to_string());
    }
    Ok(format!(
        "{{\"interfaceKey\":{},\"parameterKey\":{},\"parameterIv\":{}}}",
        go_quote(&interface_key),
        go_quote(&param_key),
        go_quote(&param_iv)
    ))
}

/// PortValidNativeRead 的请求体：缺失/null 保持零值，类型不符整体报错（对齐 Go json.Unmarshal）。
#[derive(serde::Deserialize)]
struct NativeReadReq {
    sequence: Option<i64>,
    session: Option<String>,
}

/// Port of `PortValidNativeRead` (`core/portapi_misc_small.go:105`)；validNativeRead
/// 校验序号正、会话 1–128 字节且仅限安全字符（app_requests.go:16）。
pub fn port_valid_native_read(raw: String) -> Result<String, String> {
    let Ok(req) = serde_json::from_str::<NativeReadReq>(&raw) else {
        return Ok("ERR:请求解码失败".to_string());
    };
    let (sequence, session) = (req.sequence.unwrap_or(0), req.session.unwrap_or_default());
    Ok(go_bool(
        sequence > 0
            && !session.is_empty()
            && session.len() <= 128
            && session
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_:.".contains(&c)),
    ))
}

/// Port of `PortJoinNativeWarnings` (`core/portapi_misc_small.go:117`)；
/// joinNativeWarnings 跳过空串、保序去重，"；"连接（app_persistence.go:41）。
pub fn port_join_native_warnings(raw: String) -> Result<String, String> {
    let warnings: Vec<String> = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Ok("ERR:警告列表解码失败".to_string()),
    };
    let mut seen = std::collections::HashSet::new();
    let picked: Vec<&str> = warnings
        .iter()
        .filter(|w| !w.is_empty() && seen.insert((*w).clone()))
        .map(|w| w.as_str())
        .collect();
    Ok(picked.join("；"))
}

/// 模块文件解密密钥（js_module_crypt.go:20，32 字节 = AES-256）。
const MODULE_ENC_KEY: [u8; 32] = [
    0x92, 0x91, 0x79, 0x5e, 0x2b, 0x95, 0xa7, 0x1d, 0x52, 0x41, 0x8f, 0x69, 0xf3, 0x8e, 0x60, 0x14,
    0x3d, 0xee, 0x51, 0x02, 0x4e, 0x04, 0x69, 0xcf, 0xa3, 0xd0, 0x6e, 0xf0, 0x22, 0x7e, 0x21, 0x96,
];

/// Port of `PortModuleDecrypt` (`core/portapi_misc_small.go:126`)；moduleDecrypt
/// 做 GCM1 头检测 + AES-256-GCM 解密，非密文原样放行（js_module_crypt.go:30）。
pub fn port_module_decrypt(data_b64: String) -> Result<String, String> {
    let data = match b64_decode_strict(data_b64.as_bytes()) {
        Ok(d) => d,
        Err(offset) => return Ok(format!("ERR:illegal base64 data at input byte {offset}")),
    };
    if data.len() < 4 || &data[..4] != b"GCM1" {
        return Ok(base64_std(&data));
    }
    let rest = &data[4..];
    const NONCE_SIZE: usize = 12;
    if rest.len() <= NONCE_SIZE {
        return Ok("ERR:模块密文损坏：缺少 nonce".to_string());
    }
    let (nonce, payload) = rest.split_at(NONCE_SIZE);
    match go_compat::gocrypto::gcm_open(&MODULE_ENC_KEY, nonce, payload) {
        Ok(plain) => Ok(base64_std(&plain)),
        Err(_) => Ok("ERR:模块解密失败：校验和不匹配".to_string()),
    }
}

/// Port of `PortDuanjuEpisodeNumber` (`core/portapi_misc_small.go:139`)；
/// duanjuEpisodeNumber 把集数标题转数字，逐级回退（provider_duanju_client.go:163）。
pub fn port_duanju_episode_number(raw: String, fallback: i64) -> Result<i64, String> {
    let raw = raw.trim();
    let number = episode_index(raw, 0);
    Ok((number > 0)
        .then_some(number)
        .or_else(|| raw.parse::<i64>().ok().filter(|n| *n > 0))
        .unwrap_or(if fallback > 0 { fallback } else { 1 }))
}

/// episodeIndex：集数标题正则（source_constants.go:314）；三选一支，
/// 取第一个非空且 Atoi>0 的捕获组。
fn episode_index(s: &str, fallback: i64) -> i64 {
    let re = Regex::new(
        r"(?i)(?:第(?-u:\s*)0*((?-u:\d+))(?-u:\s*)(?:集|话|期)|(?:更新至|共|全)(?-u:\s*)0*((?-u:\d+))(?-u:\s*)(?:集|话|期)|(?:episode|ep)(?-u:\s*)#?(?-u:\s*)0*((?-u:\d+)))",
    )
    .expect("episode regex");
    if let Some(caps) = re.captures(s) {
        for group in caps.iter().skip(1).flatten() {
            if let Some(n) = group.as_str().parse::<i64>().ok().filter(|n| *n > 0) {
                return n;
            }
        }
    }
    fallback
}

/// Port of `PortDuanjuChapter` (`core/portapi_misc_small.go:144`)；duanjuChapter
/// 构造章节（provider_duanju_client.go:177）：number≤0 归一为 1，空标题回退
/// 「第N集」，URL 字段 TrimSpace。
#[allow(clippy::too_many_arguments)]
pub fn port_duanju_chapter(
    source: String,
    source_id: String,
    number: i64,
    title: String,
    video_url: String,
    page_url: String,
    referer: String,
) -> Result<String, String> {
    let number = if number <= 0 { 1 } else { number };
    let title = if title.trim().is_empty() {
        format!("第{number}集")
    } else {
        title
    };
    let chapter = Chapter {
        vip: false,
        id: port_chapter_id(source.clone(), source_id, number.to_string()).unwrap_or_default(),
        source,
        title: port_truncate(title, 256).unwrap_or_default(),
        video_url: video_url.trim().to_string(),
        current_episode: None,
        current_episode_raw: number.to_string(),
        media_size: 0,
        page_url: page_url.trim().to_string(),
        referer: referer.trim().to_string(),
        vertical: None,
    };
    Ok(marshal_chapter(&chapter))
}

/// Port of `PortDuanjuChapterKey` (`core/portapi_misc_small.go:151`).
pub fn port_duanju_chapter_key(number: i64) -> Result<String, String> {
    Ok(number.to_string())
}

/// Port of `PortDuanjuHostOf` (`core/portapi_misc_small.go:154`)；duanjuHostOf
/// 取 URL 主机名，解析失败返回空（provider_duanju_client.go:103）。
pub fn port_duanju_host_of(address: String) -> Result<String, String> {
    Ok(match url_parse(&address) {
        Ok(parsed) => url_hostname_bytes(&parsed.host),
        Err(()) => String::new(),
    })
}

/// Go `filepath.IsAbs` 的 Windows 语义：盘符后跟分隔符、根路径或 UNC。
/// 独立成函数便于全平台编译与单测；仅 port_path_is_abs 按 target 选择。
/// Go on Windows 对 `C:` / `C:foo`（盘相对路径）返回 false，这里保持一致。
// 非 Windows 目标上仅测试引用，lib 构建视为 dead code。
#[cfg_attr(not(target_family = "windows"), allow(dead_code))]
fn windows_path_is_abs(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    // 根路径（\foo、/foo）与 UNC（\\server\share）。
    if bytes[0] == b'/' || bytes[0] == b'\\' {
        return true;
    }
    // 盘符形态：X:\ 或 X:/（Go: 盘符后必须跟分隔符才算绝对）。
    bytes.len() >= 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// Go `filepath.Clean` 的 Windows 语义：分隔符统一为 '\' 后按 unix 规则清洗。
/// UNC 前缀 Go 会特判保留 `\\`；本函数输入只会是同平台 filepath.Join 的产物
/// （非 UNC），按普通路径处理即可。
#[cfg_attr(not(target_family = "windows"), allow(dead_code))]
fn windows_path_clean(path: &str) -> String {
    let unixified = path.replace('\\', "/");
    go_path_clean(&unixified).replace('/', "\\")
}

/// Go `filepath.IsAbs` 平台相关：Windows 认盘符/UNC/反斜杠根，POSIX 只认前导 /。
/// 下载位置由同平台运行时经 filepath.Join 写入（app_storage.go moveDownloads），
/// Windows 上是 `X:\...` 反斜杠形态；此前 unix 版辅助函数只认 '/'，Windows 读回
/// 时误判为相对路径而回退默认目录——CI 实测红点，也是 Windows 端重启后丢失
/// 自定义下载位置的产品缺陷。
fn port_path_is_abs(path: &str) -> bool {
    #[cfg(target_family = "windows")]
    let abs = windows_path_is_abs(path);
    #[cfg(not(target_family = "windows"))]
    let abs = go_path_is_abs(path);
    abs
}

/// 同 port_path_is_abs，Clean 的平台分派：Windows 产物分隔符归一为 '\'。
fn port_path_clean(path: &str) -> String {
    #[cfg(target_family = "windows")]
    let cleaned = windows_path_clean(path);
    #[cfg(not(target_family = "windows"))]
    let cleaned = go_path_clean(path);
    cleaned
}

/// Port of `PortNativeDownloadLocation` (`core/portapi_misc_small.go:157`)；
/// nativeDownloadLocation 读目录下 download-location.json，绝对路径则 Clean
/// （app_storage.go:48）；读取/解码失败或非绝对路径回退 downloads 子目录。
pub fn port_native_download_location(directory: String) -> Result<String, String> {
    // 回退目录同样过平台 Clean：Windows 上 Go filepath.Join 产物是反斜杠形态，
    // unix join 会留下混合分隔符，读回对比（测试断言 location == root）会失配。
    let fallback = || port_path_clean(&go_path_join(&[directory.as_str(), "downloads"]));
    let target = std::fs::read(go_path_join(&[
        directory.as_str(),
        "download-location.json",
    ]))
    .ok()
    .and_then(|body| serde_json::from_slice::<serde_json::Value>(&body).ok())
    .and_then(|v| match v.get("directory") {
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        // null 或缺字段：Go 保持零值空串；类型不符：Unmarshal 整体报错 → 回退
        None | Some(serde_json::Value::Null) => Some(String::new()),
        Some(_) => None,
    });
    Ok(match target {
        Some(t) if port_path_is_abs(&t) => port_path_clean(&t),
        _ => fallback(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_path_is_abs_matches_go() {
        assert!(windows_path_is_abs("C:\\Users\\x\\zhenguojian-downloads"));
        assert!(windows_path_is_abs("C:/x"));
        assert!(windows_path_is_abs("\\Temp"));
        assert!(windows_path_is_abs("\\\\server\\share"));
        // Go on Windows：盘相对路径不算绝对。
        assert!(!windows_path_is_abs("C:foo"));
        assert!(!windows_path_is_abs("C:"));
        assert!(!windows_path_is_abs("downloads"));
        assert!(!windows_path_is_abs(""));
    }

    #[test]
    fn windows_path_clean_normalizes_separators() {
        assert_eq!(windows_path_clean("C:\\Users\\x\\..\\y"), "C:\\Users\\y");
        assert_eq!(windows_path_clean("C:/x"), "C:\\x");
        assert_eq!(windows_path_clean("\\Temp\\a\\b\\..\\c"), "\\Temp\\a\\c");
    }

    // 读回持久化位置的端到端行为依赖平台分派，Windows 语义单列；
    // POSIX 分派由 Go 侧迁移期对拍用例覆盖。
    #[cfg(target_family = "windows")]
    #[test]
    fn download_location_keeps_persisted_windows_path() {
        let dir = std::env::temp_dir().join("zl-dl-loc-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("download-location.json"),
            r#"{"directory":"C:\\Users\\x\\zhenguojian-downloads"}"#,
        )
        .unwrap();
        let got = port_native_download_location(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!(got, "C:\\Users\\x\\zhenguojian-downloads");
        std::fs::remove_dir_all(&dir).ok();
    }
}
