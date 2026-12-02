//! Go regexp 等价扫描层：网页播放器脚本与集数模式的正则等价实现。
//!
//! 按 Go regexp 语义手写：左most匹配、贪婪回溯、(?i) 大小写规则、
//! \s = [\t\n\f\r ]。不引入 regex crate，保证与 Go 行为逐字节一致。

use crate::stdlib::ishex;
/// Go 正则 \s = [\t\n\f\r ]。
pub fn is_regex_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

pub fn skip_regex_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && is_regex_space(b[i]) {
        i += 1;
    }
    i
}

/// 大小写不敏感地查找 ASCII 子串。
pub fn find_sub_ci(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let mut i = from;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// playerData：(?s)player_aaaa\s*=\s*(\{.*?\})\s*</script>，返回组 1（含花括号）。
pub fn find_player_data(body: &str) -> Option<String> {
    let b = body.as_bytes();
    let needle = b"player_aaaa";
    let mut from = 0usize;
    while from + needle.len() <= b.len() {
        let pos = {
            let p = b[from..].windows(needle.len()).position(|w| w == needle)?;
            from + p
        };
        let mut i = skip_regex_ws(b, pos + needle.len());
        if b.get(i) != Some(&b'=') {
            from = pos + 1;
            continue;
        }
        i = skip_regex_ws(b, i + 1);
        if b.get(i) != Some(&b'{') {
            from = pos + 1;
            continue;
        }
        let start = i;
        // 懒惰 .*?：找第一个后随 \s*</script> 的 '}'
        let mut j = i + 1;
        while let Some(k) = b[j..].iter().position(|&c| c == b'}') {
            let close = j + k;
            let after = skip_regex_ws(b, close + 1);
            if b[after..].starts_with(b"</script>") {
                return Some(body[start..=close].to_string());
            }
            j = close + 1;
        }
        from = pos + 1;
    }
    None
}

/// 内容中是否存在 .m3u8 / .mp4（大小写不敏感，且点前至少 1 个字符）。
pub fn has_media_ext(s: &[u8]) -> bool {
    if s.len() < 5 {
        return false;
    }
    for k in 1..s.len() {
        if s[k] != b'.' {
            continue;
        }
        let rest = &s[k + 1..];
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(b"m3u8") {
            return true;
        }
        if rest.len() >= 3 && rest[..3].eq_ignore_ascii_case(b"mp4") {
            return true;
        }
    }
    false
}

/// playerURLField / fallback2：(?i)"url"\s*:\s*"([^"]+)"，require_ext 时要求
/// 捕获含 .m3u8/.mp4。返回捕获内容（\/ 已还原）。
pub fn find_url_field(text: &str, require_ext: bool) -> Option<String> {
    let b = text.as_bytes();
    let needle = b"\"url\"";
    let mut from = 0usize;
    while from + needle.len() <= b.len() {
        let pos = find_sub_ci(b, needle, from)?;
        let mut i = skip_regex_ws(b, pos + needle.len());
        if b.get(i) != Some(&b':') {
            from = pos + 1;
            continue;
        }
        i = skip_regex_ws(b, i + 1);
        if b.get(i) != Some(&b'"') {
            from = pos + 1;
            continue;
        }
        let close = b[i + 1..]
            .iter()
            .position(|&c| c == b'"')
            .map(|k| i + 1 + k);
        match close {
            Some(c) if c > i + 1 => {
                let cap = &text[i + 1..c];
                if !require_ext || has_media_ext(cap.as_bytes()) {
                    return Some(cap.replace("\\/", "/"));
                }
                from = pos + 1;
            }
            Some(_) => {
                from = pos + 1; // 空捕获不满足 [^"]+
            }
            None => return None, // 无闭合引号，后续不可能再匹配
        }
    }
    None
}

/// fallback1：(?i)\$\.url\s*=\s*"([^"]+)"。
pub fn find_dollar_url(body: &str) -> Option<String> {
    let b = body.as_bytes();
    let needle = b"$.url";
    let mut from = 0usize;
    while from + needle.len() <= b.len() {
        let pos = find_sub_ci(b, needle, from)?;
        let mut i = skip_regex_ws(b, pos + needle.len());
        if b.get(i) != Some(&b'=') {
            from = pos + 1;
            continue;
        }
        i = skip_regex_ws(b, i + 1);
        if b.get(i) != Some(&b'"') {
            from = pos + 1;
            continue;
        }
        {
            let k = b[i + 1..].iter().position(|&c| c == b'"')?;
            let close = i + 1 + k;
            if close > i + 1 {
                return Some(body[i + 1..close].replace("\\/", "/"));
            }
            from = pos + 1;
        }
    }
    None
}

/// fallback3：(?i)(https?://[^\s"'<>]+\.(?:m3u8|mp4)[^\s"'<>]*)。
pub fn find_bare_media_url(body: &str) -> Option<String> {
    let b = body.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        let scheme_end = if b[i..].len() >= 7 && b[i..i + 7].eq_ignore_ascii_case(b"http://") {
            i + 7
        } else if b[i..].len() >= 8 && b[i..i + 8].eq_ignore_ascii_case(b"https://") {
            i + 8
        } else {
            i += 1;
            continue;
        };
        // token：[^\s"'<>]+
        let mut end = scheme_end;
        while end < b.len()
            && !is_regex_space(b[end])
            && !matches!(b[end], b'"' | b'\'' | b'<' | b'>')
        {
            end += 1;
        }
        let token = &b[scheme_end..end];
        if has_media_ext(token) {
            return Some(body[i..end].to_string());
        }
        i += 1;
    }
    None
}

/// DecodeUnicode：\\?u([0-9a-fA-F]{4}) 全部替换；代理对 → U+FFFD。
pub fn decode_unicode(value: &str) -> String {
    let b = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut i = 0usize;
    while i < b.len() {
        // 先试带反斜杠（\? 贪婪），再试不带
        if b[i] == b'\\'
            && i + 6 <= b.len()
            && b[i + 1] == b'u'
            && b[i + 2..i + 6].iter().all(|&c| ishex(c))
        {
            let hex = &value[i + 2..i + 6];
            let n = u32::from_str_radix(hex, 16).unwrap_or(0);
            push_rune(&mut out, n);
            i += 6;
            continue;
        }
        if b[i] == b'u' && i + 5 <= b.len() && b[i + 1..i + 5].iter().all(|&c| ishex(c)) {
            let hex = &value[i + 1..i + 5];
            let n = u32::from_str_radix(hex, 16).unwrap_or(0);
            push_rune(&mut out, n);
            i += 5;
            continue;
        }
        let ch_len = value[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&value[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// Go string(rune(n))：代理对等非法码点 → U+FFFD。
pub fn push_rune(out: &mut String, n: u32) {
    match char::from_u32(n) {
        Some(c) => out.push(c),
        None => out.push('\u{FFFD}'),
    }
}

/// episodeIndex：三替代项左most匹配，取首个可解析为正数的组。
pub fn episode_index(text: &str, fallback: i64) -> i64 {
    let b = text.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if let Some(group) = try_episode_alts(text, i) {
            // 匹配成功即返回（组为 0 或溢出时不再后扫）
            if let Some(n) = parse_episode_group(group)
                && n > 0
            {
                return n;
            }
            return fallback;
        }
        i += 1;
    }
    fallback
}

/// Go Atoi 语义解析 0*(\d+) 捕获组（去前导零保留至少 1 位）。
pub fn parse_episode_group(group: &[u8]) -> Option<i64> {
    let mut s = group;
    while s.len() > 1 && s[0] == b'0' {
        s = &s[1..];
    }
    std::str::from_utf8(s).ok()?.parse::<i64>().ok()
}

/// 在位置 i 尝试分集正则的三个替代项，返回捕获组字节。
pub fn try_episode_alts(text: &str, i: usize) -> Option<&[u8]> {
    let b = text.as_bytes();
    // alt1: 第\s*0*(\d+)\s*(?:集|话|期)
    if b[i..].starts_with("第".as_bytes()) {
        let mut p = skip_regex_ws(b, i + "第".len());
        if let Some(group) = match_zero_digits(b, p) {
            p = group.1;
            p = skip_regex_ws(b, p);
            if b[p..].starts_with("集".as_bytes())
                || b[p..].starts_with("话".as_bytes())
                || b[p..].starts_with("期".as_bytes())
            {
                return Some(group.0);
            }
        }
    }
    // alt2: (?:更新至|共|全)\s*0*(\d+)\s*(?:集|话|期)
    for prefix in ["更新至", "共", "全"] {
        let pb = prefix.as_bytes();
        if b[i..].starts_with(pb) {
            let mut p = skip_regex_ws(b, i + pb.len());
            if let Some(group) = match_zero_digits(b, p) {
                p = skip_regex_ws(b, group.1);
                if b[p..].starts_with("集".as_bytes())
                    || b[p..].starts_with("话".as_bytes())
                    || b[p..].starts_with("期".as_bytes())
                {
                    return Some(group.0);
                }
            }
        }
    }
    // alt3: (?:episode|ep)\s*#?\s*0*(\d+)（大小写不敏感）
    for prefix in ["episode", "ep"] {
        let pb = prefix.as_bytes();
        if let Some(end) = find_ci_prefix(b, i, pb) {
            let mut p = skip_regex_ws(b, end);
            if b.get(p) == Some(&b'#') {
                p = skip_regex_ws(b, p + 1);
            }
            if let Some(group) = match_zero_digits(b, p) {
                return Some(group.0);
            }
        }
    }
    None
}

/// 大小写不敏感前缀匹配，命中返回结束下标。
pub fn find_ci_prefix(b: &[u8], from: usize, prefix: &[u8]) -> Option<usize> {
    if b[from..].len() >= prefix.len() && b[from..from + prefix.len()].eq_ignore_ascii_case(prefix)
    {
        Some(from + prefix.len())
    } else {
        None
    }
}

/// 0*(\d+)：贪婪前导零 + 至少 1 位数字，返回 (组字节, 结束下标)。
pub fn match_zero_digits(b: &[u8], p: usize) -> Option<(&[u8], usize)> {
    let mut end = p;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    if end == p {
        return None;
    }
    // 0* 贪婪吃前导零，\d+ 至少留 1 位
    let mut start = p;
    while start + 1 < end && b[start] == b'0' {
        start += 1;
    }
    Some((&b[start..end], end))
}
