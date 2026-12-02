//! The Rust port of `core/provider_huangguo.go` 的 mergeDramaMetadata 集群与
//! `core/provider_hongguo_search.go` 的 mergeHongguoSearchDramas，以及
//! provider 注册表查询（Canonical / KnownSource / SplitDramaID）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核对）：
//! - provider 注册表为 init 期静态数据：aliasIndex = ToLower(TrimSpace(alias))
//!   → spec.ID（init 顺序，后覆盖前，实测无重复）；registry 键 = spec.ID
//!   集合（43 个，均含于自身 aliases）。运行时 Register/Unregister 不在
//!   纯函数范围，Rust 侧硬编码对齐（alias_table.rs 由 specs.go 提取）；
//! - Canonical：key = ToLower(TrimSpace(source))，命中别名表返回 ID，
//!   否则返回 TrimSpace(source)（可能为空串）；
//! - SplitDramaID：strings.Cut(TrimSpace(id), ":")（首个冒号），source 走
//!   Canonical；!found || TrimSpace(sourceID)=="" || !KnownSource → ("","",false)；
//! - dramaProvider：Canonical(Source) 非空优先，否则 SplitDramaID(ID) 的
//!   source（ok 才用），否则 "cloudfront"；
//! - mergeDramaMetadata：VIP 指针浅拷贝（None 才取 extra）；SortMetadata
//!   按 CheckedAt 时间比较（(epoch 秒, 纳秒) 字典序）取较新；各字符串字段
//!   TrimSpace 空则取 extra；CategoryName 特例 base=="首页" 且 extra 非空；
//!   Remark 特例空或 "在线观看"；Tags len==0；ReleaseStatus 空或 "unknown"；
//!   尾部 huangguoai 修复：dramaProvider(base)=="huangguoai" 且 base.ID ==
//!   extra.ID 时按 firstHuangguoTitle 修复 Title/Name（ok 忽略）；
//! - valueEmpty：fmt.Sprint（sprint_any，UseNumber 世界数字按字面量）后
//!   TrimSpace，空 / "0" / "<nil>" 为真；nil 直接 true；
//! - firstHuangguoTitle / huangguoTitleNeedsRepair：正则
//!   `(?i)(?:\b(?:class|type|title|aria-label)\s*=|(?:data|ata)-search-input|hg-search(?:__|-))`
//!   ——Go 的 \b/\s 是 ASCII 类，Rust 用 (?-u:) 对齐；title 空或等于
//!   sourceID 或 "短剧"/"搜索" 或含 "搜索记录" 且含 "暂无搜索记录" 视为需修复；
//! - mergeHongguoSearchDramas：positions 按 ID 索引（Go map 重复 ID 后者
//!   覆盖前者）；batch 中 ID 空跳过；命中则 merge 替换，未命中按当前
//!   len 记录后 append；
//! - 包装层解码失败按零值处理（`_ = Decode`，对齐调用链中已构造好的
//!   结构体语义）。

#![forbid(unsafe_code)]

#[path = "alias_table.rs"]
mod alias_table;

use alias_table::{ALIAS_INDEX, REGISTRY_IDS, SPEC_NAMES};
use go_compat::gofmt::sprint_any;
use go_compat::gostruct::{Drama, decode_drama, marshal_drama};
use go_compat::json::{Kind, Node, parse_first};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

/// Go strings.ToLower：按 rune 简单映射（取展开首字符）。
fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

/// Go: provider.Canonical —— 别名表命中返回 ID，否则 TrimSpace 原文。
pub fn provider_canonical(source: &str) -> String {
    let key = go_to_lower(source.trim());
    for (alias, id) in ALIAS_INDEX {
        if *alias == key {
            return id.to_string();
        }
    }
    source.trim().to_string()
}

/// Go: provider.KnownSource —— Canonical 结果在注册表键集中。
pub fn provider_known_source(source: &str) -> bool {
    let canonical = provider_canonical(source);
    REGISTRY_IDS.contains(&canonical.as_str())
}

/// Go: provider.SourceName —— 规格表命中且名称非空返回名称，否则 Canonical。
pub fn provider_source_name(source: &str) -> String {
    let canonical = provider_canonical(source);
    if REGISTRY_IDS.contains(&canonical.as_str()) {
        for (id, name) in SPEC_NAMES {
            if *id == canonical && !name.is_empty() {
                return name.to_string();
            }
        }
    }
    canonical
}

/// Go: provider.SplitDramaID —— 首个冒号切分，Canonical 后校验。
pub fn provider_split_drama_id(id: &str) -> (String, String, bool) {
    let trimmed = id.trim();
    let (source_raw, source_id_raw) = match trimmed.find(':') {
        Some(pos) => (&trimmed[..pos], &trimmed[pos + 1..]),
        None => (trimmed, ""),
    };
    let source = provider_canonical(source_raw);
    if source_id_raw.trim().is_empty() || !provider_known_source(&source) {
        return (String::new(), String::new(), false);
    }
    (source, source_id_raw.trim().to_string(), true)
}

/// Go: dramaProvider —— Source 规范化优先，ID 反解兜底，cloudfront 兜底。
fn drama_provider(d: &Drama) -> String {
    let source = provider_canonical(&d.source);
    if !source.is_empty() {
        return source;
    }
    let (source, _, ok) = provider_split_drama_id(&d.id);
    if ok {
        return source;
    }
    "cloudfront".to_string()
}

/// Go: huangguoTitleFragment = `(?i)(?:\b(?:class|type|title|aria-label)\s*=|(?:data|ata)-search-input|hg-search(?:__|-))`
fn huangguo_title_fragment() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:(?-u:\b)(?:class|type|title|aria-label)(?-u:\s)*=|(?:data|ata)-search-input|hg-search(?:__|-))",
        )
        .expect("valid regex")
    })
}

/// Go: huangguoTitleNeedsRepair —— 标题是否需要修复。
fn huangguo_title_needs_repair(title: &str, source_id: &str) -> bool {
    let title = title.trim();
    title.is_empty()
        || title == source_id
        || title == "短剧"
        || title == "搜索"
        || huangguo_title_fragment().is_match(title)
        || (title.contains("搜索记录") && title.contains("暂无搜索记录"))
}

/// Go: firstHuangguoTitle —— 取第一个无需修复的标题（TrimSpace 后）。
fn first_huangguo_title(source_id: &str, values: &[&str]) -> String {
    for title in values {
        if !huangguo_title_needs_repair(title, source_id) {
            return title.trim().to_string();
        }
    }
    String::new()
}

/// Go: valueEmpty —— fmt.Sprint 后 TrimSpace，空 / "0" / "<nil>" 为真。
fn value_empty(node: Option<&Node>) -> bool {
    let Some(n) = node else {
        return true;
    };
    let s = sprint_any(n).trim().to_string();
    s.is_empty() || s == "0" || s == "<nil>"
}

/// Go: mergeDramaMetadata —— base 优先、extra 补缺的元数据合并。
fn merge_drama_metadata(mut base: Drama, extra: &Drama) -> Drama {
    if base.vip.is_none() && extra.vip.is_some() {
        base.vip = extra.vip;
    }
    let take_extra_meta = extra.sort_metadata.is_some()
        && match (&base.sort_metadata, &extra.sort_metadata) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some(b), Some(e)) => e.checked_at > b.checked_at,
        };
    if take_extra_meta {
        base.sort_metadata = extra.sort_metadata.clone();
    }
    if base.id.trim().is_empty() {
        base.id = extra.id.clone();
    }
    if base.source.trim().is_empty() {
        base.source = extra.source.clone();
    }
    if base.source_id.trim().is_empty() {
        base.source_id = extra.source_id.clone();
    }
    if base.title.trim().is_empty() {
        base.title = extra.title.clone();
    }
    if base.name.trim().is_empty() {
        base.name = extra.name.clone();
    }
    if base.desc.trim().is_empty() {
        base.desc = extra.desc.clone();
    }
    if base.intro.trim().is_empty() {
        base.intro = extra.intro.clone();
    }
    if cover_path_from_any(base.cover.as_ref()).is_empty() {
        base.cover = extra.cover.clone();
    }
    if cover_path_from_any(base.cover_url.as_ref()).is_empty() {
        base.cover_url = extra.cover_url.clone();
    }
    if value_empty(base.total_episode.as_ref()) {
        base.total_episode = extra.total_episode.clone();
    }
    if value_empty(base.episode_count.as_ref()) {
        base.episode_count = extra.episode_count.clone();
    }
    if base.channel_name.trim().is_empty() {
        base.channel_name = extra.channel_name.clone();
    }
    if base.category_name.trim().is_empty()
        || (base.category_name == "首页" && !extra.category_name.is_empty())
    {
        base.category_name = extra.category_name.clone();
    }
    if base.remark.trim().is_empty() || base.remark == "在线观看" {
        base.remark = extra.remark.clone();
    }
    if base.score.trim().is_empty() {
        base.score = extra.score.clone();
    }
    if base.views.trim().is_empty() {
        base.views = extra.views.clone();
    }
    if base.heat.trim().is_empty() {
        base.heat = extra.heat.clone();
    }
    if base.online_date.trim().is_empty() {
        base.online_date = extra.online_date.clone();
    }
    if base.tags.as_ref().is_none_or(|t| t.is_empty()) {
        base.tags = extra.tags.clone();
    }
    if base.release_status.is_empty() || base.release_status == "unknown" {
        base.release_status = extra.release_status.clone();
    }
    if drama_provider(&base) == "huangguoai" && base.id == extra.id {
        let (_, source_id, _) = provider_split_drama_id(&base.id);
        let title = first_huangguo_title(
            &source_id,
            &[&base.title, &base.name, &extra.title, &extra.name],
        );
        if !title.is_empty() {
            base.title = title.clone();
            base.name = title;
        }
    }
    base
}

/// Go: url.QueryUnescape —— '+' 转空格，%XX 解码；无效转义报错。
fn query_unescape(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let hex = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= b.len() {
                    return None;
                }
                let (h1, h2) = (hex(b[i + 1])?, hex(b[i + 2])?);
                out.push(h1 * 16 + h2);
                i += 3;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Go: u.Query().Get(key) —— ParseQuery 忽略错误取部分结果；含 ";" 的段
/// 跳过、空 key 跳过、无效转义段跳过；返回首个匹配值（缺失为空串）。
fn query_get(raw_query: &str, key: &str) -> String {
    let mut query = raw_query;
    while !query.is_empty() {
        let (segment, rest) = match query.find('&') {
            Some(pos) => (&query[..pos], &query[pos + 1..]),
            None => (query, ""),
        };
        query = rest;
        if segment.contains(';') || segment.is_empty() {
            continue;
        }
        let (k, v) = match segment.find('=') {
            Some(pos) => (&segment[..pos], &segment[pos + 1..]),
            None => (segment, ""),
        };
        let (Some(k), Some(v)) = (query_unescape(k), query_unescape(v)) else {
            continue;
        };
        if k == key {
            return v;
        }
    }
    String::new()
}

/// Go: coverPathFromAny（ui_server.go，rankings-hongguo 单元已迁，此处
/// 仅为 mergeDramaMetadata 的封面判空复刻同逻辑）。
pub fn cover_path_from_any(v: Option<&Node>) -> String {
    let Some(node) = v else {
        return String::new();
    };
    match node.kind {
        Kind::Null => String::new(),
        Kind::String => {
            let s = node.str_val.trim();
            if s.is_empty() {
                return String::new();
            }
            if let Some(rest) = s.strip_prefix("//") {
                return format!("https://{rest}");
            }
            if s.starts_with("/api/ui/image")
                && let Ok(u) = go_compat::stdlib::url_parse(s)
            {
                let raw = query_get(&u.raw_query, "url").trim().to_string();
                if !raw.is_empty() {
                    return raw;
                }
            }
            if let Ok(u) = go_compat::stdlib::url_parse(s)
                && u.is_abs()
            {
                return u.to_url_string();
            }
            s.trim_start_matches('/').to_string()
        }
        Kind::Object => {
            for key in [
                "url",
                "src",
                "path",
                "cover",
                "coverUrl",
                "cover_url",
                "image",
                "pic",
                "poster",
            ] {
                if let Some(child) = node
                    .obj
                    .iter()
                    .rev()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| v)
                    && !cover_path_from_any(Some(child)).is_empty()
                {
                    return cover_path_from_any(Some(child));
                }
            }
            String::new()
        }
        Kind::Array => {
            for value in &node.arr {
                let address = cover_path_from_any(Some(value));
                if !address.is_empty() {
                    return address;
                }
            }
            String::new()
        }
        _ => String::new(),
    }
}

/// Go: mergeHongguoSearchDramas —— 按 ID 去重合并。None 表示 nil 切片
/// （Go：从未 append 过则保持 nil，序列化 "null"）。
fn merge_hongguo_search_dramas(
    mut dramas: Option<Vec<Drama>>,
    batch: Vec<Drama>,
) -> Option<Vec<Drama>> {
    let mut positions: HashMap<String, usize> = dramas
        .as_ref()
        .map(|v| {
            v.iter()
                .enumerate()
                .map(|(i, d)| (d.id.clone(), i))
                .collect()
        })
        .unwrap_or_default();
    for drama in batch {
        if drama.id.is_empty() {
            continue;
        }
        if let Some(&index) = positions.get(&drama.id) {
            let vec = dramas.as_mut().expect("index implies non-nil");
            let base = std::mem::take(&mut vec[index]);
            vec[index] = merge_drama_metadata(base, &drama);
        } else {
            positions.insert(drama.id.clone(), dramas.as_ref().map_or(0, Vec::len));
            dramas.get_or_insert_with(Vec::new).push(drama);
        }
    }
    dramas
}

// ---------- 包装层解码辅助 ----------

/// Decoder.Decode（UseNumber）失败按 None（`_ = Decode` 语义）。
fn decode_use_number(data: &str) -> Option<Node> {
    parse_first(data.as_bytes()).ok()
}

/// 解码 Drama；失败按零值（Go 包装忽略 Unmarshal 错误，取部分填充结果）。
fn decode_drama_or_default(data: &str) -> Drama {
    match decode_use_number(data) {
        Some(n) => decode_drama(&n, "").0,
        None => Drama::default(),
    }
}

/// 解码 []Drama：None = nil 切片（解码失败 / null / 顶层错型），
/// Some = 非 nil（空数组为 Some(空)）。元素错型按零值继续（save-and-continue）。
fn decode_drama_list(data: &str) -> Option<Vec<Drama>> {
    let node = decode_use_number(data)?;
    match node.kind {
        Kind::Array => Some(
            node.arr
                .iter()
                .map(|elem| decode_drama(elem, "").0)
                .collect(),
        ),
        _ => None,
    }
}

/// 解码 []string（json.Unmarshal 语义：顶层非数组按 nil）。
fn decode_string_list(data: &str) -> Vec<String> {
    let Some(node) = decode_use_number(data) else {
        return Vec::new();
    };
    match node.kind {
        Kind::Array => node
            .arr
            .iter()
            .map(|n| match n.kind {
                Kind::String => n.str_val.clone(),
                _ => String::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

// ---------- 端口函数 ----------

/// Port of `PortMergeDramaMetadata` (`core/portapi_merge.go:21`).
pub fn port_merge_drama_metadata(base_json: String, extra_json: String) -> Result<String, String> {
    let base = decode_drama_or_default(&base_json);
    let extra = decode_drama_or_default(&extra_json);
    Ok(marshal_drama(&merge_drama_metadata(base, &extra)))
}

/// Port of `PortValueEmpty` (`core/portapi_merge.go:34`).
pub fn port_value_empty(v_json: String) -> Result<bool, String> {
    Ok(value_empty(decode_use_number(&v_json).as_ref()))
}

/// Port of `PortDramaProvider` (`core/portapi_merge.go:43`).
pub fn port_drama_provider(drama_json: String) -> Result<String, String> {
    let drama = decode_drama_or_default(&drama_json);
    Ok(drama_provider(&drama))
}

/// Port of `PortFirstHuangguoTitle` (`core/portapi_merge.go:52`).
pub fn port_first_huangguo_title(source_id: String, values_json: String) -> Result<String, String> {
    let values = decode_string_list(&values_json);
    let refs: Vec<&str> = values.iter().map(String::as_str).collect();
    Ok(first_huangguo_title(&source_id, &refs))
}

/// Port of `PortMergeHongguoSearchDramas` (`core/portapi_merge.go:59`).
pub fn port_merge_hongguo_search_dramas(
    dramas_json: String,
    batch_json: String,
) -> Result<String, String> {
    let dramas = decode_drama_list(&dramas_json);
    let batch = decode_drama_list(&batch_json).unwrap_or_default();
    let merged = merge_hongguo_search_dramas(dramas, batch);
    let items: Vec<String> = merged.iter().flatten().map(marshal_drama).collect();
    if merged.is_none() {
        return Ok("null".to_string());
    }
    Ok(format!("[{}]", items.join(",")))
}

/// Port of `PortProviderCanonical` (`core/portapi_merge.go:72`).
pub fn port_provider_canonical(source: String) -> Result<String, String> {
    Ok(provider_canonical(&source))
}

/// Port of `PortProviderKnownSource` (`core/portapi_merge.go:77`).
pub fn port_provider_known_source(source: String) -> Result<bool, String> {
    Ok(provider_known_source(&source))
}

/// Port of `PortProviderSplitDramaID` (`core/portapi_merge.go:83`).
pub fn port_provider_split_drama_id(id: String) -> Result<String, String> {
    let (source, source_id, ok) = provider_split_drama_id(&id);
    Ok(format!(
        "{{\"source\":{},\"sourceID\":{},\"ok\":{}}}",
        go_compat::json::go_quote(&source),
        go_compat::json::go_quote(&source_id),
        ok
    ))
}

// ---------- 红果搜索 NFKC 集群（provider_hongguo_search.go） ----------

#[path = "unicode_tables.rs"]
mod unicode_tables;

use unicode_tables::{is_punct, to_lower};

/// Go norm.NFKC.String（golang.org/x/text v0.43 编译进 Unicode 15.0 表）。
/// 全码点对拍（0–0x10FFFF）唯一差异 U+A7F1：Go 表有兼容分解 "S" 而
/// unicode-normalization 0.1.24 无——归一化前单点替换等价（S 为起始符、
/// ccc=0，不参与与前后字符的组合）。
fn go_nfkc(s: &str) -> String {
    if s.contains('\u{A7F1}') {
        return s.replace('\u{A7F1}', "S").nfkc().collect();
    }
    s.nfkc().collect()
}

/// Go: hongguoSearchKeyword —— NFKC 后要求 1~80 字符且无控制字符。
/// utf8.ValidString 恒真：NFKC 输出必为合法 UTF-8，省略。
fn hongguo_search_keyword(keyword: &str) -> Result<String, String> {
    let keyword = go_nfkc(keyword.trim());
    if keyword.is_empty() || keyword.chars().count() > 80 || keyword.chars().any(char::is_control) {
        return Err("请输入 1 至 80 个字符的搜索词".to_string());
    }
    Ok(keyword)
}

/// Go: hongguoSearchText —— NFKC 后去空白/标点并简单小写化；全空回退
/// ToLower(TrimSpace(原文))（strings.ToLower 亦为简单映射）。
fn hongguo_search_text(text: &str) -> String {
    let normalized: String = go_nfkc(text)
        .chars()
        .filter(|&r| !r.is_whitespace() && !is_punct(r))
        .map(to_lower)
        .collect();
    if normalized.is_empty() {
        return text.trim().chars().map(to_lower).collect();
    }
    normalized
}

/// Go: hongguoTitleSearchRank —— 相等 0 / 前缀 1 / 包含 2 / 全词命中 3 / 其他 4。
fn hongguo_title_search_rank(title: &str, query: &str) -> i64 {
    let query_nfkc = go_nfkc(query);
    let words: Vec<&str> = query_nfkc
        .split(|r: char| r.is_whitespace() || is_punct(r))
        .filter(|w| !w.is_empty())
        .collect();
    let query_n = hongguo_search_text(query);
    let title_n = hongguo_search_text(title);
    if title_n == query_n {
        return 0;
    }
    if title_n.starts_with(&query_n) {
        return 1;
    }
    if title_n.contains(&query_n) {
        return 2;
    }
    let matches = words
        .iter()
        .filter(|w| title_n.contains(&hongguo_search_text(w)))
        .count();
    if !words.is_empty() && matches == words.len() {
        return 3;
    }
    4
}

/// Port of `PortHongguoSearchKeyword` (`core/portapi_merge.go:94`).
pub fn port_hongguo_search_keyword(keyword: String) -> Result<String, String> {
    hongguo_search_keyword(&keyword)
}

/// Port of `PortHongguoSearchText` (`core/portapi_merge.go:99`).
pub fn port_hongguo_search_text(text: String) -> Result<String, String> {
    Ok(hongguo_search_text(&text))
}

/// Port of `PortHongguoTitleSearchRank` (`core/portapi_merge.go:104`).
pub fn port_hongguo_title_search_rank(title: String, query: String) -> Result<i64, String> {
    Ok(hongguo_title_search_rank(&title, &query))
}
