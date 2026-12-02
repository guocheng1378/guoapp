//! The Rust port of `core/app_stream.go` 的 nativePruneAdSegments / nativePlaylistGlobalTag。
//!
//! URL 解析采用手写 RFC 3986 相对引用解析（对齐 Go net/url 语义），
//! 不用 WHATWG 语义的 url crate；行为基准来自 rust-anything 录制的 429 条用例。

#![forbid(unsafe_code)]

use std::collections::HashMap;

/// Go: nativePlaylistGlobalTag —— 清单级标签判断（不属于任何单个分片）。
pub fn port_native_playlist_global_tag(text: String) -> Result<bool, String> {
    let text = match text.find(':') {
        Some(colon) => &text[..colon],
        None => text.as_str(),
    };
    Ok(matches!(
        text,
        "#EXTM3U"
            | "#EXT-X-VERSION"
            | "#EXT-X-TARGETDURATION"
            | "#EXT-X-MEDIA-SEQUENCE"
            | "#EXT-X-DISCONTINUITY-SEQUENCE"
            | "#EXT-X-PLAYLIST-TYPE"
            | "#EXT-X-ALLOW-CACHE"
            | "#EXT-X-INDEPENDENT-SEGMENTS"
            | "#EXT-X-START"
            | "#EXT-X-MAP"
            | "#EXT-X-KEY"
            | "#EXT-X-SESSION-KEY"
            | "#EXT-X-ENDLIST"
    ))
}

/// Go url.Parse 的宽松近似：scheme://host/path?query#fragment。
/// Go 对多数畸形输入也返回 err，这里覆盖录制用例覆盖到的形态。
fn parse_url(raw: &str) -> Option<UrlParts> {
    let raw = raw.trim_matches(|c: char| c.is_control() || c == ' ');
    if raw.is_empty() {
        return None;
    }
    // Go: 含控制字符或空格的 URL 解析失败
    if raw.chars().any(|c| c.is_control() || c == ' ') {
        return None;
    }
    let (rest, fragment) = match raw.find('#') {
        Some(pos) => (&raw[..pos], Some(raw[pos + 1..].to_string())),
        None => (raw, None),
    };
    let (rest, query) = match rest.find('?') {
        Some(pos) => (&rest[..pos], Some(rest[pos + 1..].to_string())),
        None => (rest, None),
    };
    if let Some(scheme_end) = rest.find("://") {
        let scheme = rest[..scheme_end].to_ascii_lowercase();
        // Go 要求 scheme 以字母开头，后接字母数字加号点横线
        if !scheme
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic())
            .unwrap_or(false)
        {
            return None;
        }
        let authority = &rest[scheme_end + 3..];
        let (host, path) = match authority.find('/') {
            Some(pos) => (&authority[..pos], authority[pos..].to_string()),
            None => (authority, String::new()),
        };
        if host.is_empty() {
            return None;
        }
        return Some(UrlParts {
            scheme,
            host: host.to_ascii_lowercase(),
            path,
            query,
            fragment,
        });
    }
    // 相对引用
    Some(UrlParts {
        scheme: String::new(),
        host: String::new(),
        path: rest.to_string(),
        query,
        fragment,
    })
}

#[derive(Debug, Clone)]
struct UrlParts {
    scheme: String,
    host: String,
    path: String,
    query: Option<String>,
    fragment: Option<String>,
}

impl UrlParts {
    fn is_abs(&self) -> bool {
        !self.scheme.is_empty()
    }
}

/// RFC 3986 5.2.4 remove_dot_segments。
fn remove_dot_segments(path: &str) -> String {
    let mut output: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "." => continue,
            ".." => {
                output.pop();
            }
            s => output.push(s),
        }
    }
    let mut joined = output.join("/");
    // 保留结尾斜杠
    if (path.ends_with('/') || path.ends_with("/.") || path.ends_with("/.."))
        && !joined.ends_with('/')
    {
        joined.push('/');
    }
    if path.starts_with('/') && !joined.starts_with('/') {
        joined.insert(0, '/');
    }
    joined
}

/// Go url.URL.ResolveReference 的 RFC 3986 语义。
fn resolve_reference(base: &UrlParts, reference: &UrlParts) -> UrlParts {
    if reference.is_abs() {
        return reference.clone();
    }
    if reference.host.is_empty() && reference.path.is_empty() {
        // 同文档引用：保留 base 的 scheme/host/path，取 reference 的 query/fragment
        return UrlParts {
            scheme: base.scheme.clone(),
            host: base.host.clone(),
            path: base.path.clone(),
            query: reference.query.clone(),
            fragment: reference.fragment.clone(),
        };
    }
    if reference.path.starts_with('/') {
        return UrlParts {
            scheme: base.scheme.clone(),
            host: base.host.clone(),
            path: remove_dot_segments(&reference.path),
            query: reference.query.clone(),
            fragment: reference.fragment.clone(),
        };
    }
    // 相对路径：合并 base 的目录
    let base_dir = match base.path.rfind('/') {
        Some(pos) => &base.path[..pos + 1],
        None => "",
    };
    let merged = format!("{base_dir}{}", reference.path);
    UrlParts {
        scheme: base.scheme.clone(),
        host: base.host.clone(),
        path: remove_dot_segments(&merged),
        query: reference.query.clone(),
        fragment: reference.fragment.clone(),
    }
}

/// Go: path.Dir —— 去掉最后一个斜杠后的元素；空路径返回 "."。
fn go_path_dir(p: &str) -> String {
    match p.rfind('/') {
        Some(pos) => {
            let dir = &p[..pos + 1];
            if dir.is_empty() {
                ".".to_string()
            } else {
                dir.to_string()
            }
        }
        None => ".".to_string(),
    }
}

/// Go: nativePruneAdSegments —— m3u8 广告分片剪除与密钥恢复。
pub fn port_native_prune_ad_segments(
    lines: Vec<String>,
    base: String,
) -> Result<Vec<String>, String> {
    let Some(parsed) = parse_url(&base) else {
        return Ok(lines);
    };
    let mut dir_count: HashMap<String, usize> = HashMap::new();
    let mut seg_dirs: Vec<String> = vec![String::new(); lines.len()];
    let mut segments = 0usize;
    for (i, line) in lines.iter().enumerate() {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let Some(reference) = parse_url(text) else {
            continue;
        };
        let resolved = resolve_reference(&parsed, &reference);
        if resolved.host.is_empty() {
            continue;
        }
        let dir = format!("{}{}", resolved.host, go_path_dir(&resolved.path));
        seg_dirs[i] = dir.clone();
        *dir_count.entry(dir).or_insert(0) += 1;
        segments += 1;
    }
    if segments == 0 {
        return Ok(lines);
    }
    let mut main_dir = String::new();
    let mut main_count = 0usize;
    for (dir, count) in &dir_count {
        if *count > main_count {
            main_dir = dir.clone();
            main_count = *count;
        }
    }
    let other: usize = dir_count
        .iter()
        .filter(|(dir, _)| dir.as_str() != main_dir)
        .map(|(_, c)| c)
        .sum();
    if main_dir.is_empty() || main_count < 4 || main_count <= other {
        // 主目录不显著（清单过短或目录对半分）时不动清单，避免误杀正片。
        return Ok(lines);
    }
    let mut remove: HashMap<usize, bool> = HashMap::new();
    let mut last_segment: isize = -1;
    for (i, line) in lines.iter().enumerate() {
        let dir = &seg_dirs[i];
        if dir.is_empty() || dir == &main_dir {
            let text = line.trim();
            if !text.is_empty() && !text.starts_with('#') {
                last_segment = i as isize;
            }
            continue;
        }
        // HLS 中分片行之间的 # 行都修饰其后的第一个分片行，因此从上一个
        // 正片分片到当前广告分片之间的标签行随广告段一并删除；
        // 清单级标签保留，但广告段自带的 EXT-X-KEY 例外（持续作用标签，
        // 残留会把广告密钥套到后续正片上，正片 KEY 在块边界恢复）。
        let start = (last_segment + 1) as usize;
        for (j, line_j) in lines[start..=i].iter().enumerate() {
            let j = start + j;
            let text = line_j.trim();
            if text.is_empty() {
                continue;
            }
            if text.starts_with("#EXT-X-KEY") {
                remove.insert(j, true);
                continue;
            }
            if port_native_playlist_global_tag(text.to_string()).unwrap_or(false) {
                continue;
            }
            remove.insert(j, true);
        }
    }
    if remove.is_empty() {
        return Ok(lines);
    }
    // 逐行记录剔除后的生效 KEY：只认保留的 KEY 行（广告自带的 KEY
    // 已标记删除，不得污染快照），正片分片前的 KEY 即正片密钥，
    // 广告块删除后据此在块边界恢复。
    let mut current_key = String::new();
    let mut main_key = String::new();
    for (i, line) in lines.iter().enumerate() {
        let text = line.trim();
        if text.starts_with("#EXT-X-KEY") && !remove.get(&i).copied().unwrap_or(false) {
            current_key = text.to_string();
        }
        if !seg_dirs[i].is_empty() && !remove.get(&i).copied().unwrap_or(false) {
            main_key = current_key.clone();
        }
    }
    let mut insert_dis: HashMap<usize, bool> = HashMap::new();
    let mut insert_key: HashMap<usize, String> = HashMap::new();
    let mut block_start: isize = -1;
    for i in 0..=lines.len() {
        if i < lines.len() && remove.get(&i).copied().unwrap_or(false) {
            if block_start < 0 {
                block_start = i as isize;
            }
            continue;
        }
        if block_start < 0 {
            continue;
        }
        // 剔除块 [block_start, i) 结束：仅在中插（块前后都有正片）时补插。
        let before = (0..block_start as usize)
            .any(|j| !seg_dirs[j].is_empty() && !remove.get(&j).copied().unwrap_or(false));
        let mut next_seg: isize = -1;
        for (j, _) in lines.iter().enumerate().skip(i) {
            if !seg_dirs[j].is_empty() && !remove.get(&j).copied().unwrap_or(false) {
                next_seg = j as isize;
                break;
            }
        }
        if before && next_seg >= 0 {
            for j in block_start as usize..i {
                let text = lines[j].trim();
                if !text.starts_with("#EXT-X-KEY") {
                    continue;
                }
                // 广告段带独立 KEY 且正片有密钥、块后到正片分片前
                // 又没有重新声明时，恢复正片 KEY。
                if main_key.is_empty() {
                    break;
                }
                let declared =
                    (i..=next_seg as usize).any(|k| lines[k].trim().starts_with("#EXT-X-KEY"));
                if !declared {
                    insert_key.insert(i, main_key.clone());
                }
                break;
            }
            insert_dis.insert(i, true);
        }
        block_start = -1;
    }
    let mut output: Vec<String> =
        Vec::with_capacity(lines.len() + insert_dis.len() + insert_key.len());
    for (i, line) in lines.iter().enumerate() {
        if let Some(text) = insert_key.get(&i) {
            output.push(text.clone());
        }
        if insert_dis.get(&i).copied().unwrap_or(false) {
            output.push("#EXT-X-DISCONTINUITY".to_string());
        }
        if remove.get(&i).copied().unwrap_or(false) {
            continue;
        }
        if line.trim() == "#EXT-X-DISCONTINUITY"
            && !output.is_empty()
            && output
                .last()
                .map(|s| s.trim() == "#EXT-X-DISCONTINUITY")
                .unwrap_or(false)
        {
            continue;
        }
        output.push(line.clone());
    }
    Ok(output)
}

/// Go: path.Ext —— 最后一个路径元素内最后一个点起的后缀（含点）；无点返回空串。
fn go_path_ext(p: &str) -> String {
    for (i, ch) in p.char_indices().rev() {
        if ch == '/' {
            break;
        }
        if ch == '.' {
            return p[i..].to_string();
        }
    }
    String::new()
}

/// Go: nativeRenewedURL —— 媒体地址失效时从解析结果里挑可用的替换地址。
/// providerMedia 平铺为 media_url 与 variant_urls（函数只消费 URL 字段）。
pub fn port_native_renewed_url(
    media_url: String,
    variant_urls: Vec<String>,
    old_address: String,
) -> Result<String, String> {
    let suffix = parse_url(&old_address)
        .map(|parsed| go_path_ext(&parsed.path).to_ascii_lowercase())
        .unwrap_or_default();
    let consider = |candidate: &str| -> Option<String> {
        if !portapi_helpers_rs::port::port_http_media_url(candidate.to_string()).ok()? {
            return None;
        }
        if suffix.is_empty() {
            return Some(candidate.to_string());
        }
        match parse_url(candidate) {
            Some(parsed) if go_path_ext(&parsed.path).to_ascii_lowercase() == suffix => {
                Some(candidate.to_string())
            }
            _ => None,
        }
    };
    if let Some(address) = consider(&media_url) {
        return Ok(address);
    }
    for variant in &variant_urls {
        if let Some(address) = consider(variant) {
            return Ok(address);
        }
    }
    Ok(String::new())
}
