//! The Rust port of `core/provider_yeguo.go`（野果 yeguodj.com 网页源纯函数集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核对）：
//! - 包装层按 UseNumber 解码（对齐 decodeYeguoJSONObject）：数字一律保留字面量
//!   （json.Number 语义）；非法输入（语法错/顶层非对象/尾随数据）按 nil map 处理；
//! - nativeText：string TrimSpace；map 递归 url/src/cover/image/pic；切片递归；
//!   json.Number 字面量；bool/nil 空串（yeguoFlag 先行处理 bool）；
//! - webProviderInteger：Atoi(nativeText) 后 0<=n<=max 才 ok；
//! - 错误一律 "ERR:"+err 普通返回（Go 包装层同款，非 panic）；
//! - CoverAddress/ReleaseDate/NormalizeViews/SplitDramaID 复用已迁 crate
//!   （helpers/sort/rankings-huangdou/merge，path 依赖）；
//! - resolveProviderURL 自 huangdou 单元复制（unescape→trim→`\/`→`//`→https 升级→
//!   url.Parse/ResolveReference）；episode_duration 走 strconv.ParseFloat 全语义
//!   （go_parse_f64：hex float/下划线/Inf/NaN/ErrRange 报错跳过）；
//! - Duration = time.Duration(f64*1e9)：amd64 越界/NaN 得 i64::MIN（go_f64_to_i64）。

#![forbid(unsafe_code)]

use go_compat::gomap::{map_string, obj_get};
use go_compat::gostruct::{Chapter, Drama, episode_string, marshal_chapter, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{go_f64_to_i64, go_parse_f64, resolve_reference, unescape_html, url_parse};
use std::collections::{BTreeMap, HashSet};

const SOURCE_YEGUO: &str = "yeguo";
const YEGUO_FILTER_FIELDS: [&str; 5] = ["theme", "setting", "background", "time", "recommend"];

// ---------- 基础辅助 ----------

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

/// Go: webProviderNumericID —— ^[1-9][0-9]{0,17}$（Go `$` 只匹配串尾）。
fn is_numeric_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 18 {
        return false;
    }
    if !bytes[0].is_ascii_digit() || bytes[0] == b'0' {
        return false;
    }
    bytes[1..].iter().all(|b| b.is_ascii_digit())
}

/// Go: provider.NativeText —— string TrimSpace；map 递归 url/src/cover/image/pic；
/// 切片递归；json.Number 字面量；其余（bool/nil）空串。
fn native_text(value: Option<&Node>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    match value.kind {
        Kind::String => go_trim(&value.str_val).to_string(),
        Kind::Object => {
            for key in ["url", "src", "cover", "image", "pic"] {
                let text = native_text(obj_get(value, key));
                if !text.is_empty() {
                    return text;
                }
            }
            String::new()
        }
        Kind::Array => {
            for entry in &value.arr {
                let text = native_text(Some(entry));
                if !text.is_empty() {
                    return text;
                }
            }
            String::new()
        }
        Kind::Number => value.lit.clone(),
        _ => String::new(),
    }
}

/// Go: webProviderInteger —— Atoi(nativeText(value))，0<=n<=maximum 才 ok。
fn web_provider_integer(value: Option<&Node>, maximum: i64) -> (i64, bool) {
    web_provider_integer_str(&native_text(value), maximum)
}

fn web_provider_integer_str(text: &str, maximum: i64) -> (i64, bool) {
    match go_trim(text).parse::<i64>() {
        Ok(n) => (n, n >= 0 && n <= maximum),
        Err(_) => (0, false),
    }
}

/// Go: firstPresent —— 首个存在且非 nil 且 nativeText 非空的值。
fn first_present<'a>(values: Option<&'a Node>, keys: &[&str]) -> Option<&'a Node> {
    let values = values?;
    for key in keys {
        if let Some(v) = obj_get(values, key)
            && v.kind != Kind::Null
            && !native_text(Some(v)).is_empty()
        {
            return Some(v);
        }
    }
    None
}

/// Go: yeguoFlag —— bool 直取；nativeText ∈ {"0","false"}→(false,true)、
/// {"1","true"}→(true,true)；否则 (false,false)。
fn yeguo_flag(value: Option<&Node>) -> (bool, bool) {
    if let Some(v) = value
        && v.kind == Kind::Bool
    {
        return (v.bool_val, true);
    }
    match native_text(value).as_str() {
        "0" | "false" => (false, true),
        "1" | "true" => (true, true),
        _ => (false, false),
    }
}

/// Go: validYeguoCategory —— Cut ":" 后 value 须数字 ID、field 在白名单。
fn valid_yeguo_category(category: &str) -> bool {
    let Some((field, value)) = category.split_once(':') else {
        return false;
    };
    if !is_numeric_id(value) {
        return false;
    }
    YEGUO_FILTER_FIELDS.contains(&field)
}

/// 对象取键（nil map / 缺键 → None，对齐 Go map 零值读取）。
fn row_get<'a>(row: Option<&'a Node>, key: &str) -> Option<&'a Node> {
    row.and_then(|n| obj_get(n, key))
}

/// UseNumber 世界的 json.Marshal：数字字面量直出、对象键去重（后者覆盖）后
/// 按字节序排序、字符串 go_quote（HTML 转义）。
fn marshal_lit_any(node: &Node) -> String {
    match node.kind {
        Kind::Null => "null".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => node.lit.clone(),
        Kind::String => go_quote(&node.str_val),
        Kind::Array => format!(
            "[{}]",
            node.arr
                .iter()
                .map(marshal_lit_any)
                .collect::<Vec<_>>()
                .join(",")
        ),
        Kind::Object => {
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = marshal_lit_any(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            format!(
                "{{{}}}",
                entries
                    .iter()
                    .map(|(k, v)| format!("{}:{}", go_quote(k), v))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
    }
}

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

/// 包装层解码：非法 JSON（语法错/顶层非对象/null/尾随数据）→ None（nil map）。
fn decode_map(raw: &str) -> Option<Node> {
    let node = parse(raw.as_bytes()).ok()?;
    if node.kind != Kind::Object {
        return None;
    }
    Some(node)
}

/// 包装层解码单个值：非法 JSON → None；null 保留为 Null 节点（nativeText 为空）。
fn decode_any(raw: &str) -> Option<Node> {
    parse(raw.as_bytes()).ok()
}

// ---------- 复用已迁 crate 的对齐函数 ----------

/// Go: provider.CoverAddress（helpers crate，unit 7 验证）。
fn cover_address(value: Option<&Node>, page_url: &str) -> String {
    let value_json = match value {
        Some(n) => marshal_lit_any(n),
        None => "null".to_string(),
    };
    portapi_helpers_rs::port::port_cover_address(value_json, page_url.to_string())
        .unwrap_or_default()
}

/// Go: providerReleaseDate（sort crate，unit 1 验证）。
fn provider_release_date(value: &str) -> String {
    portapi_sort_rs::port::port_provider_release_date(value.to_string()).unwrap_or_default()
}

/// Go: normalizeViews（rankings-huangdou crate，unit 14 验证）。
fn normalize_views(s: &str) -> String {
    portapi_rankings_huangdou_rs::port::port_normalize_views(s.to_string()).unwrap_or_default()
}

/// Go: splitProviderDramaID（merge crate，unit 32 验证）。
fn split_drama_id(id: &str) -> (String, String, bool) {
    let Ok(json) = portapi_merge_rs::port::port_provider_split_drama_id(id.to_string()) else {
        return (String::new(), String::new(), false);
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) else {
        return (String::new(), String::new(), false);
    };
    (
        value["source"].as_str().unwrap_or_default().to_string(),
        value["sourceID"].as_str().unwrap_or_default().to_string(),
        value["ok"].as_bool().unwrap_or(false),
    )
}

/// Go: provider.HTTPMediaURL —— http/https + hostname 非空 + 无 userinfo。
fn is_provider_http_media_url(raw: &str) -> bool {
    match url_parse(go_trim(raw)) {
        Ok(u) => {
            (u.scheme == "http" || u.scheme == "https")
                && !go_hostname(&u).is_empty()
                && u.user.is_none()
        }
        Err(()) => false,
    }
}

/// Go url.URL.Hostname()：去端口（IPv6 保留方括号内）。
fn go_hostname(u: &go_compat::stdlib::GoUrl) -> String {
    let host = String::from_utf8_lossy(&u.host).to_string();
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

/// Go: resolveProviderURL —— 相对地址解析，http 一律升 https（huangdou 单元副本）。
fn resolve_provider_url(base_url: &str, reference: &str) -> String {
    let reference = go_trim(&unescape_html(reference)).to_string();
    if reference.is_empty() {
        return String::new();
    }
    let reference = reference.replace("\\/", "/");
    if reference.starts_with("//") {
        return format!("https:{}", reference);
    }
    let Ok(u) = url_parse(&reference) else {
        return reference;
    };
    if u.is_abs() {
        let mut u = u;
        if u.scheme == "http" {
            u.scheme = "https".to_string();
        }
        return u.to_url_string();
    }
    let Ok(base) = url_parse(base_url) else {
        return reference;
    };
    let mut resolved = resolve_reference(&base, &u);
    if resolved.scheme == "http" {
        resolved.scheme = "https".to_string();
    }
    resolved.to_url_string()
}

// ---------- 纯函数移植 ----------

/// Go: yeguoCategoriesFrom —— video_filter 逐 field 提取分类选项。
fn yeguo_categories_from(data: Option<&Node>) -> Result<Vec<(String, String)>, String> {
    let filters = row_get(data, "video_filter").filter(|n| n.kind == Kind::Object);
    let Some(filters) = filters else {
        return Err("野果分类数据格式无效".to_string());
    };
    let mut categories: Vec<(String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for field in YEGUO_FILTER_FIELDS {
        let filter = row_get(Some(filters), field).filter(|n| n.kind == Kind::Object);
        let options = row_get(filter, "list").filter(|n| n.kind == Kind::Array);
        let list: &[Node] = options.map_or(&[], |n| &n.arr);
        if list.len() > 300 {
            return Err("野果分类条目过多".to_string());
        }
        for option in list {
            let row = Some(option).filter(|n| n.kind == Kind::Object);
            let value = map_string(row, &["value"]);
            let name = map_string(row, &["name"]);
            if value == "0" {
                continue;
            }
            let id = format!("{}:{}", field, value);
            if !valid_yeguo_category(&id)
                || name.is_empty()
                || name.chars().count() > 48
                || seen.contains(&id)
            {
                return Err("野果分类数据包含无效或重复条目".to_string());
            }
            seen.insert(id.clone());
            categories.push((id, name));
        }
    }
    if categories.is_empty() {
        return Err("野果暂未返回分类".to_string());
    }
    Ok(categories)
}

/// Go: yeguoDramaFromMap —— 行数据构建 Drama。
fn yeguo_drama_from_map(row: Option<&Node>, site: &str) -> Result<Drama, String> {
    let id = map_string(row, &["video_id", "id"]);
    let title = map_string(row, &["title"]);
    if !is_numeric_id(&id) || title.is_empty() {
        return Err("野果剧集资料不完整".to_string());
    }
    let mut episodes: i64 = 0;
    for key in ["episode_count", "episodes", "total_serial"] {
        let (count, valid) = web_provider_integer(row_get(row, key), 100000);
        if valid {
            episodes = episodes.max(count);
        }
    }
    let status = match map_string(row, &["serialize_status"]).as_str() {
        "1" => "ongoing",
        "2" => "finished",
        _ => "",
    };
    let mut tags: Vec<String> = Vec::new();
    let mut seen_tags: HashSet<String> = HashSet::new();
    if let Some(values) = row_get(row, "tags")
        && values.kind == Kind::Array
    {
        for value in &values.arr {
            if value.kind == Kind::String && tags.len() < 32 {
                let tag = go_trim(&value.str_val);
                if !tag.is_empty() && tag.chars().count() <= 48 && !seen_tags.contains(tag) {
                    seen_tags.insert(tag.to_string());
                    tags.push(tag.to_string());
                }
            }
        }
    }
    let cover = cover_address(row_get(row, "cover"), &format!("{}/", site));
    let description = truncate_go(&map_string(row, &["description"]), 12000);
    let title_truncated = truncate_go(&title, 512);
    let mut drama = Drama {
        id: format!("{}:{}", SOURCE_YEGUO, id),
        source: SOURCE_YEGUO.to_string(),
        source_id: id,
        title: title_truncated.clone(),
        name: title_truncated,
        desc: description.clone(),
        intro: description,
        cover: Some(string_node(&cover)),
        cover_url: Some(string_node(&cover)),
        episode_count: Some(number_node(episodes)),
        total_episode: Some(number_node(episodes)),
        channel_name: "野果".to_string(),
        category_name: "短剧".to_string(),
        views: normalize_views(&map_string(row, &["play_count", "play_count_text"])),
        tags: if tags.is_empty() { None } else { Some(tags) },
        release_status: status.to_string(),
        online_date: provider_release_date(&map_string(row, &["published_at", "created_at"])),
        ..Drama::default()
    };
    let (vip, vip_known) = yeguo_flag(row_get(row, "is_vip"));
    if vip_known {
        drama.vip = Some(vip);
    }
    Ok(drama)
}

/// Go: yeguoCatalogRequest —— 页码/分类/搜索词到路由与查询参数。
fn yeguo_catalog_request(
    page: i64,
    category: &str,
    query: &str,
) -> Result<(String, BTreeMap<String, Vec<String>>), String> {
    if !(1..=1000000).contains(&page)
        || query.len() > 1024
        || (!category.is_empty() && !valid_yeguo_category(category))
    {
        return Err("野果目录查询参数无效".to_string());
    }
    let mut route = "/api/theater/exploreList".to_string();
    let mut values: BTreeMap<String, Vec<String>> = BTreeMap::new();
    values.insert("page".to_string(), vec![page.to_string()]);
    values.insert("limit".to_string(), vec!["20".to_string()]);
    if !query.is_empty() {
        route = "/api/search/result".to_string();
        values.insert("keyword".to_string(), vec![query.to_string()]);
        values.insert("tab".to_string(), vec!["video".to_string()]);
    } else if !category.is_empty()
        && let Some((field, value)) = category.split_once(':')
    {
        values.insert(field.to_string(), vec![value.to_string()]);
    }
    Ok((route, values))
}

/// Go: yeguoCatalogPageFrom —— 目录页行数据与分页判定。
fn yeguo_catalog_page_from(
    data: Option<&Node>,
    page: i64,
    site: &str,
) -> Result<(Vec<Drama>, bool), String> {
    let rows = row_get(data, "list").filter(|n| n.kind == Kind::Array);
    let Some(rows) = rows else {
        return Err("野果目录格式无效".to_string());
    };
    if rows.arr.len() > 500 {
        return Err("野果目录格式无效".to_string());
    }
    if let Some(actual_page_node) = first_present(
        data,
        &["page", "page_num", "pageNum", "current_page", "currentPage"],
    ) {
        let (actual_page, page_valid) = web_provider_integer(Some(actual_page_node), 1000000);
        if page_valid && actual_page != page {
            return Err("野果分页信息无效，请重试".to_string());
        }
    }
    let limit_node = first_present(
        data,
        &["limit", "page_size", "pageSize", "per_page", "perPage"],
    );
    let (mut limit, limit_valid) = web_provider_integer(limit_node, 500);
    if !limit_valid || limit < 1 || limit < rows.arr.len() as i64 {
        limit = rows.arr.len() as i64;
    }
    let total_node = first_present(data, &["total", "total_count", "totalCount"]);
    let (total, mut total_valid) = web_provider_integer(total_node, 100000000);
    if total_valid && total < rows.arr.len() as i64 {
        total_valid = false;
    }
    let mut has_more = limit > 0 && rows.arr.len() as i64 >= limit;
    if total_valid && limit > 0 {
        has_more = page < (total + limit - 1) / limit;
    }
    if let Some(more_node) = row_get(data, "has_more").filter(|n| n.kind != Kind::Null) {
        let (more, valid) = yeguo_flag(Some(more_node));
        if !valid {
            return Err("野果分页信息无效，请重试".to_string());
        }
        has_more = more;
    }
    if has_more && rows.arr.is_empty() {
        return Err("野果未返回应有的目录页，请重试".to_string());
    }
    let mut items: Vec<Drama> = Vec::with_capacity(rows.arr.len());
    let mut seen: HashSet<String> = HashSet::new();
    for value in &rows.arr {
        let row = Some(value).filter(|n| n.kind == Kind::Object);
        let drama = yeguo_drama_from_map(row, site)?;
        if seen.contains(&drama.id) {
            return Err("野果目录包含重复剧集".to_string());
        }
        seen.insert(drama.id.clone());
        items.push(drama);
    }
    Ok((items, has_more))
}

/// Go: yeguoEpisodePage —— 分集页面地址。
fn yeguo_episode_page(site: &str, id: &str, episode: i64) -> String {
    let mut address = format!("{}/drama/video/{}/", site, id);
    if episode > 1 {
        address.push_str(&format!("ep-{}/", episode));
    }
    address
}

/// Go: yeguoDetailFrom —— 详情行数据构建 Drama 与分集章节。
fn yeguo_detail_from(
    row: Option<&Node>,
    site: &str,
    source_id: &str,
) -> Result<(Drama, Vec<Chapter>), String> {
    let drama = yeguo_drama_from_map(row, site)?;
    if drama.source_id != source_id {
        return Err("野果详情与请求剧集不符".to_string());
    }
    let episodes = row_get(row, "episodes").filter(|n| n.kind == Kind::Array);
    let Some(episodes) = episodes else {
        return Err("野果分集目录格式无效".to_string());
    };
    if episodes.arr.len() > 10000 {
        return Err("野果分集目录格式无效".to_string());
    }
    let mut chapters: Vec<Chapter> = Vec::with_capacity(episodes.arr.len());
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_numbers: HashSet<i64> = HashSet::new();
    for value in &episodes.arr {
        let episode = Some(value).filter(|n| n.kind == Kind::Object);
        let (advertisement, _) = yeguo_flag(row_get(episode, "is_adv"));
        if advertisement {
            continue;
        }
        let id = map_string(episode, &["id"]);
        let (number, valid) = web_provider_integer(row_get(episode, "sort"), 100000);
        if !is_numeric_id(&id)
            || !valid
            || number < 1
            || seen_ids.contains(&id)
            || seen_numbers.contains(&number)
        {
            return Err("野果分集编号无效或重复，请刷新详情".to_string());
        }
        seen_ids.insert(id.clone());
        seen_numbers.insert(number);
        let fallback_title = format!("第 {} 集", number);
        let title = first_non_empty(&[map_string(episode, &["title"]), fallback_title]);
        chapters.push(Chapter {
            vip: false,
            id: format!("{}:{}:{}", SOURCE_YEGUO, source_id, id),
            source: SOURCE_YEGUO.to_string(),
            title: truncate_go(&title, 256),
            video_url: format!("yeguo-play://{}", id),
            current_episode: Some(number_node(number)),
            current_episode_raw: number.to_string(),
            media_size: 0,
            page_url: yeguo_episode_page(site, source_id, number),
            referer: format!("{}/", site),
            vertical: None,
        });
    }
    // Go sort.SliceStable：按 Atoi(EpisodeString(i+1)) 升序（Atoi 失败得 0）。
    let mut indexed: Vec<(i64, Chapter)> = chapters
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            (
                episode_string(&c, (i + 1) as i64)
                    .parse::<i64>()
                    .unwrap_or(0),
                c,
            )
        })
        .collect();
    indexed.sort_by_key(|left| left.0);
    Ok((drama, indexed.into_iter().map(|(_, c)| c).collect()))
}

/// Go: firstNonEmpty —— 首个 TrimSpace 非空的字符串。
fn first_non_empty(values: &[String]) -> String {
    for value in values {
        let trimmed = go_trim(value);
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

/// Go: yeguoMediaQuality —— "WxH" 取较小边。
fn yeguo_media_quality(resolution: &str) -> i64 {
    let lowered = go_to_lower(resolution);
    let parts: Vec<&str> = lowered.split('x').collect();
    if parts.len() != 2 {
        return 0;
    }
    let (width, width_valid) = web_provider_integer_str(parts[0], 16384);
    let (height, height_valid) = web_provider_integer_str(parts[1], 16384);
    if !width_valid || !height_valid || width < 1 || height < 1 {
        return 0;
    }
    width.min(height)
}

/// Go: yeguoMediaRequest —— 剧 ID 与分集 ID 拆分校验。
fn yeguo_media_request(drama_id: &str, chapter_id: &str) -> Result<(String, String), String> {
    let (source, source_id, valid) = split_drama_id(drama_id);
    let prefix = format!("{}:{}:", SOURCE_YEGUO, source_id);
    if !valid
        || source != SOURCE_YEGUO
        || !is_numeric_id(&source_id)
        || !chapter_id.starts_with(&prefix)
    {
        return Err("野果播放分集信息无效，请刷新详情".to_string());
    }
    let episode_id = chapter_id.strip_prefix(&prefix).unwrap_or(chapter_id);
    if !is_numeric_id(episode_id) {
        return Err("野果播放分集 ID 无效".to_string());
    }
    Ok((source_id, episode_id.to_string()))
}

/// providerMedia 的移植视图（Label/Playlist 恒空、HLSKey/CENCKey 恒 null、
/// Official 恒 false，与 yeguoMediaFrom 的赋值面一致）。
#[derive(Clone)]
struct YeguoMedia {
    url: String,
    referer: String,
    duration: i64,
    quality: i64,
    variants: Option<Vec<YeguoMedia>>,
}

/// Go json.Marshal(providerMedia)：字段声明序、无 omitempty、[]byte nil → null。
fn marshal_provider_media(m: &YeguoMedia) -> String {
    let variants = match &m.variants {
        None => "null".to_string(),
        Some(list) => format!(
            "[{}]",
            list.iter()
                .map(marshal_provider_media)
                .collect::<Vec<_>>()
                .join(",")
        ),
    };
    format!(
        "{{\"URL\":{},\"Label\":\"\",\"Referer\":{},\"Duration\":{},\"Playlist\":\"\",\"HLSKey\":null,\"CENCKey\":null,\"Quality\":{},\"Variants\":{},\"Official\":false}}",
        go_quote(&m.url),
        go_quote(&m.referer),
        m.duration,
        m.quality,
        variants
    )
}

/// Go: yeguoMediaFrom —— 播放行数据构建媒体线路。
fn yeguo_media_from(
    row: Option<&Node>,
    source_id: &str,
    episode_id: &str,
    site: &str,
) -> Result<YeguoMedia, String> {
    if map_string(row, &["playlet_id"]) != source_id || map_string(row, &["id"]) != episode_id {
        return Err("野果返回的播放地址与请求分集不符".to_string());
    }
    let (advertisement, _) = yeguo_flag(row_get(row, "is_adv"));
    if advertisement {
        return Err("野果未返回该集正片，请重试".to_string());
    }
    let (number, valid) = web_provider_integer(row_get(row, "episode_sort"), 100000);
    if !valid || number < 1 {
        return Err("野果播放分集编号无效".to_string());
    }
    let referer = yeguo_episode_page(site, source_id, number);
    let quality = yeguo_media_quality(&map_string(row, &["resolution"]));
    let mut options: Vec<YeguoMedia> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for field in ["video_url", "video_url_h265"] {
        let raw = map_string(row, &[field]);
        if raw.is_empty() {
            continue;
        }
        let address = resolve_provider_url(&referer, &raw);
        if !is_provider_http_media_url(&address) || seen.contains(&address) {
            continue;
        }
        seen.insert(address.clone());
        let mut media = YeguoMedia {
            url: address,
            referer: referer.clone(),
            duration: 0,
            quality,
            variants: None,
        };
        let duration_text = map_string(row, &["episode_duration"]);
        if let Ok(duration) = go_parse_f64(&duration_text)
            && duration > 0.0
            && duration <= 604800.0
        {
            media.duration = go_f64_to_i64(duration * 1e9);
        }
        options.push(media);
    }
    if options.is_empty() {
        return Err("野果未提供该集播放地址，请重试或确认站源权限".to_string());
    }
    let mut media = options[0].clone();
    media.variants = Some(options);
    Ok(media)
}

// ---------- rust-anything 导出入口 ----------

/// Port of `PortYeguoValidCategory` (`core/portapi_yeguo.go:39`).
pub fn port_yeguo_valid_category(category: String) -> Result<bool, String> {
    Ok(valid_yeguo_category(&category))
}

/// Port of `PortYeguoFlag` (`core/portapi_yeguo.go:49`).
pub fn port_yeguo_flag(value_json: String) -> Result<String, String> {
    let (flag, known) = yeguo_flag(decode_any(&value_json).as_ref());
    Ok(format!("{{\"flag\":{},\"known\":{}}}", flag, known))
}

/// Port of `PortYeguoFirstPresent` (`core/portapi_yeguo.go:56`).
pub fn port_yeguo_first_present(values_json: String, keys: Vec<String>) -> Result<String, String> {
    let values = decode_map(&values_json);
    let key_refs: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
    match first_present(values.as_ref(), &key_refs) {
        None => Ok("null".to_string()),
        Some(value) => Ok(marshal_lit_any(value)),
    }
}

/// Port of `PortYeguoDramaFromMap` (`core/portapi_yeguo.go:69`).
pub fn port_yeguo_drama_from_map(row_json: String, site: String) -> Result<String, String> {
    match yeguo_drama_from_map(decode_map(&row_json).as_ref(), &site) {
        Err(err) => Ok(format!("ERR:{}", err)),
        Ok(drama) => Ok(marshal_drama(&drama)),
    }
}

/// Port of `PortYeguoCategoriesFrom` (`core/portapi_yeguo.go:82`).
pub fn port_yeguo_categories_from(data_json: String) -> Result<String, String> {
    match yeguo_categories_from(decode_map(&data_json).as_ref()) {
        Err(err) => Ok(format!("ERR:{}", err)),
        Ok(categories) => Ok(format!(
            "[{}]",
            categories
                .iter()
                .map(|(id, name)| format!(
                    "{{\"id\":{},\"name\":{}}}",
                    go_quote(id),
                    go_quote(name)
                ))
                .collect::<Vec<_>>()
                .join(",")
        )),
    }
}

/// Port of `PortYeguoCatalogRequest` (`core/portapi_yeguo.go:100`).
pub fn port_yeguo_catalog_request(
    page: i64,
    category: String,
    query: String,
) -> Result<String, String> {
    match yeguo_catalog_request(page, &category, &query) {
        Err(err) => Ok(format!("ERR:{}", err)),
        Ok((route, values)) => {
            let entries: Vec<String> = values
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{}:[{}]",
                        go_quote(k),
                        v.iter().map(|s| go_quote(s)).collect::<Vec<_>>().join(",")
                    )
                })
                .collect();
            Ok(format!(
                "{{\"route\":{},\"values\":{{{}}}}}",
                go_quote(&route),
                entries.join(",")
            ))
        }
    }
}

/// Port of `PortYeguoCatalogPageFrom` (`core/portapi_yeguo.go:118`).
pub fn port_yeguo_catalog_page_from(
    data_json: String,
    page: i64,
    site: String,
) -> Result<String, String> {
    match yeguo_catalog_page_from(decode_map(&data_json).as_ref(), page, &site) {
        Err(err) => Ok(format!("ERR:{}", err)),
        Ok((items, has_more)) => Ok(format!(
            "{{\"items\":[{}],\"hasMore\":{}}}",
            items
                .iter()
                .map(marshal_drama)
                .collect::<Vec<_>>()
                .join(","),
            has_more
        )),
    }
}

/// Port of `PortYeguoEpisodePage` (`core/portapi_yeguo.go:131`).
pub fn port_yeguo_episode_page(site: String, id: String, episode: i64) -> Result<String, String> {
    Ok(yeguo_episode_page(&site, &id, episode))
}

/// Port of `PortYeguoMediaQuality` (`core/portapi_yeguo.go:136`).
pub fn port_yeguo_media_quality(resolution: String) -> Result<i64, String> {
    Ok(yeguo_media_quality(&resolution))
}

/// Port of `PortYeguoDetailFrom` (`core/portapi_yeguo.go:146`).
pub fn port_yeguo_detail_from(
    row_json: String,
    site: String,
    source_id: String,
) -> Result<String, String> {
    match yeguo_detail_from(decode_map(&row_json).as_ref(), &site, &source_id) {
        Err(err) => Ok(format!("ERR:{}", err)),
        Ok((drama, chapters)) => Ok(format!(
            "{{\"drama\":{},\"chapters\":[{}]}}",
            marshal_drama(&drama),
            chapters
                .iter()
                .map(marshal_chapter)
                .collect::<Vec<_>>()
                .join(",")
        )),
    }
}

/// Port of `PortYeguoMediaRequest` (`core/portapi_yeguo.go:164`).
pub fn port_yeguo_media_request(drama_id: String, chapter_id: String) -> Result<String, String> {
    match yeguo_media_request(&drama_id, &chapter_id) {
        Err(err) => Ok(format!("ERR:{}", err)),
        Ok((source_id, episode_id)) => Ok(format!(
            "{{\"sourceID\":{},\"episodeID\":{}}}",
            go_quote(&source_id),
            go_quote(&episode_id)
        )),
    }
}

/// Port of `PortYeguoMediaFrom` (`core/portapi_yeguo.go:174`).
pub fn port_yeguo_media_from(
    row_json: String,
    source_id: String,
    episode_id: String,
    site: String,
) -> Result<String, String> {
    match yeguo_media_from(
        decode_map(&row_json).as_ref(),
        &source_id,
        &episode_id,
        &site,
    ) {
        Err(err) => Ok(format!("ERR:{}", err)),
        Ok(media) => Ok(marshal_provider_media(&media)),
    }
}
