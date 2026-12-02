//! The Rust port of `core/provider_rankings_douban.go`（豆瓣榜单解析集群）。
//!
//! 语义对齐说明（按 go1.27 源码逐项核实）：豆瓣榜单 JSON 解析、条目降级、
//! 封面回退与信封封装；红果文档回退已拆分至 portapi-rankings-hongguo-doc-rs。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse};

// ---------- 错误文案 ----------

/// Go: errDoubanRankingFormat。
const ERR_DOUBAN_FORMAT: &str = "豆瓣榜单格式已变化，请稍后重试";

// ---------- 基础辅助 ----------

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

/// Go: providerDramaID（provider/helpers.go:331）—— source + ":" + TrimSpace(id)。
fn provider_drama_id(source: &str, source_id: &str) -> String {
    format!("{source}:{}", source_id.trim())
}

// ---------- marshal（与红果榜单 crate 同构，私有副本） ----------

/// Go: rankingItem marshal —— rank、metric(omitempty)、drama。
fn marshal_ranking_item(rank: i64, metric: &str, drama: &str) -> String {
    let mut parts = vec![format!("\"rank\":{rank}")];
    if !metric.is_empty() {
        parts.push(format!("\"metric\":{}", go_quote(metric)));
    }
    parts.push(format!("\"drama\":{drama}"));
    format!("{{{}}}", parts.join(","))
}

/// Go: rankingPage marshal —— boardId 恒空、page 恒 0、fetchedAt 恒零值。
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

fn envelope_page(page_json: String) -> String {
    format!("{{\"found\":true,\"page\":{page_json}}}")
}

fn envelope_error(message: &str) -> String {
    format!("{{\"found\":true,\"error\":{}}}", go_quote(message))
}

// ---------- 豆瓣解码 ----------

/// doubanCollectionItem 的 Rust 镜像；pic/cover/rating 为指针（None = nil）。
struct DoubanItem {
    id: String,
    title: String,
    rank_value: i64,
    cover_url: String,
    card_subtitle: String,
    description: String,
    pic: Option<(String, String)>,       // (large, normal)
    cover: Option<String>,               // url
    rating: Option<(f64, i64)>,          // (value, count)
    tags: Option<Vec<(String, String)>>, // (name, type)
}

/// doubanCollectionResponse 的 Rust 镜像；items None = nil。
struct DoubanResponse {
    start: i64,
    total: i64,
    items: Option<Vec<DoubanItem>>,
}

/// 字段名匹配：Go 先精确匹配 tag，再大小写折叠（EqualFold）。
fn fold_eq(key: &str, tag: &str) -> bool {
    key == tag || key.eq_ignore_ascii_case(tag)
}

/// Go string 字段解码：null → 零值；非字符串 → 类型错误。
fn decode_string(value: &Node) -> Result<String, ()> {
    match value.kind {
        Kind::String => Ok(value.str_val.clone()),
        Kind::Null => Ok(String::new()),
        _ => Err(()),
    }
}

/// Go int 字段解码：null → 零值；数字按 ParseInt(10,64)（"1.5"/"1e2"/溢出报错）。
fn decode_int(value: &Node) -> Result<i64, ()> {
    match value.kind {
        Kind::Null => Ok(0),
        Kind::Number => value.lit.parse::<i64>().map_err(|_| ()),
        _ => Err(()),
    }
}

/// Go float64 字段解码：null → 零值；数字按 ParseFloat（上溢报错）。
fn decode_f64(value: &Node) -> Result<f64, ()> {
    match value.kind {
        Kind::Null => Ok(0.0),
        Kind::Number => {
            let v: f64 = value.lit.parse().map_err(|_| ())?;
            if v.is_infinite() {
                // Go ParseFloat 上溢返回 ErrRange → json 报类型错误
                return Err(());
            }
            Ok(v)
        }
        _ => Err(()),
    }
}

/// 解码 pic 对象（large/normal 两档）。
fn decode_pic(node: &Node) -> Result<Option<(String, String)>, ()> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Object => {
            let mut large = String::new();
            let mut normal = String::new();
            for (k, v) in &node.obj {
                if fold_eq(k, "large") {
                    large = decode_string(v)?;
                } else if fold_eq(k, "normal") {
                    normal = decode_string(v)?;
                }
            }
            Ok(Some((large, normal)))
        }
        _ => Err(()),
    }
}

/// 解码 cover 对象（单 url）。
fn decode_cover(node: &Node) -> Result<Option<String>, ()> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Object => {
            let mut url = String::new();
            for (k, v) in &node.obj {
                if fold_eq(k, "url") {
                    url = decode_string(v)?;
                }
            }
            Ok(Some(url))
        }
        _ => Err(()),
    }
}

/// 解码 rating 对象（value/count）。
fn decode_rating(node: &Node) -> Result<Option<(f64, i64)>, ()> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Object => {
            let mut value = 0.0;
            let mut count = 0i64;
            for (k, v) in &node.obj {
                if fold_eq(k, "value") {
                    value = decode_f64(v)?;
                } else if fold_eq(k, "count") {
                    count = decode_int(v)?;
                }
            }
            Ok(Some((value, count)))
        }
        _ => Err(()),
    }
}

/// 解码 tags 数组（name/type 元素；元素非对象 → 类型错误）。
fn decode_tags(node: &Node) -> Result<Option<Vec<(String, String)>>, ()> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Array => {
            let mut out = Vec::with_capacity(node.arr.len());
            for el in &node.arr {
                match el.kind {
                    Kind::Object => {
                        let mut name = String::new();
                        let mut ty = String::new();
                        for (k, v) in &el.obj {
                            if fold_eq(k, "name") {
                                name = decode_string(v)?;
                            } else if fold_eq(k, "type") {
                                ty = decode_string(v)?;
                            }
                        }
                        out.push((name, ty));
                    }
                    _ => return Err(()),
                }
            }
            Ok(Some(out))
        }
        _ => Err(()),
    }
}

/// 解码单个条目；任何字段类型错误 → 整体失败（Go saveError 最终返回错误）。
fn decode_douban_item(node: &Node) -> Result<DoubanItem, ()> {
    match node.kind {
        Kind::Null => Ok(DoubanItem {
            id: String::new(),
            title: String::new(),
            rank_value: 0,
            cover_url: String::new(),
            card_subtitle: String::new(),
            description: String::new(),
            pic: None,
            cover: None,
            rating: None,
            tags: None,
        }),
        Kind::Object => {
            let mut item = DoubanItem {
                id: String::new(),
                title: String::new(),
                rank_value: 0,
                cover_url: String::new(),
                card_subtitle: String::new(),
                description: String::new(),
                pic: None,
                cover: None,
                rating: None,
                tags: None,
            };
            for (key, value) in &node.obj {
                if fold_eq(key, "id") {
                    item.id = decode_string(value)?;
                } else if fold_eq(key, "title") {
                    item.title = decode_string(value)?;
                } else if fold_eq(key, "rank_value") {
                    item.rank_value = decode_int(value)?;
                } else if fold_eq(key, "cover_url") {
                    item.cover_url = decode_string(value)?;
                } else if fold_eq(key, "card_subtitle") {
                    item.card_subtitle = decode_string(value)?;
                } else if fold_eq(key, "description") {
                    item.description = decode_string(value)?;
                } else if fold_eq(key, "pic") {
                    item.pic = decode_pic(value)?;
                } else if fold_eq(key, "cover") {
                    item.cover = decode_cover(value)?;
                } else if fold_eq(key, "rating") {
                    item.rating = decode_rating(value)?;
                } else if fold_eq(key, "tags") {
                    item.tags = decode_tags(value)?;
                }
                // 未知字段忽略（Go 默认行为）
            }
            Ok(item)
        }
        _ => Err(()),
    }
}

/// Go: json.Unmarshal(body, &doubanCollectionResponse) —— 顶层 null → 零值；
/// 非对象 → 类型错误；任何字段类型错误 → 整体失败。
fn decode_douban_response(node: &Node) -> Result<DoubanResponse, ()> {
    match node.kind {
        Kind::Null => Ok(DoubanResponse {
            start: 0,
            total: 0,
            items: None,
        }),
        Kind::Object => {
            let mut resp = DoubanResponse {
                start: 0,
                total: 0,
                items: None,
            };
            for (key, value) in &node.obj {
                if fold_eq(key, "start") {
                    resp.start = decode_int(value)?;
                } else if fold_eq(key, "total") {
                    resp.total = decode_int(value)?;
                } else if fold_eq(key, "subject_collection_items") {
                    match value.kind {
                        Kind::Null => resp.items = None,
                        Kind::Array => {
                            let mut rows = Vec::with_capacity(value.arr.len());
                            for el in &value.arr {
                                rows.push(decode_douban_item(el)?);
                            }
                            resp.items = Some(rows);
                        }
                        _ => return Err(()),
                    }
                }
            }
            Ok(resp)
        }
        _ => Err(()),
    }
}

/// Go: doubanCardSubtitleYear —— 首段 TrimSpace 后按字节取前 4 位且全数字。
fn douban_card_subtitle_year(subtitle: &str) -> String {
    let first = subtitle.split('/').next().unwrap_or("").trim();
    let bytes = first.as_bytes();
    if bytes.len() < 4 {
        return String::new();
    }
    let year = &bytes[..4];
    if year.iter().all(|b| b.is_ascii_digit()) {
        // 全 ASCII 数字，lossy 转换无损
        String::from_utf8_lossy(year).into_owned()
    } else {
        String::new()
    }
}

/// Go: doubanCountLabel —— 压成 "X.X万" 样式，避免 metric 过长。
fn douban_count_label(count: i64) -> String {
    if count >= 100000000 {
        format!("{:.1}亿", count as f64 / 100000000.0)
    } else if count >= 10000 {
        format!("{:.1}万", count as f64 / 10000.0)
    } else {
        count.to_string()
    }
}

/// Go: doubanStatusRetryable —— 反爬 403、限流 429、服务端 5xx 可重试。
fn douban_status_retryable(code: i64) -> bool {
    code == 403 || code == 429 || code >= 500
}

/// Go: parseDoubanRanking —— 条目级降级 + 封面三档回退 + 评分格式化。
fn parse_douban_ranking(body: &str, page: i64) -> Result<String, &'static str> {
    // json.Unmarshal 严格校验整体（尾部垃圾 → 错误）
    let node = match parse(body.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Err(ERR_DOUBAN_FORMAT),
    };
    let decoded = match decode_douban_response(&node) {
        Ok(d) => d,
        Err(_) => return Err(ERR_DOUBAN_FORMAT),
    };
    if decoded.start != page.wrapping_sub(1).wrapping_mul(20) || decoded.total < 0 {
        return Err(ERR_DOUBAN_FORMAT);
    }
    let rows = decoded.items.as_deref().unwrap_or(&[]);
    // HasMore = Start+len(Items) < Total（wrapping，len 为过滤前长度）
    let has_more = decoded.start.wrapping_add(rows.len() as i64) < decoded.total;
    let mut items: Vec<String> = Vec::with_capacity(rows.len());
    let mut seen: Vec<String> = Vec::new();
    let mut previous: i64 = 0;
    for (index, row) in rows.iter().enumerate() {
        // 条目级降级：脏行（空标题/空 id/重复 id/序号跳变）直接跳过
        let title = row.title.trim().to_string();
        if title.is_empty() || row.id.is_empty() || seen.iter().any(|s| s == &row.id) {
            continue;
        }
        seen.push(row.id.clone());
        let mut rank = row.rank_value;
        if rank <= 0 {
            rank = page
                .wrapping_sub(1)
                .wrapping_mul(20)
                .wrapping_add(index as i64)
                .wrapping_add(1);
        }
        if rank <= previous && !(rank == 1 && previous > 1) {
            // 只有「新页从 1 重新开始」才重置基准（否则第 2 页会被整页丢掉）；
            // 同一页内的非递增脏行仍旧跳过，保持去重与序稳定。
            continue;
        }
        previous = rank;
        let mut drama = Drama {
            id: provider_drama_id("douban", &row.id),
            source: "douban".to_string(),
            source_id: row.id.clone(),
            title: title.clone(),
            name: title.clone(),
            desc: row.description.clone(),
            intro: row.description.clone(),
            channel_name: "豆瓣".to_string(),
            ..Default::default()
        };
        // 封面回退：CoverURL → Cover.URL → Pic.Large 否则 Pic.Normal
        let mut cover_url = row.cover_url.clone();
        if cover_url.is_empty()
            && let Some(cover) = &row.cover
        {
            cover_url = cover.clone();
        }
        if cover_url.is_empty()
            && let Some((large, normal)) = &row.pic
        {
            cover_url = if !large.is_empty() {
                large.clone()
            } else {
                normal.clone()
            };
        }
        if !cover_url.is_empty() {
            drama.cover = Some(string_node(&cover_url));
            drama.cover_url = Some(string_node(&cover_url));
        }
        // Tags 逐个 append Name（空名也收）；无 tags → nil → marshal null
        if let Some(tags) = &row.tags
            && !tags.is_empty()
        {
            let names: Vec<String> = tags.iter().map(|(n, _)| n.clone()).collect();
            drama.category_name = names[0].clone();
            drama.tags = Some(names);
        }
        let year = douban_card_subtitle_year(&row.card_subtitle);
        if let Some((value, count)) = row.rating
            && value > 0.0
        {
            let score = format!("{value:.1}");
            drama.score = score.clone();
            let mut metric = format!("{score}分");
            if count > 0 {
                metric = format!("{score}分 · {}人评价", douban_count_label(count));
            }
            if !year.is_empty() {
                metric = format!("{metric} · {year}");
            }
            items.push(marshal_ranking_item(rank, &metric, &marshal_drama(&drama)));
            continue;
        }
        if !year.is_empty() {
            // 未开分条目显式标注，避免光秃秃一个年份被误读为指标
            items.push(marshal_ranking_item(
                rank,
                &format!("暂无评分 · {year}"),
                &marshal_drama(&drama),
            ));
            continue;
        }
        items.push(marshal_ranking_item(rank, "", &marshal_drama(&drama)));
    }
    if items.is_empty() && has_more {
        return Err(ERR_DOUBAN_FORMAT);
    }
    // parseDoubanRanking 不设置 Page/TotalPages/UpdatedText
    Ok(envelope_page(marshal_ranking_page(items, has_more, 0, "")))
}

// ---------- 导出包装 ----------

/// Port of `PortParseDoubanRanking`（core/portapi_rankings_douban.go:21）。
pub fn port_parse_douban_ranking(body: String, page: i64) -> Result<String, String> {
    match parse_douban_ranking(&body, page) {
        // parse_douban_ranking 成功路径已含 rankEnvelopePage 信封
        Ok(page_json) => Ok(page_json),
        Err(message) => Ok(envelope_error(message)),
    }
}

/// Port of `PortDoubanCardSubtitleYear`（core/portapi_rankings_douban.go:30）。
pub fn port_douban_card_subtitle_year(subtitle: String) -> Result<String, String> {
    Ok(douban_card_subtitle_year(&subtitle))
}

/// Port of `PortDoubanCountLabel`（core/portapi_rankings_douban.go:35）。
pub fn port_douban_count_label(count: i64) -> Result<String, String> {
    Ok(douban_count_label(count))
}

/// Port of `PortDoubanStatusRetryable`（core/portapi_rankings_douban.go:40）。
pub fn port_douban_status_retryable(code: i64) -> Result<bool, String> {
    Ok(douban_status_retryable(code))
}
