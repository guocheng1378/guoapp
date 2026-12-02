//! The Rust port of `core/provider_heitao.go`（黑桃 heitaodj.com 网页短剧源纯函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核对）：
//! - DOM 辅助复刻 provider/webhtml.go：HTMLNodes 栈式 DFS 前序（push LastChild→PrevSibling），
//!   匹配只看 node.Data（文本节点 Data 是文本内容，可能等于 "li"/"a"——复刻此怪癖）；
//!   HTMLText 收集父节点非 script/style 的文本节点，逐个追加后加空格，再 Fields join 单空格；
//! - validHeitaoCategory：空串直通 true；len 按字节（<=6）+ `^[1-9][0-9]{0,17}$`；
//! - heitaoRouteParameters：url.Parse 两入参；ref.Host 非空且与 base.Host 非 EqualFold → 未命中；
//!   path 空 → base.Path；TrimSuffix 各一次（".html" 再 "/"）；键值对 PathUnescape 失败用原值；
//! - 正则 \d 均为 ASCII（[0-9]）；reEpisodeNumber 的 \s 为 Go ASCII 集合 [\t\n\f\r ]；
//! - ReadPlayerConfig：花括号扫描（字符串/转义感知）；json.Unmarshal 错误文案经 go-compat
//!   逐字对齐（顶层错型 core.heitaoPlayerEntry，url 字段错型带字段路径）；
//! - DecryptMediaURL：encrypt 2 先 Std 后 RawStd base64（Go 解码跳过 \r\n），解码失败统一
//!   「黑桃播放地址解码失败」；PathUnescape 为 PathSegment 模式（'+' 不转空格）；
//! - base64 解码按 Go decodeQuantum 语义自写（go-compat 只有编码）。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Chapter, Drama, marshal_any, marshal_chapter, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{GoUrl, Mode, escape, resolve_reference, unescape, url_parse};
use portapi_html_parser_rs::dom::{Arena, ELEMENT_NODE, NodeData, TEXT_NODE};
use portapi_html_parser_rs::parse::parse_with_options;
use portapi_html_parser_rs::tokenizer::{equal_fold, go_lossy};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

// ---------- 基础辅助 ----------

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go strings.ToLower（简单映射；本单元只用于 ASCII 动作名/键/属性值）。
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

// ---------- 正则 ----------

fn re_numeric_id() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^[1-9][0-9]{0,17}$").unwrap())
}

/// reHeitaoEpisodeHref：/index.php/vod/play/id/(\d+)/sid/(\d+)/nid/(\d+)\.html
fn re_episode_href() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)/index\.php/vod/play/id/([0-9]+)/sid/([0-9]+)/nid/([0-9]+)\.html").unwrap()
    })
}

/// reHeitaoPlayerRoute：/index.php/vod/player/id/\d+/nid/(\d+)/sid/(\d+)\.html
fn re_player_route() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)/index\.php/vod/player/id/[0-9]+/nid/([0-9]+)/sid/([0-9]+)\.html").unwrap()
    })
}

/// reHeitaoEpisodeCount：^(\d+)集$
fn re_episode_count() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^([0-9]+)集$").unwrap())
}

/// reHeitaoSearchPage：(?i)/vod/search/page/(\d+)/wd/
fn re_search_page() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)/vod/search/page/([0-9]+)/wd/").unwrap())
}

/// reEpisodeNumber（provider/webhtml.go）：Go \s 为 ASCII 集合 [\t\n\f\r ]。
fn re_episode_number() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)(?:第[\t\n\x0c\r ]*0*([0-9]+)[\t\n\x0c\r ]*(?:集|话|期)",
            r"|(?:更新至|共|全)[\t\n\x0c\r ]*0*([0-9]+)[\t\n\x0c\r ]*(?:集|话|期)",
            r"|(?:episode|ep)[\t\n\x0c\r ]*#?[\t\n\x0c\r ]*0*([0-9]+))"
        ))
        .unwrap()
    })
}

/// Go: provider.episodeIndex —— 命中后取第一个非空且 >0 的分组。
fn episode_index(text: &str, fallback: i64) -> i64 {
    if let Some(caps) = re_episode_number().captures(text) {
        for group in caps.iter().skip(1) {
            let s = match group {
                Some(m) => m.as_str(),
                None => continue,
            };
            if s.is_empty() {
                continue;
            }
            if let Ok(n) = s.parse::<i64>()
                && n > 0
            {
                return n;
            }
        }
    }
    fallback
}

// ---------- base64（Go decodeQuantum 语义） ----------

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

/// Go base64 解码：Std（带 padding）与 RawStd（无 padding）；\r\n 全程跳过。
/// raw=true 对应 RawStdEncoding（'=' 非法）；false 对应 StdEncoding。
fn b64_decode(s: &str, raw: bool) -> Result<Vec<u8>, ()> {
    let chars: Vec<u8> = s.bytes().filter(|&b| b != b'\r' && b != b'\n').collect();
    let n = chars.len();
    let mut out = Vec::with_capacity(n / 4 * 3 + 3);
    let mut i = 0usize;
    while i < n {
        let rem = n - i;
        if rem >= 4 {
            let q = &chars[i..i + 4];
            let eq = q.iter().position(|&c| c == b'=');
            match eq {
                None => {
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    let v2 = b64_val(q[2]).ok_or(())?;
                    let v3 = b64_val(q[3]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                    out.push((v2 << 6) | v3);
                    i += 4;
                }
                Some(2) => {
                    // 「==」结尾：q[3] 必须也是 '='，且必须是输入末尾；Raw 模式 '=' 非法。
                    if raw || q[3] != b'=' || i + 4 != n {
                        return Err(());
                    }
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    i += 4;
                }
                Some(3) => {
                    // 「=」结尾：必须是输入末尾；Raw 模式 '=' 非法。
                    if raw || i + 4 != n {
                        return Err(());
                    }
                    let v0 = b64_val(q[0]).ok_or(())?;
                    let v1 = b64_val(q[1]).ok_or(())?;
                    let v2 = b64_val(q[2]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                    i += 4;
                }
                Some(_) => return Err(()), // '=' 出现在量子前两位
            }
        } else {
            // 末尾不足一个量子：Std 必须报错（缺 padding）；Raw 允许 2/3 字符。
            if !raw {
                return Err(());
            }
            match rem {
                1 => return Err(()),
                2 => {
                    let v0 = b64_val(chars[i]).ok_or(())?;
                    let v1 = b64_val(chars[i + 1]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                }
                3 => {
                    let v0 = b64_val(chars[i]).ok_or(())?;
                    let v1 = b64_val(chars[i + 1]).ok_or(())?;
                    let v2 = b64_val(chars[i + 2]).ok_or(())?;
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                }
                _ => unreachable!(),
            }
            i = n;
        }
    }
    Ok(out)
}

/// Go url.PathUnescape：unescape(s, encodePathSegment)，'+' 不转空格。
fn path_unescape_bytes(s: &[u8]) -> Result<Vec<u8>, ()> {
    unescape(s, Mode::PathSegment)
}

// ---------- DOM 辅助（复刻 provider/webhtml.go） ----------

/// 读取节点属性原始字节（解析器已把键小写化，精确比较即可）。
fn attr_val<'a>(nd: &'a NodeData, name: &str) -> Option<&'a [u8]> {
    nd.attrs
        .iter()
        .find(|a| a.key == name.as_bytes())
        .map(|a| a.val.as_slice())
}

/// Go: provider.HTMLAttr —— 缺失返回 ""。
fn html_attr(arena: &Arena, node: usize, name: &str) -> String {
    match attr_val(arena.get(node), name) {
        Some(v) => go_lossy(v),
        None => String::new(),
    }
}

/// Go: provider.HTMLClass —— class 属性按 Fields 拆分后精确匹配。
fn html_class_nd(nd: &NodeData, name: &str) -> bool {
    match attr_val(nd, "class") {
        Some(v) => go_lossy(v).split_whitespace().any(|w| w == name),
        None => false,
    }
}

/// Go: provider.HTMLNodes —— 栈式 DFS 前序；匹配只看调用方谓词（含 root）。
fn html_nodes(arena: &Arena, root: usize, pred: impl Fn(&NodeData) -> bool) -> Vec<usize> {
    let mut found = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        let nd = arena.get(node);
        if pred(nd) {
            found.push(node);
        }
        let mut child = nd.last_child;
        while let Some(c) = child {
            pending.push(c);
            child = arena.get(c).prev_sibling;
        }
    }
    found
}

/// Go: provider.HTMLFirstClass —— 依次按 class 找第一个匹配节点。
fn html_first_class(arena: &Arena, root: usize, name: &str) -> Option<usize> {
    html_nodes(arena, root, |nd| html_class_nd(nd, name))
        .into_iter()
        .next()
}

/// Go: provider.HTMLText —— 跳过父节点为 script/style 的文本节点，
/// 逐个追加后补空格，最后 Fields join 单空格。
fn html_text(arena: &Arena, root: usize) -> String {
    let mut text = String::new();
    for node in html_nodes(arena, root, |nd| nd.ntype == TEXT_NODE) {
        let nd = arena.get(node);
        if let Some(p) = nd.parent
            && {
                let pd = arena.get(p);
                pd.data == b"script" || pd.data == b"style"
            }
        {
            continue;
        }
        text.push_str(&go_lossy(&nd.data));
        text.push(' ');
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Go: heitaoScriptText —— 直接子节点中的文本节点原样拼接后 TrimSpace。
fn heitao_script_text(arena: &Arena, script: usize) -> String {
    let mut builder = String::new();
    let mut child = arena.get(script).first_child;
    while let Some(c) = child {
        let nd = arena.get(c);
        if nd.ntype == TEXT_NODE {
            builder.push_str(&go_lossy(&nd.data));
        }
        child = nd.next_sibling;
    }
    go_trim(&builder).to_string()
}

// ---------- URL 辅助 ----------

/// Go URL.Hostname()：去端口（保留 IPv6 括号形式）。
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

/// Go: provider.ValidCoverURL —— http/https + hostname 非空 + 无 userinfo。
fn valid_cover_url(u: &GoUrl) -> bool {
    (u.scheme == "http" || u.scheme == "https") && !go_hostname(u).is_empty() && u.user.is_none()
}

/// Go: provider.CoverAddress 的字符串分支（本单元唯一用法）。
fn cover_address_str(value: &str, page_url: &str) -> String {
    let trimmed = go_trim(value);
    if trimmed.is_empty() {
        return String::new();
    }
    let mut address = match url_parse(trimmed) {
        Ok(a) => a,
        Err(_) => return String::new(),
    };
    if let Ok(base) = url_parse(page_url)
        && base.is_abs()
    {
        address = resolve_reference(&base, &address);
    }
    if valid_cover_url(&address) {
        address.to_url_string()
    } else {
        String::new()
    }
}

// ---------- 路由解析 ----------

/// 路由解析结果：动作名 + 键值对（Go map marshal 时按键排序）。
type RouteResult = Option<(String, BTreeMap<String, String>)>;

/// Go: heitao_route_parameters —— maccms 伪静态路由；未命中返回 None，
/// 切片越界（Go panic）以 Err 携带同款文案。
fn heitao_route_parameters(page_url: &str, href: &str) -> Result<RouteResult, String> {
    let base = match url_parse(page_url) {
        Ok(b) => b,
        Err(_) => return Ok(None),
    };
    let ref_url = match url_parse(go_trim(href)) {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    if !ref_url.host.is_empty() && !equal_fold(&go_lossy(&ref_url.host), &go_lossy(&base.host)) {
        return Ok(None);
    }
    let mut path = go_lossy(&ref_url.path);
    if path.is_empty() {
        path = go_lossy(&base.path);
    }
    const MARKER: &str = "/index.php/vod/";
    let index = match path.find(MARKER) {
        Some(i) => i,
        None => return Ok(None),
    };
    // TrimSuffix 各一次：先 ".html" 再 "/"。
    let mut trimmed = path.clone();
    if trimmed.ends_with(".html") {
        trimmed.truncate(trimmed.len() - 5);
    }
    if trimmed.ends_with('/') {
        trimmed.pop();
    }
    let rest = trimmed.strip_prefix(&path[..index + MARKER.len()]);
    let rest = match rest {
        Some(r) => r,
        None => {
            // Go 的 path[index+len(marker):] 在后缀裁剪吃掉 marker 尾部时切片越界
            // panic；对齐 helpers 单元口径：以 Err 携带同款文案（harness 等价比较）。
            let start = index + MARKER.len();
            return Err(format!(
                "runtime error: slice bounds out of range [{start}:{}]",
                trimmed.len()
            ));
        }
    };
    let parts: Vec<&str> = rest.trim_matches('/').split('/').collect();
    if parts.is_empty() || parts[0].is_empty() {
        return Ok(None);
    }
    let action = go_to_lower(parts[0]);
    match action.as_str() {
        "type" | "show" | "detail" | "search" | "play" | "player" => {}
        _ => return Ok(None),
    }
    let mut values = BTreeMap::new();
    let mut i = 1usize;
    while i + 1 < parts.len() {
        let key = go_to_lower(parts[i]);
        if !key.is_empty() {
            let value = match path_unescape_bytes(parts[i + 1].as_bytes()) {
                Ok(v) => go_lossy(&v),
                Err(_) => parts[i + 1].to_string(),
            };
            values.insert(key, value);
        }
        i += 2;
    }
    Ok(Some((action, values)))
}

// ---------- 剧集元数据（ld+json） ----------

#[derive(Default)]
struct SeriesMeta {
    type_: String,
    name: String,
    description: String,
    image: Option<Node>,
}

fn decode_string_simple(node: &Node) -> Result<String, ()> {
    match node.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(node.str_val.clone()),
        _ => Err(()),
    }
}

/// Go json.Unmarshal 到单个 heitaoSeriesMeta（错误仅判成败，不外露文案）。
fn decode_series_meta(node: &Node) -> Result<SeriesMeta, ()> {
    let mut m = SeriesMeta::default();
    match node.kind {
        Kind::Null => Ok(m),
        Kind::Object => {
            for (k, v) in &node.obj {
                match k.as_str() {
                    "@type" => m.type_ = decode_string_simple(v)?,
                    "name" => m.name = decode_string_simple(v)?,
                    "description" => m.description = decode_string_simple(v)?,
                    "image" => m.image = Some(v.clone()),
                    _ => {}
                }
            }
            Ok(m)
        }
        _ => Err(()),
    }
}

/// Go json.Unmarshal 到 []heitaoSeriesMeta。
fn decode_series_list(node: &Node) -> Result<Vec<SeriesMeta>, ()> {
    match node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => node.arr.iter().map(decode_series_meta).collect(),
        _ => Err(()),
    }
}

fn marshal_series_meta(m: &SeriesMeta) -> String {
    let image = m
        .image
        .as_ref()
        .map(marshal_any)
        .unwrap_or_else(|| "null".to_string());
    format!(
        "{{\"@type\":{},\"name\":{},\"description\":{},\"image\":{}}}",
        go_quote(&m.type_),
        go_quote(&m.name),
        go_quote(&m.description),
        image
    )
}

/// Go: heitaoSeriesMetadata —— 扫 script[type 含 ld+json]，先数组后单对象。
fn heitao_series_metadata(arena: &Arena, doc: usize) -> SeriesMeta {
    let scripts = html_nodes(arena, doc, |nd| {
        nd.ntype == ELEMENT_NODE
            && nd.data == b"script"
            && match attr_val(nd, "type") {
                Some(t) => go_to_lower(&go_lossy(t)).contains("ld+json"),
                None => false,
            }
    });
    for script in scripts {
        let text = heitao_script_text(arena, script);
        if text.is_empty() {
            continue;
        }
        let Ok(node) = parse(text.as_bytes()) else {
            continue;
        };
        if let Ok(list) = decode_series_list(&node) {
            for item in list {
                if equal_fold(&item.type_, "TVSeries") {
                    return item;
                }
            }
            continue;
        }
        if let Ok(single) = decode_series_meta(&node)
            && equal_fold(&single.type_, "TVSeries")
        {
            return single;
        }
    }
    SeriesMeta::default()
}

// ---------- 分集序数 ----------

/// Go: rawEpisode —— n<=0 归 1，RawMessage 数字字面量。
fn raw_episode(n: i64) -> String {
    if n <= 0 {
        return "1".to_string();
    }
    n.to_string()
}

/// Go: chapterEpisodeNumber —— CurrentEpisode 数字 → 字符串 → Title 逐级回退。
pub fn chapter_episode_number(c: &Chapter, fallback: i64) -> i64 {
    if !c.current_episode_raw.is_empty() && c.current_episode_raw != "null" {
        if let Ok(n) = c.current_episode_raw.parse::<i64>()
            && n > 0
        {
            return n;
        }
        if let Ok(node) = parse(c.current_episode_raw.as_bytes())
            && node.kind == Kind::String
        {
            return episode_index(&node.str_val, fallback);
        }
    }
    episode_index(&c.title, fallback)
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

/// Port of `PortHeitaoValidCategory` (`core/portapi_heitao.go:20`).
pub fn port_heitao_valid_category(category: String) -> Result<bool, String> {
    if category.is_empty() {
        return Ok(true);
    }
    // len 按字节（Go string 长度），再校验纯数字 ID。
    Ok(category.len() <= 6 && re_numeric_id().is_match(&category))
}

/// Port of `PortHeitaoRouteParameters` (`core/portapi_heitao.go:31`).
pub fn port_heitao_route_parameters(page_url: String, href: String) -> Result<String, String> {
    let out = match heitao_route_parameters(&page_url, &href)? {
        None => "{\"ok\":false,\"action\":\"\",\"params\":{}}".to_string(),
        Some((action, values)) => {
            let params: Vec<String> = values
                .iter()
                .map(|(k, v)| format!("{}:{}", go_quote(k), go_quote(v)))
                .collect();
            format!(
                "{{\"ok\":true,\"action\":{},\"params\":{{{}}}}}",
                go_quote(&action),
                params.join(",")
            )
        }
    };
    Ok(out)
}

/// Port of `PortHeitaoSeriesMetadata` (`core/portapi_heitao.go:42`).
pub fn port_heitao_series_metadata(src: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(src.into_bytes(), true) else {
        return Ok(marshal_series_meta(&SeriesMeta::default()));
    };
    let meta = heitao_series_metadata(&parser.arena, parser.doc);
    Ok(marshal_series_meta(&meta))
}

/// Port of `PortHeitaoCategoryName` (`core/portapi_heitao.go:49`).
pub fn port_heitao_category_name(src: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(src.into_bytes(), true) else {
        return Ok(String::new());
    };
    let arena = &parser.arena;
    // 注意：谓词只看 node.Data，文本节点内容恰为 "li" 也会命中（Go 同款怪癖），
    // 但其 HTMLText 为空串，不会误返回。
    for node in html_nodes(arena, parser.doc, |nd| nd.data == b"li") {
        let text = go_trim(&html_text(arena, node)).to_string();
        if let Some(name) = text.strip_prefix("分类：") {
            let name = go_trim(name);
            if !name.is_empty() {
                return Ok(name.to_string());
            }
        }
    }
    Ok(String::new())
}

/// Port of `PortHeitaoTags` (`core/portapi_heitao.go:54`).
pub fn port_heitao_tags(src: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(src.into_bytes(), true) else {
        return Ok("null".to_string());
    };
    let arena = &parser.arena;
    let Some(block) = html_first_class(arena, parser.doc, "detail-tags") else {
        return Ok("null".to_string());
    };
    let mut tags: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for anchor in html_nodes(arena, block, |nd| nd.data == b"a") {
        let value = go_trim(&html_text(arena, anchor)).to_string();
        if value.is_empty() || value.chars().count() > 48 || seen.contains(&value) {
            continue;
        }
        seen.insert(value.clone());
        tags.push(value);
        if tags.len() >= 32 {
            break;
        }
    }
    Ok(format!(
        "[{}]",
        tags.iter()
            .map(|t| go_quote(t))
            .collect::<Vec<_>>()
            .join(",")
    ))
}

/// Go: heitaoEpisodeCount —— `^(\d+)集$`，1..=100000 之外归 0。
fn heitao_episode_count(remark: &str) -> i64 {
    let Some(caps) = re_episode_count().captures(go_trim(remark)) else {
        return 0;
    };
    let digits = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    match digits.parse::<i64>() {
        Ok(v) if (1..=100000).contains(&v) => v,
        _ => 0,
    }
}

/// Port of `PortHeitaoEpisodeCount` (`core/portapi_heitao.go:61`).
pub fn port_heitao_episode_count(remark: String) -> Result<i64, String> {
    Ok(heitao_episode_count(&remark))
}

/// Port of `PortHeitaoParseCards` (`core/portapi_heitao.go:66`).
pub fn port_heitao_parse_cards(src: String, page_url: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(src.into_bytes(), true) else {
        return Ok("[]".to_string());
    };
    let arena = &parser.arena;
    let mut items: Vec<Drama> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for card in html_nodes(arena, parser.doc, |nd| {
        nd.data == b"a" && html_class_nd(nd, "thumb")
    }) {
        let href = html_attr(arena, card, "href");
        let Some((action, values)) = heitao_route_parameters(&page_url, &href)? else {
            continue;
        };
        let id = values.get("id").cloned().unwrap_or_default();
        if action != "detail" || !re_numeric_id().is_match(&id) || seen.contains(&id) {
            continue;
        }
        let mut title = go_trim(&html_attr(arena, card, "title")).to_string();
        let images = html_nodes(arena, card, |nd| nd.data == b"img");
        for image in &images {
            if title.is_empty() {
                title = go_trim(&html_attr(arena, *image, "alt")).to_string();
            }
            if !title.is_empty() {
                break;
            }
        }
        if title.is_empty() {
            title = go_trim(&html_text(arena, card)).to_string();
        }
        if title.is_empty() {
            continue;
        }
        seen.insert(id.clone());
        let mut cover = String::new();
        for image in &images {
            for attribute in ["src", "data-src", "data-original"] {
                let address = cover_address_str(&html_attr(arena, *image, attribute), &page_url);
                if !address.is_empty() {
                    cover = address;
                    break;
                }
            }
            if !cover.is_empty() {
                break;
            }
        }
        let mut remark = String::new();
        if let Some(label) = html_first_class(arena, card, "label") {
            remark = truncate_go(&html_text(arena, label), 64);
        }
        let count = heitao_episode_count(&remark);
        let mut drama = Drama {
            vip: None,
            id: format!("heitao:{}", go_trim(&id)),
            source: "heitao".to_string(),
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
            channel_name: "黑桃".to_string(),
            category: String::new(),
            category_name: "短剧".to_string(),
            category_name_snake: String::new(),
            type_name: String::new(),
            type_name_snake: String::new(),
            sort_name: String::new(),
            sort_name_snake: String::new(),
            remark,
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
        };
        if count > 0 {
            drama.total_episode = Some(number_node(count));
            drama.episode_count = Some(number_node(count));
        }
        items.push(drama);
        if items.len() >= 500 {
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

/// Port of `PortHeitaoPageCount` (`core/portapi_heitao.go:73`).
pub fn port_heitao_page_count(
    src: String,
    page_url: String,
    category: String,
    query: String,
    page: i64,
) -> Result<i64, String> {
    let Ok(parser) = parse_with_options(src.into_bytes(), true) else {
        return Ok(page);
    };
    let arena = &parser.arena;
    let mut pages = page;
    for anchor in html_nodes(arena, parser.doc, |nd| nd.data == b"a") {
        let href = html_attr(arena, anchor, "href");
        let value = if !query.is_empty() {
            match re_search_page().captures(&href) {
                Some(c) => c.get(1).map(|m| m.as_str()).unwrap_or("").to_string(),
                None => String::new(),
            }
        } else {
            match heitao_route_parameters(&page_url, &href)? {
                Some((action, values))
                    if (action == "show" || action == "type")
                        && values.get("id").map(|s| s.as_str()) == Some(category.as_str()) =>
                {
                    values.get("page").cloned().unwrap_or_default()
                }
                _ => String::new(),
            }
        };
        if let Ok(number) = value.parse::<i64>()
            && number > pages
            && number < 100000
        {
            pages = number;
        }
    }
    Ok(pages)
}

/// Port of `PortHeitaoCatalogAddress` (`core/portapi_heitao.go:78`).
pub fn port_heitao_catalog_address(
    site: String,
    page: i64,
    category: String,
    query: String,
) -> Result<String, String> {
    if !query.is_empty() {
        let escaped = escape(query.as_bytes(), Mode::PathSegment);
        if page <= 1 {
            return Ok(format!("{site}/index.php/vod/search/wd/{escaped}.html"));
        }
        return Ok(format!(
            "{site}/index.php/vod/search/page/{page}/wd/{escaped}.html"
        ));
    }
    let mut show = format!("{site}/index.php/vod/show");
    if !category.is_empty() {
        show.push_str(&format!("/id/{category}"));
    }
    if page <= 1 {
        return Ok(format!("{show}.html"));
    }
    Ok(format!("{show}/page/{page}.html"))
}

/// Port of `PortHeitaoChapters` (`core/portapi_heitao.go:83`).
pub fn port_heitao_chapters(
    src: String,
    site: String,
    source_id: String,
) -> Result<String, String> {
    let Ok(parser) = parse_with_options(src.into_bytes(), true) else {
        return Ok("[]".to_string());
    };
    let arena = &parser.arena;
    #[derive(Clone)]
    struct Episode {
        sid: i64,
        nid: i64,
        title: String,
    }
    let mut groups: HashMap<i64, Vec<Episode>> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    for anchor in html_nodes(arena, parser.doc, |nd| nd.data == b"a") {
        let href = html_attr(arena, anchor, "href");
        let Some(caps) = re_episode_href().captures(&href) else {
            continue;
        };
        let m1 = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if m1 != source_id {
            continue;
        }
        let sid: i64 = match caps.get(2).and_then(|m| m.as_str().parse().ok()) {
            Some(v) => v,
            None => continue,
        };
        let nid: i64 = match caps.get(3).and_then(|m| m.as_str().parse().ok()) {
            Some(v) => v,
            None => continue,
        };
        if sid < 1 || nid < 1 {
            continue;
        }
        let key = format!("{sid}:{nid}");
        if seen.contains(&key) {
            continue;
        }
        seen.insert(key);
        let mut title = go_trim(&html_text(arena, anchor)).to_string();
        if title.is_empty() {
            title = format!("第 {nid} 集");
        }
        groups
            .entry(sid)
            .or_default()
            .push(Episode { sid, nid, title });
    }
    // 选最大组；并列取最小 sid（Go map 随机序但结果确定）。
    let mut best: Vec<Episode> = Vec::new();
    let mut best_sid = 0i64;
    for (sid, items) in &groups {
        if items.len() > best.len()
            || (items.len() == best.len() && (best_sid == 0 || *sid < best_sid))
        {
            best = items.to_vec();
            best_sid = *sid;
        }
    }
    let mut chapters: Vec<(i64, Chapter)> = Vec::with_capacity(best.len());
    for (i, item) in best.iter().enumerate() {
        let key = format!("{}:{}", item.sid, item.nid);
        let c = Chapter {
            id: format!("heitao:{}:{}", go_trim(&source_id), key),
            source: "heitao".to_string(),
            title: truncate_go(&item.title, 128),
            current_episode_raw: raw_episode(item.nid),
            video_url: format!("heitao-player://{key}"),
            page_url: format!(
                "{}/index.php/vod/player/id/{}/nid/{}/sid/{}.html",
                site, source_id, item.nid, item.sid
            ),
            referer: format!("{site}/"),
            ..Chapter::default()
        };
        chapters.push((chapter_episode_number(&c, (i + 1) as i64), c));
    }
    // sortProviderChapters：稳定排序，episode 序数优先，再按 ID 字典序。
    chapters.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    Ok(format!(
        "[{}]",
        chapters
            .iter()
            .map(|(_, c)| marshal_chapter(c))
            .collect::<Vec<_>>()
            .join(",")
    ))
}

/// Port of `PortHeitaoSeparateEpisode` (`core/portapi_heitao.go:96`).
pub fn port_heitao_separate_episode(key: String) -> Result<String, String> {
    let parts: Vec<&str> = key.split(':').collect();
    let (sid, nid, ok) = if parts.len() != 2 {
        (0, 0, false)
    } else {
        match (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
            (Ok(s), Ok(n)) if s >= 1 && n >= 1 => (s, n, true),
            _ => (0, 0, false),
        }
    };
    Ok(format!("{{\"sid\":{sid},\"nid\":{nid},\"ok\":{ok}}}"))
}

/// Port of `PortHeitaoPlayerID` (`core/portapi_heitao.go:103`).
pub fn port_heitao_player_id(raw: String) -> Result<String, String> {
    let (sid, nid, ok) = match re_player_route().captures(&raw) {
        Some(caps) => {
            let nid: i64 = caps
                .get(1)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let sid: i64 = caps
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            if nid >= 1 && sid >= 1 {
                (sid, nid, true)
            } else {
                (0, 0, false)
            }
        }
        None => (0, 0, false),
    };
    Ok(format!("{{\"sid\":{sid},\"nid\":{nid},\"ok\":{ok}}}"))
}

struct PlayerEntry {
    url: String,
    encrypt: Option<Node>,
}

/// Go json.Unmarshal 到 heitaoPlayerEntry：错误文案逐字对齐。
fn decode_player_entry(node: &Node) -> Result<PlayerEntry, String> {
    match node.kind {
        Kind::Null => Ok(PlayerEntry {
            url: String::new(),
            encrypt: None,
        }),
        Kind::Object => {
            let mut e = PlayerEntry {
                url: String::new(),
                encrypt: None,
            };
            for (k, v) in &node.obj {
                match k.as_str() {
                    "url" => {
                        e.url = match v.kind {
                            Kind::Null => String::new(),
                            Kind::String => v.str_val.clone(),
                            // Go 对 string 字段的数字错型不带字面量（实测 go1.27）。
                            _ => {
                                return Err(format!(
                                    "json: cannot unmarshal {} into Go struct field heitaoPlayerEntry.url of type string",
                                    v.kind.name()
                                ));
                            }
                        }
                    }
                    "encrypt" => e.encrypt = Some(v.clone()),
                    _ => {}
                }
            }
            Ok(e)
        }
        _ => Err(go_compat::gostruct::err_top(node, "core.heitaoPlayerEntry")),
    }
}

/// Port of `PortHeitaoReadPlayerConfig` (`core/portapi_heitao.go:110`).
pub fn port_heitao_read_player_config(body: String) -> Result<String, String> {
    let index = match body.find("player_aaaa") {
        Some(i) => i,
        None => return Err("黑桃播放器未返回配置".to_string()),
    };
    let text = &body[index..];
    let open = match text.find('{') {
        Some(i) => i,
        None => return Err("黑桃播放器配置无效".to_string()),
    };
    // 花括号扫描（字符串/转义感知），字节级与 Go 一致（ASCII 定界符不落多字节序列内部）。
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut end: Option<usize> = None;
    'scan: for (i, &value) in bytes.iter().enumerate().skip(open) {
        if in_string {
            if escaped {
                escaped = false;
                continue;
            }
            if value == b'\\' {
                escaped = true;
                continue;
            }
            if value == b'"' {
                in_string = false;
            }
            continue;
        }
        match value {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break 'scan;
                }
            }
            _ => {}
        }
    }
    let Some(end) = end else {
        return Err("黑桃播放器配置不完整".to_string());
    };
    let slice = &text[open..end + 1];
    let node = parse(slice.as_bytes()).map_err(|e| format!("黑桃播放器配置解析失败：{e}"))?;
    let entry = decode_player_entry(&node).map_err(|e| format!("黑桃播放器配置解析失败：{e}"))?;
    if go_trim(&entry.url).is_empty() {
        return Err("黑桃该集暂无可用播放地址".to_string());
    }
    let encrypt = entry
        .encrypt
        .as_ref()
        .map(marshal_any)
        .unwrap_or_else(|| "null".to_string());
    Ok(format!(
        "{{\"url\":{},\"encrypt\":{}}}",
        go_quote(&entry.url),
        encrypt
    ))
}

/// Port of `PortHeitaoDecryptMediaURL` (`core/portapi_heitao.go:123`).
pub fn port_heitao_decrypt_media_url(raw: String, encrypt: i64) -> Result<String, String> {
    let raw = go_trim(&raw);
    const DECODE_ERR: &str = "黑桃播放地址解码失败";
    match encrypt {
        0 => Ok(raw.to_string()),
        1 => match path_unescape_bytes(raw.as_bytes()) {
            Ok(v) => Ok(go_lossy(&v)),
            Err(_) => Err(DECODE_ERR.to_string()),
        },
        2 => {
            let decoded = match b64_decode(raw, false).or_else(|()| b64_decode(raw, true)) {
                Ok(d) => d,
                Err(_) => return Err(DECODE_ERR.to_string()),
            };
            match path_unescape_bytes(&decoded) {
                Ok(v) => Ok(go_lossy(&v)),
                Err(_) => Err(DECODE_ERR.to_string()),
            }
        }
        _ => Err("黑桃播放地址加密方式暂不支持".to_string()),
    }
}
