//! The Rust port of `core/portapi_rankings_hongguo.go`（红果榜单解析集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核实）：
//! - parseRouterData：`(?s)(?:window\.)?_ROUTER_DATA\s*=\s*` 最左匹配后
//!   Decoder.Decode（UseNumber → json.Number 字面量保留在 Node.lit）；顶层
//!   非对象 / null / 语法错误 → nil；尾部垃圾忽略（parse_first）。
//! - PortParseRouterData 输出 json.Marshal(map[string]any)：键字节序排序、
//!   重复键后者覆盖、HTML 转义、json.Number 输出字面量（不走 float 往返）。
//! - hongguoRankingContent 结构体解码：任何类型错误 → 整体失败（Go saveError
//!   继续解码但最终返回错误）；null 字段保持零值不报错；int 字段 ParseInt
//!   语义（"1.5"/"1e2"/溢出报错）；重复键后者覆盖；rankList null → nil
//!   （触发文档回退）；字段名匹配支持大小写折叠（Go EqualFold）。
//! - merge loader：data-fn-name="mergeLoaderData" + data-script-src=
//!   "modern-run-window-fn"，args=[route, fields]；fields 找 key=="content"
//!   && routerDataFnName=="p"；args 长度≠1 或内容解码失败 → 返回零值
//!   content + found=true（走文档回退而非格式错误）。
//! - 延迟脚本：data-fn-name="r" + data-script-src="modern-run-router-data-fn"，
//!   args=[route, field, content]，route==loaderKey && field=="content"；
//!   args[2] 解码失败 → 格式错误信封。
//! - loader 校验：len(loader)>0 且 (rankKey != upstreamKey || pageNum !=
//!   Itoa(page)) → 格式错误。
//! - hongguoRankingPageFrom：pageNum==page、totalPages∈[page,500]；
//!   previous=(page-1)*20（i64 wrapping）；id=firstNonEmpty(seriesId,id)
//!   （TrimSpace）；hongguoNumericID `^[0-9]{1,32}$`；id/seriesId 一致性、
//!   title 非空、rank 递增且 ≤page*20、去重；drama：ID="hongguo:"+id、
//!   Score=TrimPrefix(score,"评分")、ChannelName="红果"、cover 经
//!   coverPathFromAny→hongguoCoverAddress；tags 非空 → CategoryName=tags[0]；
//!   空 items 且 hasMore → 格式错误。
//! - 信封：成功 `{"found":true,"page":{...}}`；错误
//!   `{"found":true,"error":"红果榜单格式或分页已变化，请稍后重试"}`；
//!   回退 `{"found":false}`。rankingPage marshal：boardId 恒空、page 恒 0、
//!   fetchedAt 恒零值；rankingItem：rank、metric(omitempty)、drama。
//! - PortMapString/PortMapStringSlice 的 keysJSON：Go Unmarshal 语法错误 →
//!   nil；元素类型错误 → saveError 继续解码（元素零值 ""），包装层忽略错误。
//! - PortHongguoCoverAddress 的 valuesJSON：任何解码错误 → 包装层显式置 nil。

#![forbid(unsafe_code)]

use go_compat::gocover::{cover_path_from_any, valid_native_cover_url};
use go_compat::gohtml::extract_attr;
use go_compat::gomap::{map_string, nested_map};
use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse, parse_first};
use go_compat::stdlib::url_parse;
use regex::Regex;
use std::sync::OnceLock;

// ---------- 正则 ----------

fn ranking_script_tags() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<script(?-u:\b)[^>]*>").expect("valid regex"))
}

fn hongguo_numeric_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]{1,32}$").expect("valid regex"))
}

fn re_router_data() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)(?:window\.)?_ROUTER_DATA\s*=\s*").expect("valid regex"))
}

// ---------- 基础辅助 ----------

/// Go: parseRouterData —— UseNumber 解码，仅对象产生非 nil map。
fn parse_router_data(body: &str) -> Option<Node> {
    let m = re_router_data().find(body)?;
    let node = parse_first(&body.as_bytes()[m.end()..]).ok()?;
    if node.kind == Kind::Object {
        Some(node)
    } else {
        None
    }
}

/// json.Marshal(map[string]any)（UseNumber 世界）：键字节序、重复键后者覆盖、
/// json.Number 输出字面量、HTML 转义。
fn marshal_router(node: &Node) -> String {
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
                .map(marshal_router)
                .collect::<Vec<_>>()
                .join(",")
        ),
        Kind::Object => {
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = marshal_router(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{}:{}", go_quote(&k), v))
                .collect();
            format!("{{{}}}", parts.join(","))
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

/// Go: firstNonEmpty —— 第一个 TrimSpace 非空的值（返回 TrimSpace 后的值）。
fn first_non_empty(values: &[&str]) -> String {
    for v in values {
        let t = v.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    String::new()
}

/// Go: hongguoCoverAddress —— 逐个候选：trim、长度 ≤8192、`//` 补 https:、
/// url.Parse + validNativeCoverURL。
fn hongguo_cover_address(values: &[String]) -> String {
    for value in values {
        let value = value.trim();
        if value.is_empty() || value.len() > 8192 {
            continue;
        }
        let candidate = if value.starts_with("//") {
            format!("https:{value}")
        } else {
            value.to_string()
        };
        if let Ok(u) = url_parse(&candidate)
            && valid_native_cover_url(&u)
        {
            return candidate;
        }
    }
    String::new()
}

// ---------- hongguoRankingContent 解码 ----------

#[derive(Default)]
struct HongguoRow {
    id: String,
    series_id: String,
    rank: i64,
    title: String,
    heat: String,
    score: String,
    tags: Option<Vec<String>>,
    description: String,
    #[allow(dead_code)]
    episode_ids: Option<Vec<String>>,
    cover: Option<Node>,
}

#[derive(Default)]
struct HongguoContent {
    success: bool,
    rows: Option<Vec<HongguoRow>>,
    page_num: i64,
    total_pages: i64,
}

/// Go int 字段解码：null → 零值；数字按 ParseInt(10,64)（"1.5"/"1e2"/溢出报错）。
fn decode_int(value: &Node) -> Option<i64> {
    match value.kind {
        Kind::Null => Some(0),
        Kind::Number => value.lit.parse::<i64>().ok(),
        _ => None,
    }
}

/// Go []string 字段解码：null → nil；元素 string/null，其余类型错误（元素零值）。
fn decode_str_slice(value: &Node, failed: &mut bool) -> Option<Vec<String>> {
    match value.kind {
        Kind::Null => None,
        Kind::Array => {
            let mut out = Vec::with_capacity(value.arr.len());
            for el in &value.arr {
                match el.kind {
                    Kind::String => out.push(el.str_val.clone()),
                    Kind::Null => out.push(String::new()),
                    _ => *failed = true,
                }
            }
            Some(out)
        }
        _ => {
            *failed = true;
            None
        }
    }
}

/// 字段名匹配：Go 先精确匹配 tag，再大小写折叠（EqualFold）。
fn fold_eq(key: &str, tag: &str) -> bool {
    key == tag || key.eq_ignore_ascii_case(tag)
}

fn decode_row(node: &Node) -> Result<HongguoRow, ()> {
    match node.kind {
        Kind::Null => Ok(HongguoRow::default()),
        Kind::Object => {
            let mut r = HongguoRow::default();
            let mut failed = false;
            for (key, value) in &node.obj {
                if fold_eq(key, "id") {
                    match value.kind {
                        Kind::String => r.id = value.str_val.clone(),
                        Kind::Null => {}
                        _ => failed = true,
                    }
                } else if fold_eq(key, "seriesId") {
                    match value.kind {
                        Kind::String => r.series_id = value.str_val.clone(),
                        Kind::Null => {}
                        _ => failed = true,
                    }
                } else if fold_eq(key, "rank") {
                    match decode_int(value) {
                        Some(v) => r.rank = v,
                        None => failed = true,
                    }
                } else if fold_eq(key, "title") {
                    match value.kind {
                        Kind::String => r.title = value.str_val.clone(),
                        Kind::Null => {}
                        _ => failed = true,
                    }
                } else if fold_eq(key, "heatText") {
                    match value.kind {
                        Kind::String => r.heat = value.str_val.clone(),
                        Kind::Null => {}
                        _ => failed = true,
                    }
                } else if fold_eq(key, "scoreText") {
                    match value.kind {
                        Kind::String => r.score = value.str_val.clone(),
                        Kind::Null => {}
                        _ => failed = true,
                    }
                } else if fold_eq(key, "tags") {
                    r.tags = decode_str_slice(value, &mut failed);
                } else if fold_eq(key, "description") {
                    match value.kind {
                        Kind::String => r.description = value.str_val.clone(),
                        Kind::Null => {}
                        _ => failed = true,
                    }
                } else if fold_eq(key, "episodeVids") {
                    r.episode_ids = decode_str_slice(value, &mut failed);
                } else if fold_eq(key, "cover") {
                    r.cover = if value.kind == Kind::Null {
                        None
                    } else {
                        Some(value.clone())
                    };
                }
            }
            if failed { Err(()) } else { Ok(r) }
        }
        _ => Err(()),
    }
}

/// Go: json.Unmarshal(data, &hongguoRankingContent) —— null → 零值；非对象 →
/// 类型错误；任何字段类型错误 → 整体失败。
fn decode_content(node: &Node) -> Result<HongguoContent, ()> {
    match node.kind {
        Kind::Null => Ok(HongguoContent::default()),
        Kind::Object => {
            let mut c = HongguoContent::default();
            let mut failed = false;
            for (key, value) in &node.obj {
                if fold_eq(key, "isSuccess") {
                    match value.kind {
                        Kind::Bool => c.success = value.bool_val,
                        Kind::Null => {}
                        _ => failed = true,
                    }
                } else if fold_eq(key, "rankList") {
                    match value.kind {
                        Kind::Null => c.rows = None,
                        Kind::Array => {
                            let mut rows = Vec::with_capacity(value.arr.len());
                            for el in &value.arr {
                                match decode_row(el) {
                                    Ok(r) => rows.push(r),
                                    Err(()) => {
                                        failed = true;
                                        rows.push(HongguoRow::default());
                                    }
                                }
                            }
                            c.rows = Some(rows);
                        }
                        _ => failed = true,
                    }
                } else if fold_eq(key, "pagination") {
                    match value.kind {
                        Kind::Null => {}
                        Kind::Object => {
                            for (pk, pv) in &value.obj {
                                if fold_eq(pk, "pageNum") {
                                    match decode_int(pv) {
                                        Some(v) => c.page_num = v,
                                        None => failed = true,
                                    }
                                } else if fold_eq(pk, "totalPages") {
                                    match decode_int(pv) {
                                        Some(v) => c.total_pages = v,
                                        None => failed = true,
                                    }
                                }
                            }
                        }
                        _ => failed = true,
                    }
                }
            }
            if failed { Err(()) } else { Ok(c) }
        }
        _ => Err(()),
    }
}

// ---------- 脚本提取 ----------

/// Go: parseHongguoMergeLoader —— merge loader 脚本提取；提取到但内容解码
/// 失败 → 零值 content（found=true，走文档回退）。
fn parse_hongguo_merge_loader(body: &str, loader_key: &str) -> Option<HongguoContent> {
    for tag in ranking_script_tags().find_iter(body) {
        let tag = tag.as_str();
        if extract_attr(tag, &["data-fn-name"]) != "mergeLoaderData"
            || extract_attr(tag, &["data-script-src"]) != "modern-run-window-fn"
        {
            continue;
        }
        let args_node = match parse(extract_attr(tag, &["data-fn-args"]).as_bytes()) {
            Ok(n) => n,
            Err(_) => continue,
        };
        if args_node.kind != Kind::Array || args_node.arr.len() != 2 {
            continue;
        }
        let route = match args_node.arr[0].kind {
            Kind::String => args_node.arr[0].str_val.clone(),
            _ => continue,
        };
        if route != loader_key {
            continue;
        }
        // fields: []{key, routerDataFnName string; routerDataFnArgs []RawMessage}
        let fields_node = &args_node.arr[1];
        let fields: Vec<(String, String, Vec<Node>)> = match fields_node.kind {
            Kind::Null => Vec::new(),
            Kind::Array => {
                let mut out = Vec::with_capacity(fields_node.arr.len());
                let mut ok = true;
                for el in &fields_node.arr {
                    match el.kind {
                        Kind::Null => out.push((String::new(), String::new(), Vec::new())),
                        Kind::Object => {
                            let mut key = String::new();
                            let mut name = String::new();
                            let mut fargs: Vec<Node> = Vec::new();
                            let mut bad = false;
                            for (fk, fv) in &el.obj {
                                if fold_eq(fk, "key") {
                                    match fv.kind {
                                        Kind::String => key = fv.str_val.clone(),
                                        Kind::Null => {}
                                        _ => bad = true,
                                    }
                                } else if fold_eq(fk, "routerDataFnName") {
                                    match fv.kind {
                                        Kind::String => name = fv.str_val.clone(),
                                        Kind::Null => {}
                                        _ => bad = true,
                                    }
                                } else if fold_eq(fk, "routerDataFnArgs") {
                                    match fv.kind {
                                        Kind::Null => {}
                                        Kind::Array => fargs = fv.arr.clone(),
                                        _ => bad = true,
                                    }
                                }
                            }
                            if bad {
                                ok = false;
                                break;
                            }
                            out.push((key, name, fargs));
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    out
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        for (key, name, fargs) in fields {
            if key != "content" || name != "p" {
                continue;
            }
            if fargs.len() != 1 {
                return Some(HongguoContent::default());
            }
            let raw = match fargs[0].kind {
                Kind::String => fargs[0].str_val.clone(),
                _ => return Some(HongguoContent::default()),
            };
            let content_node = match parse(raw.as_bytes()) {
                Ok(n) => n,
                Err(_) => return Some(HongguoContent::default()),
            };
            let content = match decode_content(&content_node) {
                Ok(c) => c,
                Err(()) => return Some(HongguoContent::default()),
            };
            return Some(content);
        }
    }
    None
}

/// Go: hongguoRankingContentFrom —— 内联 content → merge loader → 延迟脚本。
/// Ok(Some) 提取成功；Ok(None) 三处都没有数据；Err(()) 提取到但格式错误。
fn hongguo_ranking_content_from(
    body: &str,
    loader: Option<&Node>,
    loader_key: &str,
) -> Result<Option<HongguoContent>, ()> {
    if let Some(inline) = nested_map(loader, &["content"])
        && !inline.obj.is_empty()
    {
        return decode_content(inline).map(Some);
    }
    if let Some(merged) = parse_hongguo_merge_loader(body, loader_key) {
        return Ok(Some(merged));
    }
    for tag in ranking_script_tags().find_iter(body) {
        let tag = tag.as_str();
        if extract_attr(tag, &["data-fn-name"]) != "r"
            || extract_attr(tag, &["data-script-src"]) != "modern-run-router-data-fn"
        {
            continue;
        }
        let args_node = match parse(extract_attr(tag, &["data-fn-args"]).as_bytes()) {
            Ok(n) => n,
            Err(_) => continue,
        };
        if args_node.kind != Kind::Array || args_node.arr.len() != 3 {
            continue;
        }
        let route = match args_node.arr[0].kind {
            Kind::String => args_node.arr[0].str_val.clone(),
            _ => continue,
        };
        let field = match args_node.arr[1].kind {
            Kind::String => args_node.arr[1].str_val.clone(),
            _ => continue,
        };
        if route != loader_key || field != "content" {
            continue;
        }
        return decode_content(&args_node.arr[2]).map(Some);
    }
    Ok(None)
}

// ---------- 组装与 marshal ----------

fn marshal_ranking_item(rank: i64, metric: &str, drama: &str) -> String {
    let mut parts = vec![format!("\"rank\":{rank}")];
    if !metric.is_empty() {
        parts.push(format!("\"metric\":{}", go_quote(metric)));
    }
    parts.push(format!("\"drama\":{drama}"));
    format!("{{{}}}", parts.join(","))
}

fn marshal_ranking_page(
    items: Vec<String>,
    has_more: bool,
    total_pages: i64,
    updated_text: &str,
) -> String {
    let mut parts = vec![
        "\"boardId\":\"\"".to_string(),
        "\"page\":0".to_string(),
        format!("\"items\":[{}]", items.join(",")),
        format!("\"hasMore\":{has_more}"),
        format!("\"totalPages\":{total_pages}"),
    ];
    if !updated_text.is_empty() {
        parts.push(format!("\"updatedText\":{}", go_quote(updated_text)));
    }
    parts.push("\"fetchedAt\":\"0001-01-01T00:00:00Z\"".to_string());
    format!("{{{}}}", parts.join(","))
}

/// Go: hongguoRankingPageFrom —— 分页与行序校验 + 条目组装。
fn hongguo_ranking_page_from(
    content: &HongguoContent,
    loader: Option<&Node>,
    page: i64,
) -> Result<String, ()> {
    if content.page_num != page || content.total_pages < page || content.total_pages > 500 {
        return Err(());
    }
    let updated_text = map_string(loader, &["updatedText"]);
    let has_more = page < content.total_pages;
    let rows = content.rows.as_deref().unwrap_or(&[]);
    let mut items: Vec<String> = Vec::with_capacity(rows.len());
    let mut seen: Vec<String> = Vec::new();
    let mut previous: i64 = page.wrapping_sub(1).wrapping_mul(20);
    for row in rows {
        let id = first_non_empty(&[&row.series_id, &row.id]);
        if !hongguo_numeric_id().is_match(&id)
            || (!row.id.is_empty() && !row.series_id.is_empty() && row.id != row.series_id)
            || row.title.trim().is_empty()
            || row.rank <= previous
            || row.rank > page.wrapping_mul(20)
            || seen.iter().any(|s| s == &id)
        {
            return Err(());
        }
        seen.push(id.clone());
        previous = row.rank;
        let mut drama = Drama {
            id: format!("hongguo:{id}"),
            source: "hongguo".to_string(),
            source_id: id.clone(),
            title: row.title.clone(),
            name: row.title.clone(),
            desc: row.description.clone(),
            intro: row.description.clone(),
            tags: row.tags.clone(),
            heat: row.heat.clone(),
            score: row
                .score
                .strip_prefix("评分")
                .unwrap_or(&row.score)
                .to_string(),
            channel_name: "红果".to_string(),
            ..Default::default()
        };
        let cover = hongguo_cover_address(&[cover_path_from_any(row.cover.as_ref())]);
        if !cover.is_empty() {
            drama.cover = Some(string_node(&cover));
            drama.cover_url = Some(string_node(&cover));
        }
        if let Some(tags) = &row.tags
            && !tags.is_empty()
        {
            drama.category_name = tags[0].clone();
        }
        items.push(marshal_ranking_item(
            row.rank,
            &row.heat,
            &marshal_drama(&drama),
        ));
    }
    if items.is_empty() && has_more {
        return Err(());
    }
    Ok(marshal_ranking_page(
        items,
        has_more,
        content.total_pages,
        &updated_text,
    ))
}

// ---------- 信封 ----------

const ERR_HONGGUO_RANKING_FORMAT: &str = "红果榜单格式或分页已变化，请稍后重试";

fn envelope_error() -> String {
    format!(
        "{{\"found\":true,\"error\":{}}}",
        go_quote(ERR_HONGGUO_RANKING_FORMAT)
    )
}

// ---------- 端口函数 ----------

/// Port of `PortParseRouterData` (`core/portapi_rankings_hongguo.go:40`).
pub fn port_parse_router_data(body: String) -> Result<String, String> {
    match parse_router_data(&body) {
        Some(node) => Ok(marshal_router(&node)),
        None => Ok("null".to_string()),
    }
}

/// Port of `PortParseHongguoRankingData` (`core/portapi_rankings_hongguo.go:50`).
pub fn port_parse_hongguo_ranking_data(
    body: String,
    path: String,
    upstream_key: String,
    page: i64,
) -> Result<String, String> {
    let loader_key = format!("rank_{path}/page");
    let root = parse_router_data(&body);
    let loader = nested_map(root.as_ref(), &["loaderData", &loader_key]);
    if let Some(l) = loader
        && !l.obj.is_empty()
        && (map_string(loader, &["rankKey"]) != upstream_key
            || map_string(loader, &["pageNum"]) != page.to_string())
    {
        return Ok(envelope_error());
    }
    let content = match hongguo_ranking_content_from(&body, loader, &loader_key) {
        Ok(c) => c,
        Err(()) => return Ok(envelope_error()),
    };
    let Some(content) = content else {
        return Ok("{\"found\":false}".to_string());
    };
    if !content.success || content.rows.is_none() {
        return Ok("{\"found\":false}".to_string());
    }
    match hongguo_ranking_page_from(&content, loader, page) {
        Ok(page_json) => Ok(format!("{{\"found\":true,\"page\":{page_json}}}")),
        Err(()) => Ok(envelope_error()),
    }
}

/// Go: decodeRankingMapAndKeys 的 item 半边 —— Decoder.Decode 进
/// map[string]any：非对象 / null / 语法错误 → nil；尾部垃圾忽略。
fn decode_item(item_json: &str) -> Option<Node> {
    match parse_first(item_json.as_bytes()) {
        Ok(n) if n.kind == Kind::Object => Some(n),
        _ => None,
    }
}

/// Go: decodeRankingMapAndKeys 的 keys 半边 —— Unmarshal 进 []string：语法
/// 错误 / 非数组 → nil；元素类型错误 → saveError 继续解码（元素零值 ""），
/// 包装层忽略错误。
fn decode_keys(keys_json: &str) -> Vec<String> {
    let node = match parse(keys_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Vec::new(),
    };
    match node.kind {
        Kind::Array => node
            .arr
            .iter()
            .map(|e| match e.kind {
                Kind::String => e.str_val.clone(),
                _ => String::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Port of `PortMapString` (`core/portapi_rankings_hongguo.go:65`).
pub fn port_map_string(item_json: String, keys_json: String) -> Result<String, String> {
    let item = decode_item(&item_json);
    let keys = decode_keys(&keys_json);
    // map_string 期望 &[&str]，把 Vec<String> 借用为切片
    let key_refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    Ok(map_string(item.as_ref(), &key_refs))
}

/// Port of `PortMapStringSlice` (`core/portapi_rankings_hongguo.go:71`).
pub fn port_map_string_slice(item_json: String, keys_json: String) -> Result<String, String> {
    let item = decode_item(&item_json);
    let keys = decode_keys(&keys_json);
    // map_string_slice 期望 &[&str]，把 Vec<String> 借用为切片
    let key_refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    let out = go_compat::gomap::map_string_slice(item.as_ref(), &key_refs);
    if out.is_empty() {
        // Go: var out []string → nil → json.Marshal 输出 null
        return Ok("null".to_string());
    }
    let parts: Vec<String> = out.iter().map(|s| go_quote(s)).collect();
    Ok(format!("[{}]", parts.join(",")))
}

/// Port of `PortCoverPathFromAny` (`core/portapi_rankings_hongguo.go:81`).
pub fn port_cover_path_from_any(value_json: String) -> Result<String, String> {
    let node = match parse_first(value_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    Ok(cover_path_from_any(Some(&node)))
}

/// Port of `PortHongguoCoverAddress` (`core/portapi_rankings_hongguo.go:92`).
pub fn port_hongguo_cover_address(values_json: String) -> Result<String, String> {
    let values: Vec<String> = match parse(values_json.as_bytes()) {
        Ok(node) => match node.kind {
            Kind::Null => Vec::new(),
            Kind::Array => {
                let mut ok = true;
                let mut out = Vec::with_capacity(node.arr.len());
                for el in &node.arr {
                    match el.kind {
                        Kind::String => out.push(el.str_val.clone()),
                        Kind::Null => out.push(String::new()),
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    out
                } else {
                    // Go 包装层：解码错误 → values = nil
                    Vec::new()
                }
            }
            _ => Vec::new(),
        },
        Err(_) => Vec::new(),
    };
    Ok(hongguo_cover_address(&values))
}
