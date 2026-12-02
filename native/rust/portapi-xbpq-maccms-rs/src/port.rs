// 第 63 单元：core/provider_xbpq_maccms.go MacCMS 模板家族解析纯函数集群。
// 覆盖：详情候选/标题清理/SEO 尾巴/简介/封面（DOM 三级链）/分类 CSV/播放页
// player_data 提取与 encrypt 0/1/2 解密/JS escape 还原/iframe base64 直链。
// SourceIDFromURL/NormalizePlaybackURL/DecodeUnicode 已随第 16 单元迁移，不重复。
// resolveMaccmsCloudParse 依赖网络按范围跳过。
//
// DOM 复用第 22 单元 portapi-html-parser-rs 的 Arena DOM（heitao 先例）；
// 封面地址解析复用第 7 单元 portapi-helpers-rs 的 port_cover_address；
// QueryUnescape / base64 / JSON 数字语义走 go-compat。

use go_compat::gocover::query_unescape;
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::go_f64_to_i64;
use portapi_html_parser_rs::dom::{Arena, NodeData, TEXT_NODE};
use portapi_html_parser_rs::parse::parse_with_options;
use portapi_html_parser_rs::tokenizer::{equal_fold, go_lossy};
use regex::Regex;
use std::sync::OnceLock;

// ---------- 基础辅助 ----------

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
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

// ---------- base64（Go StdEncoding 严格语义，自 drpy-source 单元复制） ----------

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

/// Go base64.StdEncoding.DecodeString：decodeQuantum 逐行移植。
/// Err 携带 CorruptInputError 的原始偏移；填充量子之后若还有非换行字节
/// （含再一个 '='），按 trailing garbage 报错。
fn b64_decode_strict(src: &[u8]) -> Result<Vec<u8>, usize> {
    let mut out: Vec<u8> = Vec::with_capacity(src.len() / 4 * 3 + 3);
    if src.is_empty() {
        return Ok(out);
    }
    let mut si = 0usize;
    while si < src.len() {
        let mut dbuf = [0u8; 4];
        let mut dlen = 4usize;
        let mut j = 0usize;
        let mut trailing: Option<usize> = None;
        while j < 4 {
            if src.len() == si {
                return Err(si - j);
            }
            let in_byte = src[si];
            si += 1;
            if let Some(v) = b64_val(in_byte) {
                dbuf[j] = v;
                j += 1;
                continue;
            }
            if in_byte == b'\n' || in_byte == b'\r' {
                continue;
            }
            if in_byte != b'=' {
                return Err(si - 1);
            }
            match j {
                0 | 1 => return Err(si - 1),
                2 => {
                    while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                        si += 1;
                    }
                    if si == src.len() {
                        return Err(src.len());
                    }
                    if src[si] != b'=' {
                        return Err(si - 1);
                    }
                    si += 1;
                }
                _ => {}
            }
            while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                si += 1;
            }
            if si < src.len() {
                trailing = Some(si);
            }
            dlen = j;
            break;
        }
        let val = (dbuf[0] as u32) << 18
            | (dbuf[1] as u32) << 12
            | (dbuf[2] as u32) << 6
            | dbuf[3] as u32;
        let bytes = [(val >> 16) as u8, (val >> 8) as u8, val as u8];
        out.extend_from_slice(&bytes[..dlen - 1]);
        if let Some(offset) = trailing {
            return Err(offset);
        }
    }
    Ok(out)
}

// ---------- 正则表 ----------

fn style_background() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)background(?:-image)?\s*:\s*url\(\s*['"]?([^'")]+)"#).unwrap()
    })
}

fn player_data_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)player_(?:aaaa|data)\s*=\s*(\{.*?\})\s*(?:</script>|;|$)").unwrap()
    })
}

fn player_url_field_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)"url"\s*:\s*"([^"]+)""#).unwrap())
}

fn encrypt_field_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)"encrypt"\s*:\s*"?([0-9])"?"#).unwrap())
}

fn dollar_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)\$\.url\s*=\s*"([^"]+)""#).unwrap())
}

fn url_media_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)"url"\s*:\s*"([^"]+\.(?:m3u8|mp4)[^"]*)""#).unwrap())
}

fn bare_media_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)(https?://[^\s"'<>]+\.(?:m3u8|mp4)[^\s"'<>]*)"#).unwrap())
}

fn iframe_base64_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?is)<iframe[^>]*?[?&]url=([A-Za-z0-9+/]{20,}={0,2})"#).unwrap()
    })
}

fn js_unicode_escape_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)%u([0-9a-f]{4})").unwrap())
}

// ---------- DOM 辅助（复刻 provider/webhtml.go，heitao 单元同款） ----------

fn attr_val<'a>(nd: &'a NodeData, name: &str) -> Option<&'a [u8]> {
    nd.attrs
        .iter()
        .find(|a| a.key == name.as_bytes())
        .map(|a| a.val.as_slice())
}

fn html_attr(arena: &Arena, node: usize, name: &str) -> String {
    match attr_val(arena.get(node), name) {
        Some(v) => go_lossy(v),
        None => String::new(),
    }
}

fn html_class_nd(nd: &NodeData, name: &str) -> bool {
    match attr_val(nd, "class") {
        Some(v) => go_lossy(v).split_whitespace().any(|w| w == name),
        None => false,
    }
}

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

fn html_first_class(arena: &Arena, root: usize, name: &str) -> Option<usize> {
    html_nodes(arena, root, |nd| html_class_nd(nd, name))
        .into_iter()
        .next()
}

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

/// 封面地址解析：属性值按 JSON 字符串喂给 helpers crate 的 CoverAddress
/// （Go 侧 providerCoverAddress(attr, pageURL)，attr 是 string → any）。
fn cover_address_str(value: &str, page_url: &str) -> String {
    let json_value = go_quote(value);
    portapi_helpers_rs::port::port_cover_address(json_value, page_url.to_string())
        .unwrap_or_default()
}

// ---------- 标题清理 ----------

/// 详情标题常见的 SEO 尾巴，逐个剥掉。
const TITLE_SUFFIXES: [&str; 8] = [
    "在线观看",
    "免费观看",
    "高清完整版",
    "完整版",
    "全集",
    "在线播放",
    "高清",
    "免费",
];

/// Go: maccmsTitleTailIsSeo —— 分隔符后的尾巴像 SEO 词才把正题一起截掉。
fn maccms_title_tail_is_seo(tail: &str) -> bool {
    let tail = go_trim(tail);
    if tail.is_empty() {
        return true;
    }
    for marker in [
        "短剧",
        "全集",
        "在线观看",
        "免费",
        "高清",
        "完整版",
        "视频",
        "剧场",
        "影院",
        "网",
    ] {
        if tail.contains(marker) {
            return true;
        }
    }
    false
}

/// Go: maccmsCleanTitle —— 去站名分隔符尾巴与 SEO 后缀，保留正题。
fn maccms_clean_title(raw: &str) -> String {
    let mut text = go_trim(raw).to_string();
    if text.is_empty() {
        return String::new();
    }
    if let Some((cut, _)) = text.split_once(" - ") {
        text = go_trim(cut).to_string();
    }
    if let Some((cut, _)) = text.split_once(" _ ") {
        text = go_trim(cut).to_string();
    }
    for separator in ["-", "_", "|"] {
        while let Some(idx) = text.find(separator) {
            let head = go_trim(&text[..idx]).to_string();
            let tail = &text[idx + separator.len()..];
            if !maccms_title_tail_is_seo(tail) {
                break;
            }
            text = head;
        }
    }
    loop {
        let mut changed = false;
        for suffix in TITLE_SUFFIXES {
            if text.ends_with(suffix) && text.len() > suffix.len() {
                text = go_trim(text.strip_suffix(suffix).unwrap()).to_string();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let text = text
        .trim_matches(|c| c == '-' || c == '_' || c == '|' || c == '·' || c == '—' || c == ' ')
        .to_string();
    if text.is_empty() {
        return go_trim(raw).to_string();
    }
    text
}

// ---------- 详情页 DOM 解析 ----------

/// Go: maccmsDetailTitle —— 模板类名找标题，退回 <title>。
fn maccms_detail_title_impl(arena: &Arena, doc: usize) -> String {
    for name in [
        "module-info-heading",
        "detail-title",
        "video-info-title",
        "page-title",
    ] {
        if let Some(node) = html_first_class(arena, doc, name) {
            let text = html_text(arena, node);
            if !text.is_empty() {
                return maccms_clean_title(&text);
            }
        }
    }
    let nodes = html_nodes(arena, doc, |nd| nd.data == b"title");
    if !nodes.is_empty() {
        return maccms_clean_title(&html_text(arena, nodes[0]));
    }
    String::new()
}

/// Go: maccmsDetailIntro —— 模板类名找简介，退回 meta description。
fn maccms_detail_intro_impl(arena: &Arena, doc: usize) -> String {
    for name in [
        "module-info-introduction-content",
        "detail-content",
        "video-info-content",
        "introduction_introEllipsis",
    ] {
        if let Some(node) = html_first_class(arena, doc, name) {
            let text = html_text(arena, node);
            if !text.is_empty() {
                return truncate_go(&text, 2000);
            }
        }
    }
    for meta in html_nodes(arena, doc, |nd| nd.data == b"meta") {
        if equal_fold(&html_attr(arena, meta, "name"), "description") {
            let content = go_trim(&html_attr(arena, meta, "content")).to_string();
            if !content.is_empty() {
                return truncate_go(&content, 2000);
            }
        }
    }
    String::new()
}

/// Go: maccmsStyleCover —— style 里的 background(-image): url(...)。
fn maccms_style_cover_impl(style: &str, page_url: &str) -> String {
    if style.is_empty() {
        return String::new();
    }
    if let Some(caps) = style_background().captures(style) {
        return cover_address_str(caps.get(1).unwrap().as_str(), page_url);
    }
    String::new()
}

/// Go: maccmsCardCover —— 卡片节点提取封面：img 懒加载属性优先，
/// myui 模板的 style="background: url(...)" 兜底。
fn maccms_card_cover_impl(arena: &Arena, card: usize, page_url: &str) -> String {
    for image in html_nodes(arena, card, |nd| nd.data == b"img") {
        for attribute in ["data-original", "data-src", "src"] {
            let address = cover_address_str(&html_attr(arena, image, attribute), page_url);
            if !address.is_empty() {
                return address;
            }
        }
        let address = maccms_style_cover_impl(&html_attr(arena, image, "style"), page_url);
        if !address.is_empty() {
            return address;
        }
    }
    for anchor in html_nodes(arena, card, |nd| nd.data == b"a") {
        for attribute in ["data-original", "data-src"] {
            let address = cover_address_str(&html_attr(arena, anchor, attribute), page_url);
            if !address.is_empty() {
                return address;
            }
        }
        let address = maccms_style_cover_impl(&html_attr(arena, anchor, "style"), page_url);
        if !address.is_empty() {
            return address;
        }
    }
    String::new()
}

/// Go: maccmsDetailCover —— 模板类名找封面，退回全页第一张 img。
fn maccms_detail_cover_impl(arena: &Arena, doc: usize, page_url: &str) -> String {
    for name in ["module-item-pic", "detail-pic", "video-info-pic", "pic"] {
        for node in html_nodes(arena, doc, |nd| html_class_nd(nd, name)) {
            let address = maccms_card_cover_impl(arena, node, page_url);
            if !address.is_empty() {
                return address;
            }
        }
    }
    for image in html_nodes(arena, doc, |nd| nd.data == b"img") {
        for attribute in ["data-original", "data-src", "src"] {
            let address = cover_address_str(&html_attr(arena, image, attribute), page_url);
            if !address.is_empty() {
                return address;
            }
        }
    }
    String::new()
}

/// Go: maccmsDetailCategory —— 详情页标签区提取分类（CSV 拼接）。
fn maccms_detail_category_impl(arena: &Arena, doc: usize) -> String {
    for name in ["module-info-tag-link", "detail-tag", "video-info-actor"] {
        let nodes = html_nodes(arena, doc, |nd| html_class_nd(nd, name));
        if !nodes.is_empty() {
            let mut parts: Vec<String> = Vec::new();
            for anchor in html_nodes(arena, nodes[0], |nd| nd.data == b"a") {
                let text = html_text(arena, anchor);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
            if !parts.is_empty() {
                return parts.join(", ");
            }
        }
    }
    String::new()
}

// ---------- 播放页 player_data 提取 ----------

/// Go: maccmsDecryptPlayerURL —— player.js 的 encrypt 0/1/2 处理。
fn maccms_decrypt_player_url_impl(raw: &str, encrypt: &str) -> String {
    match encrypt {
        "1" => maccms_unescape_js_impl(raw),
        "2" => {
            if let Ok(decoded) = b64_decode_strict(raw.as_bytes()) {
                return maccms_unescape_js_impl(&go_lossy(&decoded));
            }
            // qqys01 式变体：base64 之外还外套一层 urlencode。
            if raw.contains('%')
                && let Ok(unescaped) = query_unescape(raw)
                && unescaped != raw
                && let Ok(decoded) = b64_decode_strict(unescaped.as_bytes())
            {
                return maccms_unescape_js_impl(&go_lossy(&decoded));
            }
            raw.to_string()
        }
        _ => raw.to_string(),
    }
}

/// Go: maccmsUnescapeJS —— 先解 %uXXXX 再解 %XX（JS escape() 语义）。
fn maccms_unescape_js_impl(value: &str) -> String {
    if !value.contains('%') {
        return value.to_string();
    }
    let mut value = value.to_string();
    if value.to_lowercase().contains("%u") {
        value = js_unicode_escape_re()
            .replace_all(&value, |caps: &regex::Captures| {
                let m = caps.get(0).unwrap().as_str();
                match u32::from_str_radix(&m[2..], 16) {
                    // Go string(rune(n))：代理区等无效码点落 \uFFFD。
                    Ok(n) => char::from_u32(n).unwrap_or('\u{FFFD}').to_string(),
                    Err(_) => m.to_string(),
                }
            })
            .to_string();
    }
    if let Ok(unescaped) = query_unescape(&value) {
        return unescaped;
    }
    value
}

/// Go: maccmsIframeBase64URL —— iframe src 的 base64 参数解直链。
fn maccms_iframe_base64_url_impl(body: &str) -> String {
    let Some(caps) = iframe_base64_re().captures(body) else {
        return String::new();
    };
    let m = caps.get(1).unwrap().as_str();
    let decoded = match b64_decode_strict(m.as_bytes()) {
        Ok(d) => Some(d),
        Err(_) => {
            let padded = format!("{}{}", m, "=".repeat((4 - m.len() % 4) % 4));
            if padded != m {
                b64_decode_strict(padded.as_bytes()).ok()
            } else {
                None
            }
        }
    };
    let Some(decoded) = decoded else {
        return String::new();
    };
    for candidate in go_lossy(&decoded).split(',') {
        let candidate = go_trim(candidate);
        if candidate.to_lowercase().starts_with("http") {
            return candidate.to_string();
        }
    }
    String::new()
}

/// JSON 树里是否有溢出 float64 的数字（Go Unmarshal 会整体报错）。
fn node_has_infinite_number(node: &Node) -> bool {
    if node.kind == Kind::Number && node.num.is_infinite() {
        return true;
    }
    for child in &node.arr {
        if node_has_infinite_number(child) {
            return true;
        }
    }
    for (_, child) in &node.obj {
        if node_has_infinite_number(child) {
            return true;
        }
    }
    false
}

/// Go map 取键：文档序后者覆盖（重复键取最后）。
fn obj_get_last<'a>(node: &'a Node, key: &str) -> Option<&'a Node> {
    node.obj
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// Go: maccmsPlayerFields —— 解析 player_aaaa / player_data 对象。
fn maccms_player_fields_map(body: &str) -> std::collections::BTreeMap<String, String> {
    let mut fields: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    let Some(caps) = player_data_re().captures(body) else {
        return fields;
    };
    let m1 = caps.get(1).unwrap().as_str();
    let blob = m1.replace("\\/", "/");
    // Go json.Unmarshal([]byte(blob), &payload)：任何错误（语法/溢出）整体放弃。
    if let Ok(node) = parse(blob.as_bytes())
        && node.kind == Kind::Object
        && !node_has_infinite_number(&node)
    {
        for key in ["url", "encrypt", "from"] {
            if let Some(value) = obj_get_last(&node, key) {
                match value.kind {
                    Kind::String => {
                        fields.insert(key.to_string(), go_trim(&value.str_val).to_string());
                    }
                    Kind::Number => {
                        // Go strconv.Itoa(int(float64))：amd64 截断语义。
                        fields.insert(key.to_string(), go_f64_to_i64(value.num).to_string());
                    }
                    _ => {}
                }
            }
        }
    }
    if fields.get("url").is_none_or(|v| v.is_empty())
        && let Some(inner) = player_url_field_re().captures(m1)
    {
        fields.insert(
            "url".to_string(),
            inner.get(1).unwrap().as_str().replace("\\/", "/"),
        );
    }
    if fields.get("encrypt").is_none_or(|v| v.is_empty())
        && let Some(inner) = encrypt_field_re().captures(m1)
    {
        fields.insert(
            "encrypt".to_string(),
            inner.get(1).unwrap().as_str().to_string(),
        );
    }
    fields
}

/// 导出包装：map 序列化为 JSON 对象串（键按字节序排序，与 Go json.Marshal 一致）。
fn maccms_player_fields_impl(body: &str) -> String {
    let fields = maccms_player_fields_map(body);
    let mut out = String::from("{");
    for (index, (key, value)) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&go_quote(key));
        out.push(':');
        out.push_str(&go_quote(value));
    }
    out.push('}');
    out
}

/// Go: maccmsPlayerURL —— player_data.url（含解密）→ JS 变量/JSON/裸直链
/// → mxone 皮肤 iframe base64 参数。
fn maccms_player_url_impl(body: &str) -> String {
    let fields = maccms_player_fields_map(body);
    let url_value = fields.get("url").cloned().unwrap_or_default();
    let encrypt = fields.get("encrypt").cloned().unwrap_or_default();
    if !url_value.is_empty() {
        let decrypted = maccms_decrypt_player_url_impl(&url_value, &encrypt);
        if decrypted.to_lowercase().starts_with("http") {
            return decrypted;
        }
    }
    for pattern in [dollar_url_re(), url_media_re(), bare_media_re()] {
        if let Some(caps) = pattern.captures(body) {
            return caps.get(1).unwrap().as_str().replace("\\/", "/");
        }
    }
    if !url_value.is_empty() {
        return maccms_decrypt_player_url_impl(&url_value, &encrypt);
    }
    let address = maccms_iframe_base64_url_impl(body);
    if !address.is_empty() {
        return address;
    }
    String::new()
}

// ---------- 详情候选 ----------

/// Go: maccmsDetailCandidates —— 内置四站专属形态；自定义站返回 nil（null）。
fn maccms_detail_candidates_impl(source: &str, base: &str, source_id: &str) -> String {
    let paths: Option<Vec<String>> = match source {
        "faguo" => Some(vec![
            format!("{}/xzyxvd/{}.html", base, source_id),
            format!("{}/detail/{}.html", base, source_id),
            format!("{}/voddetail/{}.html", base, source_id),
        ]),
        "wuguo" => Some(vec![
            format!("{}/index.php/vod/detail/id/{}.html", base, source_id),
            format!("{}/dramaDetail/{}.html", base, source_id),
            format!("{}/detail/{}.html", base, source_id),
        ]),
        "wangguo" => Some(vec![
            format!("{}/vod/{}.html", base, source_id),
            format!("{}/index.php/vod/detail/id/{}.html", base, source_id),
            format!("{}/detail/{}.html", base, source_id),
        ]),
        "huaguo" => Some(vec![
            format!("{}/zywview/{}.html", base, source_id),
            format!("{}/zywdetail/{}.html", base, source_id),
            format!("{}/detail/{}.html", base, source_id),
        ]),
        _ => None,
    };
    match paths {
        None => "null".to_string(),
        Some(items) => {
            let mut out = String::from("[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&go_quote(item));
            }
            out.push(']');
            out
        }
    }
}

// ---------- rust-anything 导出入口 ----------

/// Port of `PortMaccmsDetailCandidates` (`core/portapi_xbpq_maccms.go:25`).
pub fn port_maccms_detail_candidates(
    source: String,
    base: String,
    source_id: String,
) -> Result<String, String> {
    Ok(maccms_detail_candidates_impl(&source, &base, &source_id))
}

/// Port of `PortMaccmsDetailTitle` (`core/portapi_xbpq_maccms.go:31`).
pub fn port_maccms_detail_title(page: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(page.into_bytes(), true) else {
        return Ok(String::new());
    };
    Ok(maccms_detail_title_impl(&parser.arena, parser.doc))
}

/// Port of `PortMaccmsCleanTitle` (`core/portapi_xbpq_maccms.go:40`).
pub fn port_maccms_clean_title(raw: String) -> Result<String, String> {
    Ok(maccms_clean_title(&raw))
}

/// Port of `PortMaccmsTitleTailIsSeo` (`core/portapi_xbpq_maccms.go:45`).
pub fn port_maccms_title_tail_is_seo(tail: String) -> Result<bool, String> {
    Ok(maccms_title_tail_is_seo(&tail))
}

/// Port of `PortMaccmsDetailIntro` (`core/portapi_xbpq_maccms.go:50`).
pub fn port_maccms_detail_intro(page: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(page.into_bytes(), true) else {
        return Ok(String::new());
    };
    Ok(maccms_detail_intro_impl(&parser.arena, parser.doc))
}

/// Port of `PortMaccmsDetailCover` (`core/portapi_xbpq_maccms.go:59`).
pub fn port_maccms_detail_cover(page: String, page_url: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(page.into_bytes(), true) else {
        return Ok(String::new());
    };
    Ok(maccms_detail_cover_impl(
        &parser.arena,
        parser.doc,
        &page_url,
    ))
}

/// Port of `PortMaccmsCardCover` (`core/portapi_xbpq_maccms.go:68`).
pub fn port_maccms_card_cover(page: String, page_url: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(page.into_bytes(), true) else {
        return Ok(String::new());
    };
    Ok(maccms_card_cover_impl(&parser.arena, parser.doc, &page_url))
}

/// Port of `PortMaccmsStyleCover` (`core/portapi_xbpq_maccms.go:77`).
pub fn port_maccms_style_cover(style: String, page_url: String) -> Result<String, String> {
    Ok(maccms_style_cover_impl(&style, &page_url))
}

/// Port of `PortMaccmsDetailCategory` (`core/portapi_xbpq_maccms.go:82`).
pub fn port_maccms_detail_category(page: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(page.into_bytes(), true) else {
        return Ok(String::new());
    };
    Ok(maccms_detail_category_impl(&parser.arena, parser.doc))
}

/// Port of `PortMaccmsPlayerURL` (`core/portapi_xbpq_maccms.go:91`).
pub fn port_maccms_player_url(body: String) -> Result<String, String> {
    Ok(maccms_player_url_impl(&body))
}

/// Port of `PortMaccmsIframeBase64URL` (`core/portapi_xbpq_maccms.go:96`).
pub fn port_maccms_iframe_base64_url(body: String) -> Result<String, String> {
    Ok(maccms_iframe_base64_url_impl(&body))
}

/// Port of `PortMaccmsPlayerFields` (`core/portapi_xbpq_maccms.go:101`).
pub fn port_maccms_player_fields(body: String) -> Result<String, String> {
    Ok(maccms_player_fields_impl(&body))
}

/// Port of `PortMaccmsDecryptPlayerURL` (`core/portapi_xbpq_maccms.go:107`).
pub fn port_maccms_decrypt_player_url(raw: String, encrypt: String) -> Result<String, String> {
    Ok(maccms_decrypt_player_url_impl(&raw, &encrypt))
}

/// Port of `PortMaccmsUnescapeJS` (`core/portapi_xbpq_maccms.go:112`).
pub fn port_maccms_unescape_js(value: String) -> Result<String, String> {
    Ok(maccms_unescape_js_impl(&value))
}
