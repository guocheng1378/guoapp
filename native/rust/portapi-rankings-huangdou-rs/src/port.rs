//! The Rust port of `core/portapi_rankings_huangdou.go`（黄豆榜单解析集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核实）：
//! - PortParseHuangdouRanking：Decoder.Decode（UseNumber → json.Number 字面量
//!   保留在 Node.lit）；语法错误 → `{"found":false}`；顶层 null → nil map →
//!   走「黄豆未返回有效榜单」错误信封。
//! - huangdouDataMap：仅当 m["data"] 是对象时取 data，否则整个对象（nil 保持 nil）。
//! - list 行校验：非对象行 / rankingSourceID `^[a-zA-Z0-9_-]{1,100}$` 不匹配 /
//!   title 去空白为空 / 重复 id → 「黄豆榜单包含无效或重复条目」；行数 >20 →
//!   「黄豆榜单分页格式已变化」。
//! - rank：(page-1)*20 + index + 1（i64 wrapping 对齐 Go int 溢出回绕）。
//! - huangdouDramaFromMap：sourceID = TrimPrefix(firstNonEmpty(id, drama_id), "rp_")，
//!   为空返回零值 Drama；remark 为空且 episode_count 非空 → "全N集"；
//!   TotalEpisode/EpisodeCount 存的是 any（空串也写入 → marshal 为 ""）。
//! - huangdouVIPFlag：is_vip/isVip 的 true/1/y → true、false/0/n → 记 false；
//!   pay_type vip → true、free → 记 false；vip_episodes 任一有效序号 → true；
//!   episodes 列表任一 type=="vip"（EqualFold）→ true；否则返回记录值。
//! - huangdouVIPEpisodes：vip_episodes 数组逐元素 strconv.Atoi(fmt.Sprint(v))，
//!   1..=10000 收集；Atoi 不 TrimSpace、溢出报错。
//! - normalizeViews：含「次播放」原样返回；小写含 w 或含 万 → 原样+次播放；
//!   ParseFloat 成功且 >0 → FormatFloat('f',-1,64)+次播放（Rust Display 同为
//!   无指数最短往返）；NaN 比较 false → 原样返回，与 Go 一致。
//! - providerReleaseDate：RFC3339Nano（小写 t/z 归一）→ 东八区日期，否则
//!   normalizeDate 兜底，年份 2000–2100 校验。
//! - releaseStatusFromRemark：未完结/更新至/连载 → ongoing；finishedEpisodeRemark
//!   正则（Go \d \s 为 ASCII，Rust 侧用 (?-u:)）或含「完结」→ finished。
//! - 信封：成功 `{"found":true,"page":{...}}`；错误 `{"found":true,"error":"..."}`；
//!   rankingPage marshal：boardId 恒空、page 恒 0、totalPages 恒 0（黄豆不填）、
//!   updatedText 恒空省略、fetchedAt 恒零值。

#![forbid(unsafe_code)]

use chrono::{DateTime, Datelike, FixedOffset};
use go_compat::gofmt::sprint_any;
use go_compat::gomap::{map_string, map_string_slice, obj_get};
use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse_first};
use go_compat::stdlib::go_parse_f64;
use regex::Regex;
use std::sync::OnceLock;

// ---------- 正则 ----------

/// Go: rankingSourceID = `^[a-zA-Z0-9_-]{1,100}$`
fn ranking_source_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9_-]{1,100}$").expect("valid regex"))
}

/// Go: finishedEpisodeRemark = `(?:全\s*\d+\s*集|\d+\s*集全|已完结|大结局)`；
/// Go 的 \d/\s 是 ASCII 类，Rust 侧用 (?-u:) 对齐。
fn finished_episode_remark() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:全(?-u:\s)*(?-u:\d)+(?-u:\s)*集|(?-u:\d)+(?-u:\s)*集全|已完结|大结局)")
            .expect("valid regex")
    })
}

// ---------- 基础辅助 ----------

/// Go: provider.FirstNonEmpty —— 取第一个去空白后非空的值（返回去空白版本）。
fn first_non_empty(values: &[&str]) -> String {
    for v in values {
        let t = v.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    String::new()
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

/// Go: normalizeDate —— 抽取 YYYY-M-D 片段，校验范围后补零返回。
fn normalize_date(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?-u:\d){4}-(?-u:\d){1,2}-(?-u:\d){1,2}").expect("valid regex")
    });
    let s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    for m in re.find_iter(s) {
        let parts: Vec<&str> = m.as_str().split('-').collect();
        if parts.len() != 3 {
            continue;
        }
        // Go strconv.Atoi：允许符号；这里日期片段为纯数字
        let nums: Vec<i32> = parts.iter().filter_map(|p| p.parse::<i32>().ok()).collect();
        if nums.len() == 3 {
            let (y, mo, d) = (nums[0], nums[1], nums[2]);
            if (2000..=2100).contains(&y) && (1..=12).contains(&mo) && (1..=31).contains(&d) {
                return format!("{y:04}-{mo:02}-{d:02}");
            }
        }
    }
    String::new()
}

/// Go 的 RFC3339 解析允许小写 t/z；chrono 只认大写，先归一化再交给 chrono。
fn parse_rfc3339_nano(value: &str) -> Option<DateTime<FixedOffset>> {
    let mut out = value.to_string();
    if out.len() > 10 && out.as_bytes()[10] == b't' {
        out.replace_range(10..11, "T");
    }
    if out.ends_with('z') {
        let len = out.len();
        out.replace_range(len - 1..len, "Z");
    }
    DateTime::parse_from_rfc3339(&out).ok()
}

fn cst() -> FixedOffset {
    FixedOffset::east_opt(8 * 60 * 60).expect("valid cst offset")
}

/// Go: providerReleaseDate —— 优先按 RFC3339 解析并转东八区，再走
/// normalizeDate 兜底，最后校验年份范围。
fn provider_release_date(value: &str) -> String {
    let mut value = value.trim().to_string();
    if let Some(stamp) = parse_rfc3339_nano(&value) {
        value = stamp.with_timezone(&cst()).format("%Y-%m-%d").to_string();
    }
    let date = normalize_date(&value);
    match chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
        Ok(d) if (2000..=2100).contains(&d.year()) => date,
        _ => String::new(),
    }
}

/// Go: normalizeViews —— 播放量文案归一。
fn normalize_views(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    if s.contains("次播放") {
        return s.to_string();
    }
    let lower = s.to_lowercase();
    if lower.contains('w') || s.contains('万') {
        return format!("{s}次播放");
    }
    match go_parse_f64(s) {
        // Go: err != nil || n <= 0 才原样返回；NaN 的 n<=0 比较为 false，
        // 会继续 FormatFloat('f',-1,64) 输出 "NaN"。Rust Display 与 Go 'f'
        // 同为无指数最短往返。
        Ok(n) if !n.is_nan() && n <= 0.0 => s.to_string(),
        Ok(n) => format!("{n}次播放"),
        Err(()) => s.to_string(),
    }
}

/// Go: releaseStatusFromRemark —— 备注推断连载状态。
fn release_status_from_remark(remark: &str) -> String {
    if remark.contains("未完结") || remark.contains("更新至") || remark.contains("连载") {
        return "ongoing".to_string();
    }
    if finished_episode_remark().is_match(remark) || remark.contains("完结") {
        return "finished".to_string();
    }
    "unknown".to_string()
}

// ---------- 黄豆 VIP 判定 ----------

/// Go: huangdouVIPEpisodes —— vip_episodes 数组的有效序号（1..=10000）。
fn huangdou_vip_episodes(item: Option<&Node>) -> Vec<i64> {
    let mut result = Vec::new();
    let Some(values) = item.and_then(|n| obj_get(n, "vip_episodes")) else {
        return result;
    };
    if values.kind != Kind::Array {
        return result;
    }
    for value in &values.arr {
        // Go: strconv.Atoi(fmt.Sprint(value)) —— json.Number 输出字面量
        if let Ok(index) = sprint_any(value).parse::<i64>()
            && index > 0
            && index <= 10000
        {
            result.push(index);
        }
    }
    result
}

/// Go: huangdouList —— 数组取对象元素；对象按 list/items/data 递归找非空数组。
fn huangdou_list(v: Option<&Node>) -> Vec<&Node> {
    let Some(node) = v else {
        return Vec::new();
    };
    match node.kind {
        Kind::Array => node.arr.iter().filter(|i| i.kind == Kind::Object).collect(),
        Kind::Object => {
            for key in ["list", "items", "data"] {
                let list = huangdou_list(obj_get(node, key));
                if !list.is_empty() {
                    return list;
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// Go: huangdouVIPFlag —— *bool → None/Some(true)/Some(false)。
fn huangdou_vip_flag(item: Option<&Node>) -> Option<bool> {
    let mut known: Option<bool> = None;
    for key in ["is_vip", "isVip"] {
        let value = map_string(item, &[key]).to_lowercase();
        if value == "true" || value == "1" || value == "y" {
            return Some(true);
        }
        if value == "false" || value == "0" || value == "n" {
            known = Some(false);
        }
    }
    match map_string(item, &["pay_type"]).to_lowercase().as_str() {
        "vip" => return Some(true),
        "free" => known = Some(false),
        _ => {}
    }
    // Go: vip_episodes 收集结果非空即有付费集（元素恒 >0）
    if !huangdou_vip_episodes(item).is_empty() {
        return Some(true);
    }
    for episode in huangdou_list(item.and_then(|n| obj_get(n, "episodes"))) {
        if map_string(Some(episode), &["type"]).to_lowercase() == "vip" {
            return Some(true);
        }
    }
    known
}

// ---------- 黄豆条目组装 ----------

/// Go: huangdouDataMap —— data 字段是对象则取 data，否则整个对象。
fn huangdou_data_map(v: Option<&Node>) -> Option<&Node> {
    let m = v.filter(|n| n.kind == Kind::Object);
    if let Some(data) = m
        .and_then(|n| obj_get(n, "data"))
        .filter(|n| n.kind == Kind::Object)
    {
        return Some(data);
    }
    m
}

/// Go: huangdouDramaFromMap —— 黄豆条目 map → Drama。
fn huangdou_drama_from_map(item: Option<&Node>) -> Drama {
    let id_raw = first_non_empty(&[&map_string(item, &["id"]), &map_string(item, &["drama_id"])]);
    let source_id = id_raw.strip_prefix("rp_").unwrap_or(&id_raw).to_string();
    if source_id.is_empty() {
        return Drama::default();
    }
    let title = first_non_empty(&[&map_string(item, &["name", "title", "t"]), &source_id]);
    let cover = first_non_empty(&[&map_string(
        item,
        &["img_y", "img_x", "img", "cover", "pic"],
    )]);
    let remark_raw = first_non_empty(&[
        &map_string(item, &["update_label"]),
        &map_string(item, &["corner"]),
    ]);
    let release_status = release_status_from_remark(&remark_raw);
    let mut remark = remark_raw;
    if remark.is_empty() {
        let eps = map_string(item, &["episode_count"]);
        if !eps.is_empty() {
            remark = format!("全{eps}集");
        }
    }
    let category = first_non_empty(&[
        &map_string(item, &["category", "category_name", "categoryName"]),
        "未分类",
    ]);
    let desc = first_non_empty(&[
        &map_string(item, &["description"]),
        &map_string(item, &["summary"]),
    ]);
    let eps = map_string(item, &["episode_count"]);
    // Go: mapStringSlice 缺失/空 → nil → tags omitempty；非空才 Some
    let tags_raw = map_string_slice(item, &["tags"]);
    let tags = if tags_raw.is_empty() {
        None
    } else {
        Some(tags_raw)
    };
    Drama {
        vip: huangdou_vip_flag(item),
        id: format!("huangdou:{}", source_id.trim()),
        source: "huangdou".to_string(),
        source_id,
        title: title.clone(),
        name: title,
        desc: desc.clone(),
        intro: desc,
        cover: Some(string_node(&cover)),
        cover_url: Some(string_node(&cover)),
        category_name: category,
        channel_name: "tideember.cc".to_string(),
        remark,
        total_episode: Some(string_node(&eps)),
        episode_count: Some(string_node(&eps)),
        tags,
        release_status,
        heat: map_string(item, &["hot_rate"]),
        views: normalize_views(&map_string(item, &["click"])),
        online_date: provider_release_date(&map_string(item, &["issue_date"])),
        ..Default::default()
    }
}

// ---------- 榜单组装与 marshal ----------

fn marshal_ranking_item(rank: i64, metric: &str, drama: &str) -> String {
    let mut parts = vec![format!("\"rank\":{rank}")];
    if !metric.is_empty() {
        parts.push(format!("\"metric\":{}", go_quote(metric)));
    }
    parts.push(format!("\"drama\":{drama}"));
    format!("{{{}}}", parts.join(","))
}

/// rankingPage marshal（黄豆路径：boardId 空、page 0、totalPages 0、updatedText 空）。
fn marshal_ranking_page(items: Vec<String>, has_more: bool) -> String {
    format!(
        "{{\"boardId\":\"\",\"page\":0,\"items\":[{}],\"hasMore\":{has_more},\"totalPages\":0,\"fetchedAt\":\"0001-01-01T00:00:00Z\"}}",
        items.join(",")
    )
}

/// Go: parseHuangdouRanking —— Ok(page marshal)；Err(错误消息)。
fn parse_huangdou_ranking(decoded: Option<&Node>, page: i64) -> Result<String, &'static str> {
    let data = huangdou_data_map(decoded);
    let rows: Vec<&Node> = match data.and_then(|n| obj_get(n, "list")) {
        Some(node) if node.kind == Kind::Array => node.arr.iter().collect(),
        _ => return Err("黄豆未返回有效榜单"),
    };
    if rows.len() > 20 {
        return Err("黄豆榜单分页格式已变化");
    }
    let mut items: Vec<String> = Vec::with_capacity(rows.len());
    let mut seen: Vec<String> = Vec::new();
    for (index, value) in rows.iter().enumerate() {
        let valid = value.kind == Kind::Object;
        let row = if valid { Some(*value) } else { None };
        let id_raw = first_non_empty(&[&map_string(row, &["id"]), &map_string(row, &["drama_id"])]);
        let id = id_raw.strip_prefix("rp_").unwrap_or(&id_raw).to_string();
        let title = map_string(row, &["name", "title", "t"]);
        if !valid
            || !ranking_source_id().is_match(&id)
            || title.trim().is_empty()
            || seen.iter().any(|s| s == &id)
        {
            return Err("黄豆榜单包含无效或重复条目");
        }
        seen.push(id.clone());
        let mut drama = huangdou_drama_from_map(row);
        drama.id = format!("huangdou:{}", id.trim());
        drama.source = "huangdou".to_string();
        drama.source_id = id;
        let metric = if drama.heat.is_empty() {
            String::new()
        } else {
            format!("{}热度", drama.heat)
        };
        // Go: (page-1)*20 + index + 1，int 溢出回绕
        let rank = page
            .wrapping_sub(1)
            .wrapping_mul(20)
            .wrapping_add(index as i64)
            .wrapping_add(1);
        items.push(marshal_ranking_item(rank, &metric, &marshal_drama(&drama)));
    }
    Ok(marshal_ranking_page(items, rows.len() == 20))
}

// ---------- 端口函数 ----------

/// Port of `PortParseHuangdouRanking` (`core/portapi_rankings_huangdou.go:15`).
pub fn port_parse_huangdou_ranking(decoded_json: String, page: i64) -> Result<String, String> {
    // Go: Decoder.Decode —— 语法错误按 {"found":false} 处理
    let decoded = match parse_first(decoded_json.as_bytes()) {
        Ok(node) => Some(node),
        Err(_) => return Ok("{\"found\":false}".to_string()),
    };
    match parse_huangdou_ranking(decoded.as_ref(), page) {
        Ok(page_json) => Ok(format!("{{\"found\":true,\"page\":{page_json}}}")),
        Err(msg) => Ok(format!("{{\"found\":true,\"error\":{}}}", go_quote(msg))),
    }
}

/// Port of `PortHuangdouDramaFromMap` (`core/portapi_rankings_huangdou.go:30`).
pub fn port_huangdou_drama_from_map(item_json: String) -> Result<String, String> {
    // Go: Decode 到 map[string]any —— 语法错误或顶层非对象 → item = nil
    let item = match parse_first(item_json.as_bytes()) {
        Ok(node) if node.kind == Kind::Object => Some(node),
        _ => None,
    };
    Ok(marshal_drama(&huangdou_drama_from_map(item.as_ref())))
}

/// Port of `PortHuangdouVIPFlag` (`core/portapi_rankings_huangdou.go:45`).
pub fn port_huangdou_vip_flag(item_json: String) -> Result<String, String> {
    let item = match parse_first(item_json.as_bytes()) {
        Ok(node) if node.kind == Kind::Object => Some(node),
        _ => None,
    };
    Ok(match huangdou_vip_flag(item.as_ref()) {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    })
}

/// Port of `PortNormalizeViews` (`core/portapi_rankings_huangdou.go:60`).
pub fn port_normalize_views(s: String) -> Result<String, String> {
    Ok(normalize_views(&s))
}

/// Port of `PortRankingReleaseDate` (`core/portapi_rankings_huangdou.go:63`).
pub fn port_ranking_release_date(value: String) -> Result<String, String> {
    Ok(provider_release_date(&value))
}

/// Port of `PortNormalizeDate` (`core/portapi_rankings_huangdou.go:66`).
pub fn port_normalize_date(s: String) -> Result<String, String> {
    Ok(normalize_date(&s))
}

/// Port of `PortReleaseStatusFromRemark` (`core/portapi_rankings_huangdou.go:69`).
pub fn port_release_status_from_remark(remark: String) -> Result<String, String> {
    Ok(release_status_from_remark(&remark))
}
