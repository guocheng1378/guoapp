//! The Rust port of `core/provider_hanxiaoquan.go`（韩小圈 jennyhow.com 网页源纯函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核对）：
//! - 正则 \d 均为 ASCII（[0-9]）；\s 为 Go ASCII 集合 [\t\n\x0c\r ]；
//! - 正文/分段扫描用 regex::bytes（Go 对字符串按字节匹配，600 字节 chunk 切分
//!   可能落在多字节字符中间，str 切片会 panic）；捕获组经 go_lossy 转 String
//!   （Go 逐字节替换 U+FFFD，最终 JSON marshal 的替换结果一致）；
//! - hanxiaoquanClean：去标签 → html.UnescapeString（go-compat 全表移植）→
//!   全角空格 U+3000 转半角 → strings.Fields join 单空格；
//! - hanxiaoquanFixURL / hanxiaoquanPlayURL：url.Parse 复用 go-compat GoUrl；
//!   validNativeCoverURL = http/https + hostname 非空 + 无 userinfo；
//! - PickPlaylist：线路 id 数字感知排序（sort.Slice 非稳定但键唯一，结果确定）；
//!   分集按 EpisodeString 序数稳定排序；空标题补「第 N 集」；
//! - PageCount：分类名经 QuoteMeta 后动态编译正则（regex::escape 等价）；
//!   Atoi 溢出报错跳过（与 Go 一致）。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Chapter, Drama, episode_string, marshal_chapter, marshal_drama};
use go_compat::json::{Kind, Node, go_quote};
use go_compat::stdlib::{GoUrl, unescape_html, url_parse};
use regex::Regex;
use regex::bytes::Regex as ByteRegex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

// ---------- 基础辅助 ----------

const SITE_BASE: &str = "https://www.jennyhow.com";
const PAGE_SIZE: i64 = 24;

fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go strings.ToLower（简单映射；取全展开首字符对齐）。
fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii() {
                c.to_ascii_lowercase()
            } else {
                c.to_lowercase().next().unwrap_or(c)
            }
        })
        .collect()
}

/// Go: provider.Truncate —— TrimSpace 后按 rune 截断，超出补「...」。
fn truncate_go(s: &str, n: usize) -> String {
    let s = go_trim(s);
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        return s.to_string();
    }
    let mut out: String = chars[..n].iter().collect();
    out.push_str("...");
    out
}

/// Go: provider.DramaID —— source + ":" + TrimSpace(sourceID)。
fn drama_id(source: &str, source_id: &str) -> String {
    format!("{}:{}", source, go_trim(source_id))
}

/// Go: provider.ChapterID —— source:sourceID:chapterKey 各段 TrimSpace。
fn chapter_id(source: &str, source_id: &str, chapter_key: &str) -> String {
    format!("{}:{}:{}", source, go_trim(source_id), go_trim(chapter_key))
}

/// Go: rawEpisode —— n<=0 归 1 的整数字面量 RawMessage。
fn raw_episode(n: i64) -> String {
    if n <= 0 {
        return "1".to_string();
    }
    n.to_string()
}

/// Go strings.Index 的字节版本。
fn bytes_index(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}

/// Go: validNativeCoverURL —— http/https + hostname 非空 + 无 userinfo。
fn valid_native_cover_url(u: &GoUrl) -> bool {
    let host = go_hostname(u);
    (u.scheme == "http" || u.scheme == "https") && !host.is_empty() && u.user.is_none()
}

/// Go url.URL.Hostname()：去端口（IPv6 保留方括号内）。
fn go_hostname(u: &GoUrl) -> String {
    let host = go_lossy(&u.host);
    match host.find(':') {
        None => host,
        Some(_) => {
            if host.contains(']') {
                host
            } else {
                host[..host.find(':').unwrap()].to_string()
            }
        }
    }
}

/// Go string(bytes) 的无效 UTF-8 语义：逐字节替换 U+FFFD（Go accept 区间表）。
fn go_decode_rune(b: &[u8], i: usize) -> (char, usize) {
    let b0 = b[i];
    if b0 < 0x80 {
        return (b0 as char, 1);
    }
    let (need, first_lo, first_hi) = match b0 {
        0xC2..=0xDF => (1, 0x80, 0xBF),
        0xE0 => (2, 0xA0, 0xBF),
        0xE1..=0xEC => (2, 0x80, 0xBF),
        0xED => (2, 0x80, 0x9F),
        0xEE..=0xEF => (2, 0x80, 0xBF),
        0xF0 => (3, 0x90, 0xBF),
        0xF1..=0xF3 => (3, 0x80, 0xBF),
        0xF4 => (3, 0x80, 0x8F),
        _ => return ('\u{FFFD}', 1),
    };
    if i + need >= b.len() {
        return ('\u{FFFD}', 1);
    }
    let mut r = match need {
        1 => (b0 & 0x1F) as u32,
        2 => (b0 & 0x0F) as u32,
        _ => (b0 & 0x07) as u32,
    };
    for k in 1..=need {
        let c = b[i + k];
        let (lo, hi) = if k == 1 {
            (first_lo, first_hi)
        } else {
            (0x80, 0xBF)
        };
        if c < lo || c > hi {
            return ('\u{FFFD}', 1);
        }
        r = (r << 6) | ((c - 0x80) as u32);
    }
    match char::from_u32(r) {
        Some(ch) => (ch, need + 1),
        None => ('\u{FFFD}', 1),
    }
}

fn go_lossy(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let (ch, n) = go_decode_rune(b, i);
        out.push(ch);
        i += n;
    }
    out
}

// ---------- 正则 ----------

fn re_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap())
}

fn re_card_pic() -> &'static ByteRegex {
    static RE: OnceLock<ByteRegex> = OnceLock::new();
    RE.get_or_init(|| {
        ByteRegex::new(
            r##"(?is)<a href="/hanxiaoquan/([0-9]+)\.html"[^>]*title="([^"]*)"[^>]*class="module-item-pic""##,
        )
        .unwrap()
    })
}

fn re_card_img() -> &'static ByteRegex {
    static RE: OnceLock<ByteRegex> = OnceLock::new();
    RE.get_or_init(|| ByteRegex::new(r##"(?is)<img[^>]*data-src="([^"]+)""##).unwrap())
}

fn re_card_text() -> &'static ByteRegex {
    static RE: OnceLock<ByteRegex> = OnceLock::new();
    RE.get_or_init(|| {
        ByteRegex::new(
            r##"(?is)<a href="/hanxiaoquan/[0-9]+\.html"[^>]*class="module-item-title"[^>]*>([^<]*)</a>"##,
        )
        .unwrap()
    })
}

fn re_card_note() -> &'static ByteRegex {
    static RE: OnceLock<ByteRegex> = OnceLock::new();
    RE.get_or_init(|| ByteRegex::new(r#"(?is)class="module-item-text"[^>]*>([^<]*)<"#).unwrap())
}

fn re_info_item() -> &'static ByteRegex {
    static RE: OnceLock<ByteRegex> = OnceLock::new();
    RE.get_or_init(|| {
        ByteRegex::new(
            r#"(?is)<span class="video-info-itemtitle">([^<]*)</span>[\t\n\x0c\r ]*<div class="video-info-item[^"]*">(.*?)</div>"#,
        )
        .unwrap()
    })
}

fn re_line_tab() -> &'static ByteRegex {
    static RE: OnceLock<ByteRegex> = OnceLock::new();
    RE.get_or_init(|| {
        ByteRegex::new(
            r##"(?is)href="#playlist([0-9]+)"[^>]*>[\t\n\x0c\r ]*<i[^>]*></i>[\t\n\x0c\r ]*([^<]+)"##,
        )
        .unwrap()
    })
}

fn re_episodes() -> &'static ByteRegex {
    static RE: OnceLock<ByteRegex> = OnceLock::new();
    RE.get_or_init(|| {
        ByteRegex::new(r#"(?is)<a title="([^"]*)" href="(/play/[0-9]+-[0-9]+-[0-9]+\.html)""#)
            .unwrap()
    })
}

fn re_lead_num() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"([0-9]+)").unwrap())
}

// ---------- 纯函数移植 ----------

/// Go: validHanxiaoquanCategory —— 空串直通；len 按字节（<=8）；
/// 禁字符 |/\\ NUL CR LF；白名单 1-4。
fn valid_hanxiaoquan_category(category: &str) -> bool {
    if category.is_empty() {
        return true;
    }
    if category.len() > 8 {
        return false;
    }
    if category
        .bytes()
        .any(|b| matches!(b, b'|' | b'/' | b'\\' | 0x00 | b'\r' | b'\n'))
    {
        return false;
    }
    matches!(category, "1" | "2" | "3" | "4")
}

/// Go: hanxiaoquanNumericID —— TrimSpace 后非空、字节长 <=12、Atoi>0。
fn hanxiaoquan_numeric_id(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.len() > 12 {
        return false;
    }
    matches!(value.parse::<i64>(), Ok(n) if n > 0)
}

/// Go: hanxiaoquanClean —— 去标签 → UnescapeString → U+3000 转空格 → Fields join。
fn hanxiaoquan_clean(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let stripped = re_tag().replace_all(text, "").to_string();
    let unescaped = unescape_html(&stripped);
    let normalized = unescaped.replace('\u{3000}', " ");
    normalized.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Go: hanxiaoquanFixURL —— 补协议/站点前缀后校验并规范化。
fn hanxiaoquan_fix_url(raw: &str) -> String {
    let trimmed = go_trim(raw);
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate: String = if trimmed.starts_with("//") {
        format!("https:{}", trimmed)
    } else if trimmed.starts_with('/') {
        format!("{}{}", SITE_BASE, trimmed)
    } else {
        trimmed.to_string()
    };
    let parsed = match url_parse(&candidate) {
        Ok(p) => p,
        Err(_) => return String::new(),
    };
    if !valid_native_cover_url(&parsed) {
        return String::new();
    }
    parsed.to_url_string()
}

/// Go: hanxiaoquanPlayURL —— 仅认站内 /play/*.html 页面地址。
fn hanxiaoquan_play_url_impl(href: &str) -> String {
    let trimmed = go_trim(href);
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate: String = if !trimmed.starts_with("http") {
        let no_slash = trimmed.strip_prefix('/').unwrap_or(trimmed);
        format!("{}/{}", SITE_BASE, no_slash)
    } else {
        trimmed.to_string()
    };
    let parsed = match url_parse(&candidate) {
        Ok(p) => p,
        Err(_) => return String::new(),
    };
    if parsed.user.is_some() {
        return String::new();
    }
    let host = go_to_lower(&go_hostname(&parsed));
    if host != "jennyhow.com" && host != "www.jennyhow.com" {
        return String::new();
    }
    // Go: HasSuffix(ToLower(Path), ".html") —— Path 为解码字节，逐 rune 简单映射。
    let path_str = go_lossy(&parsed.path);
    if !go_to_lower(&path_str).ends_with(".html") {
        return String::new();
    }
    // Contains(Path, "/play/") —— ASCII 字面量按原字节匹配。
    if bytes_index(&parsed.path, b"/play/").is_none() {
        return String::new();
    }
    parsed.to_url_string()
}

// ---------- JSON 节点助手 ----------

fn string_node(s: &str) -> Node {
    Node {
        kind: Kind::String,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: s.to_string(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

fn number_node(n: i64) -> Node {
    Node {
        kind: Kind::Number,
        start: 0,
        end: 0,
        bool_val: false,
        num: n as f64,
        lit: n.to_string(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

// ---------- 端口函数 ----------

/// Port of `PortHanxiaoquanValidCategory` (`core/portapi_hanxiaoquan.go:11`).
pub fn port_hanxiaoquan_valid_category(category: String) -> Result<bool, String> {
    Ok(valid_hanxiaoquan_category(&category))
}

/// Port of `PortHanxiaoquanNumericID` (`core/portapi_hanxiaoquan.go:16`).
pub fn port_hanxiaoquan_numeric_id(value: String) -> Result<bool, String> {
    Ok(hanxiaoquan_numeric_id(&value))
}

/// Port of `PortHanxiaoquanClean` (`core/portapi_hanxiaoquan.go:21`).
pub fn port_hanxiaoquan_clean(text: String) -> Result<String, String> {
    Ok(hanxiaoquan_clean(&text))
}

/// Port of `PortHanxiaoquanFixURL` (`core/portapi_hanxiaoquan.go:26`).
pub fn port_hanxiaoquan_fix_url(raw: String) -> Result<String, String> {
    Ok(hanxiaoquan_fix_url(&raw))
}

/// Port of `PortHanxiaoquanParseCards` (`core/portapi_hanxiaoquan.go:31`).
pub fn port_hanxiaoquan_parse_cards(body: String) -> Result<String, String> {
    let bytes = body.as_bytes();
    let mut items: Vec<Drama> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for caps in re_card_pic().captures_iter(bytes) {
        let whole = caps.get(0).unwrap();
        let id = go_lossy(caps.get(1).unwrap().as_bytes());
        let title_raw = go_lossy(caps.get(2).unwrap().as_bytes());
        let mut title = hanxiaoquan_clean(&title_raw);
        if !hanxiaoquan_numeric_id(&id) || seen.contains(&id) {
            continue;
        }
        // Go: chunk = body[match[1]:] 截 600 字节。
        let chunk: &[u8] = if bytes.len() - whole.end() > 600 {
            &bytes[whole.end()..whole.end() + 600]
        } else {
            &bytes[whole.end()..]
        };
        let mut cover = String::new();
        if let Some(cm) = re_card_img().captures(chunk) {
            cover = hanxiaoquan_fix_url(&go_lossy(cm.get(1).unwrap().as_bytes()));
        }
        let mut note = String::new();
        if let Some(nm) = re_card_note().captures(chunk) {
            note = hanxiaoquan_clean(&go_lossy(nm.get(1).unwrap().as_bytes()));
        }
        if title.is_empty()
            && let Some(tm) = re_card_text().captures(chunk)
        {
            title = hanxiaoquan_clean(&go_lossy(tm.get(1).unwrap().as_bytes()));
        }
        if title.is_empty() {
            continue;
        }
        seen.insert(id.clone());
        items.push(Drama {
            vip: None,
            id: drama_id("hanxiaoquan", &id),
            source: "hanxiaoquan".to_string(),
            source_id: id.clone(),
            title: truncate_go(&title, 512),
            name: truncate_go(&title, 512),
            desc: String::new(),
            intro: String::new(),
            cover: Some(string_node(&cover)),
            cover_url: Some(string_node(&cover)),
            cover_url_snake: None,
            image: None,
            image_url: None,
            image_url_snake: None,
            img: None,
            pic: None,
            picture: None,
            poster: None,
            thumb: None,
            thumbnail: None,
            total_episode: None,
            total_episode_snake: None,
            chapter_count: None,
            chapter_count_snake: None,
            episode_count: None,
            episode_count_snake: None,
            total: None,
            episodes: None,
            duration: None,
            channel_name: "韩小圈".to_string(),
            category: String::new(),
            category_name: "韩剧".to_string(),
            category_name_snake: String::new(),
            type_name: String::new(),
            type_name_snake: String::new(),
            sort_name: String::new(),
            sort_name_snake: String::new(),
            remark: truncate_go(&note, 64),
            score: String::new(),
            views: String::new(),
            heat: String::new(),
            online_date: String::new(),
            area: String::new(),
            year: String::new(),
            tags: None,
            actors: None,
            release_status: String::new(),
            content_kind: String::new(),
            sort_metadata: None,
        });
        // Go: if len(items) > 500 { break } —— 追加后判断，上限 501。
        if items.len() > 500 {
            break;
        }
    }
    Ok(format!(
        "[{}]",
        items
            .iter()
            .map(marshal_drama)
            .collect::<Vec<_>>()
            .join(",")
    ))
}

/// Port of `PortHanxiaoquanPageCount` (`core/portapi_hanxiaoquan.go:38`).
pub fn port_hanxiaoquan_page_count(
    body: String,
    category: String,
    page: i64,
    count: i64,
) -> Result<i64, String> {
    // Go: regexp.MustCompile(fmt.Sprintf(`(?is)/hxq/%s-(\d+)\.html`, regexp.QuoteMeta(category)))
    let pattern = format!(r"(?is)/hxq/{}-([0-9]+)\.html", regex::escape(&category));
    let re = Regex::new(&pattern).unwrap();
    let mut max_page = page;
    for caps in re.captures_iter(&body) {
        if let Some(m) = caps.get(1)
            && let Ok(value) = m.as_str().parse::<i64>()
            && value > max_page
            && value < 100000
        {
            max_page = value;
        }
    }
    if max_page > page {
        return Ok(max_page);
    }
    if count >= PAGE_SIZE {
        return Ok(page + 1);
    }
    Ok(page)
}

/// Port of `PortHanxiaoquanInfoFields` (`core/portapi_hanxiaoquan.go:43`).
pub fn port_hanxiaoquan_info_fields(body: String) -> Result<String, String> {
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    for caps in re_info_item().captures_iter(body.as_bytes()) {
        let label_raw = go_lossy(caps.get(1).unwrap().as_bytes());
        // Go: TrimSpace(TrimSuffix(TrimSpace(match[1]), "：")) —— 先去空白，再去一个「：」。
        let mut label = label_raw.trim().to_string();
        if let Some(stripped) = label.strip_suffix('：') {
            label = stripped.to_string();
        }
        let value = hanxiaoquan_clean(&go_lossy(caps.get(2).unwrap().as_bytes()));
        if !label.is_empty() && !value.is_empty() && !fields.contains_key(&label) {
            fields.insert(label, value);
        }
    }
    // Go json.Marshal(map)：键按字典序排列，字符串走 HTML 转义。
    Ok(format!(
        "{{{}}}",
        fields
            .iter()
            .map(|(k, v)| format!("{}:{}", go_quote(k), go_quote(v)))
            .collect::<Vec<_>>()
            .join(",")
    ))
}

/// Port of `PortHanxiaoquanPickPlaylist` (`core/portapi_hanxiaoquan.go:54`).
pub fn port_hanxiaoquan_pick_playlist(body: String) -> Result<String, String> {
    let bytes = body.as_bytes();
    let mut line_names: HashMap<String, String> = HashMap::new();
    for caps in re_line_tab().captures_iter(bytes) {
        // 两个捕获组在正则里必存在（INFALLIBLE：模式固定含两组）。
        let (Some(id_m), Some(name_m)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        let id = go_lossy(id_m.as_bytes());
        let name = go_lossy(name_m.as_bytes()).trim().to_string();
        line_names.insert(id, name);
    }
    let mut line_ids: Vec<String> = line_names.keys().cloned().collect();
    // Go sort.Slice：线路 id 数字感知排序（键唯一，非稳定排序结果确定）。
    line_ids.sort_by(|a, b| {
        let left = a.parse::<i64>();
        let right = b.parse::<i64>();
        match (&left, &right) {
            (Ok(l), Ok(r)) => l.cmp(r),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(_), Err(_)) => a.cmp(b),
        }
    });
    if line_ids.is_empty() {
        line_ids.push(String::new());
    }
    let mut best_name = String::new();
    let mut best: Vec<Chapter> = Vec::new();
    for line_id in &line_ids {
        let mut segment: &[u8] = bytes;
        if !line_id.is_empty() {
            let marker = format!("id=\"playlist{}\"", line_id);
            let Some(start) = bytes_index(bytes, marker.as_bytes()) else {
                continue;
            };
            segment = &bytes[start + marker.len()..];
            if let Some(end) = bytes_index(segment, b"id=\"playlist") {
                segment = &segment[..end];
            } else if let Some(end) = bytes_index(segment, b"class=\"module-footer\"") {
                segment = &segment[..end];
            }
        }
        let mut chapters: Vec<Chapter> = Vec::new();
        let mut seen_path: HashSet<String> = HashSet::new();
        for (index, caps) in re_episodes().captures_iter(segment).enumerate() {
            // 两个捕获组在正则里必存在（INFALLIBLE：模式固定含两组）。
            let (Some(title_m), Some(href_m)) = (caps.get(1), caps.get(2)) else {
                continue;
            };
            let ep_title_raw = go_lossy(title_m.as_bytes());
            let href = go_lossy(href_m.as_bytes());
            let play_url = hanxiaoquan_play_url_impl(&href);
            if play_url.is_empty() || seen_path.contains(&play_url) {
                continue;
            }
            seen_path.insert(play_url.clone());
            let mut order = (index + 1) as i64;
            // Go: reLeadNum.FindString(epTitle) —— 首个 \d+ 匹配。
            if let Some(num) = re_lead_num().captures(&ep_title_raw)
                && let Some(num_m) = num.get(1)
                && let Ok(parsed) = num_m.as_str().parse::<i64>()
                && parsed > 0
                && parsed <= 100000
            {
                order = parsed;
            }
            let mut ep_title = hanxiaoquan_clean(&ep_title_raw);
            if ep_title.is_empty() {
                ep_title = format!("第 {} 集", order);
            }
            chapters.push(Chapter {
                vip: false,
                id: chapter_id("hanxiaoquan", "", &play_url),
                source: "hanxiaoquan".to_string(),
                title: truncate_go(&ep_title, 128),
                video_url: format!("hanxiaoquan-play://{}", play_url),
                current_episode: Some(number_node(order)),
                current_episode_raw: raw_episode(order),
                media_size: 0,
                page_url: play_url,
                referer: format!("{}/", SITE_BASE),
                vertical: None,
            });
        }
        if chapters.len() > best.len() {
            best = chapters;
            best_name = line_names.get(line_id).cloned().unwrap_or_default();
        }
    }
    if best.is_empty() {
        return Err("韩小圈暂无可播放分集".to_string());
    }
    // Go sort.SliceStable：按 Atoi(EpisodeString(i+1)) 升序（Atoi 失败按 0）。
    let mut keyed: Vec<(i64, Chapter)> = best
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let key = episode_string(&c, (i + 1) as i64)
                .parse::<i64>()
                .unwrap_or(0);
            (key, c)
        })
        .collect();
    keyed.sort_by_key(|a| a.0);
    let chapters: Vec<Chapter> = keyed.into_iter().map(|(_, c)| c).collect();
    Ok(format!(
        "{{\"name\":{},\"chapters\":[{}]}}",
        go_quote(&best_name),
        chapters
            .iter()
            .map(marshal_chapter)
            .collect::<Vec<_>>()
            .join(",")
    ))
}

/// Port of `PortHanxiaoquanPlayURL` (`core/portapi_hanxiaoquan.go:64`).
pub fn port_hanxiaoquan_play_url(href: String) -> Result<String, String> {
    Ok(hanxiaoquan_play_url_impl(&href))
}
