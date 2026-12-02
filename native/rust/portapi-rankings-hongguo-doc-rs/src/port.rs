//! The Rust port of `core/provider_rankings_hongguo.go`（红果榜单文档回退）
//! 与 `core/provider_rankings_parse.go` 的总派发入口 parseHongguoRanking。
//!
//! 语义对齐说明（按 go1.27 源码逐项核实）：
//! - 红果派发：JSON 路径复用 portapi-rankings-hongguo-rs 的
//!   port_parse_hongguo_ranking_data，`{"found":false}` 精确匹配后走文档回退。
//! - 文档回退：len(body)>4<<20 → 格式错误；html.Parse 失败 → incomplete；
//!   identified 初值=len(loader)>0；link[rel=canonical] 的 URLPage 无效或
//!   !=page → 格式错误并置 identified；!identified → incomplete；分页 nav
//!   [aria-label=榜单分页] 数量!=1 → incomplete；aria-current=page 节点数量
//!   !=1 或文本 !=Itoa(page) → 格式错误；items 初始化为非 nil 空切片；分页
//!   内 a 节点 URLPage 无效 → 格式错误，actual>maximumPage 更新，rel=next
//!   时 actual!=page+1 → 格式错误且 HasMore=true；!HasMore 时 maximumPage
//!   !=page → 格式错误且 TotalPages=page；先试 JSONLD，未命中再遍历
//!   ol[aria-label!=""]：article[aria-labelledby^=rank-title-] 空则 continue，
//!   items 非空或 articles>20 → 格式错误，逐条 article 无效 → incomplete；
//!   items 空 → incomplete；校验循环：!numericID||Title==""||rank<=previous
//!   （初值(page-1)*20 wrapping）||rank>page*20||重复 → 格式错误；HasMore
//!   且 len!=20 → incomplete。
//! - JSONLD：rankingJSONLD 正则逐匹配；解码失败或 @type!="ItemList" →
//!   continue；URLPage 无效/!=page/items 空/>20 → continue；Drama 仅
//!   ID/Source/SourceID/Title/Name/ChannelName。
//! - article：label=aria-labelledby，id=TrimPrefix；!numericID → invalid；
//!   headings=(h2||h3)&&id==label 数量!=1 或 Parent==nil 或 DramaID(Parent
//!   .href)!=id → invalid；title=HTMLText 空或 rune>200 → invalid；遍历
//!   a[aria-label^=查看]：DramaID(href)!=id → invalid，Atoi(HTMLText) 成功
//!   且>0 且(rank==0||rank==value) → rank=value，其内 img 的
//!   hongguoCoverAddress(src) 非空 → Cover/CoverURL 并 break；遍历 TextNode：
//!   TrimSpace 后匹配 metric 正则 → Heat，前缀"评分" → Score；遍历 p：子
//!   span（唯一子且为文本）值非空/rune<=20/不含"热度" → tags；tags 非空 →
//!   Tags/CategoryName=tags[0]，否则 p 唯一子为文本 → Desc/Intro=HTMLText；
//!   返回 (item{Rank,Metric:Heat}, rank>0)。
//! - URLPage：url.Parse 错/User!=nil/TrimRight(Path,"/")!="/rank/"+path →
//!   (0,false)；Host!=""且 Hostname 不在白名单 → (0,false)；Query().Get
//!   ("page")=="" → (1,true)；Atoi 错或 page<1 或>500 → (0,false)（Atoi
//!   溢出返回截断值 + err，语法错返回 0 + err，包装层照实编码 page）。
//! - DramaID：Parse 错/User!=nil/Path!="/detail" → ""；host 校验同上；
//!   series_id 不匹配 numericID → ""。
//! - HTMLNodes：栈式 DFS，pending 初值 [root]（root 自身参与匹配），弹出后
//!   先匹配再按 LastChild→PrevSibling 压栈；HTMLText：收集 TextNode（父为
//!   script/style 跳过），每节点 data+' ' 后 strings.Fields join 单空格；
//!   HTMLAttr：按 key 精确匹配返回 val。
//! - Query().Get：Go parseQuery 逐段处理——分号段立即停止（保留已累积）、
//!   空段跳过、键值 QueryUnescape 失败跳过该对；Get 取第一个值。
//! - 信封：成功 `{"found":true,"page":{...}}`；错误
//!   `{"found":true,"error":"..."}`；红果格式/未完整两档文案同 Go。
//!
//! 豆瓣榜单解析（parseDoubanRanking 等）在 portapi-rankings-douban-rs
//! （锚点 core/provider_rankings_douban.go）。

#![forbid(unsafe_code)]

use go_compat::gocover::valid_native_cover_url;
use go_compat::gomap::{map_string, nested_map};
use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse, parse_first};
use go_compat::stdlib::{GoUrl, url_parse};
use portapi_html_parser_rs::dom::{Arena, NodeData, TEXT_NODE};
use portapi_html_parser_rs::parse::parse_with_options;
use portapi_html_parser_rs::tokenizer::go_lossy;
use regex::Regex;
use std::sync::OnceLock;

// ---------- 错误文案 ----------

/// Go: errHongguoRankingFormat。
const ERR_HG_FORMAT: &str = "红果榜单格式或分页已变化，请稍后重试";
/// Go: errHongguoRankingIncomplete。
const ERR_HG_INCOMPLETE: &str = "红果榜单数据尚未完整返回，请稍后重试";

// ---------- 正则与路由数据 ----------

/// Go: hongguoNumericID（provider_hongguo_playback.go）。
fn hongguo_numeric_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]{1,32}$").expect("valid regex"))
}

/// Go: hongguoRankingMetric（provider_rankings_hongguo.go）。
fn hongguo_ranking_metric() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]+(?:\.[0-9]+)?[万亿]?热度$").expect("valid regex"))
}

/// Go: rankingJSONLD（app_cover_metadata.go）——\b 用 ASCII 语义（与 Go 一致）。
fn ranking_jsonld() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?is)<script(?-u:\b)[^>]*type=["']application/ld\+json["'][^>]*>(.*?)</script>"#,
        )
        .expect("valid regex")
    })
}

/// Go: parseRouterData 的路由数据前缀正则。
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

/// Go: splitHostPort 的 validOptionalPort —— 空串合法；否则 `:` + 全数字。
fn valid_optional_port(port: &[u8]) -> bool {
    if port.is_empty() {
        return true;
    }
    if port[0] != b':' {
        return false;
    }
    port[1..].iter().all(|c| c.is_ascii_digit())
}

/// Go: URL.Hostname() —— 最后一个合法端口冒号前截断，再剥 IPv6 方括号。
fn url_hostname(u: &GoUrl) -> String {
    let host_port = String::from_utf8_lossy(&u.host).to_string();
    let mut host = host_port.as_str();
    if let Some(colon) = host.rfind(':')
        && valid_optional_port(&host.as_bytes()[colon..])
    {
        host = &host[..colon];
    }
    if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
        host = &host[1..host.len() - 1];
    }
    host.to_string()
}

/// Go: QueryUnescape —— `+` 转空格、%XX 解码；非法转义整体报错。
fn query_unescape(input: &str) -> Result<String, ()> {
    fn hex_digit(c: u8) -> Result<u8, ()> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(()),
        }
    }
    let mut out = Vec::new();
    let mut rest = input.as_bytes();
    while !rest.is_empty() {
        match rest[0] {
            b'+' => out.push(b' '),
            b'%' if rest.len() >= 3 => {
                let hi = hex_digit(rest[1])?;
                let lo = hex_digit(rest[2])?;
                out.push((hi << 4) | lo);
                rest = &rest[2..];
            }
            b'%' => return Err(()),
            c => out.push(c),
        }
        rest = &rest[1..];
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Go: url.Values 解码后 Get(name) —— parseQuery 逐段处理：分号段立即停止
/// （保留已累积）、空段跳过、键值 QueryUnescape 失败跳过该对；Get 取第一个值。
fn query_get(raw_query: &str, name: &str) -> String {
    let mut first: Option<String> = None;
    for part in raw_query.split('&') {
        if part.contains(';') {
            break;
        }
        if part.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = match part.find('=') {
            Some(k) => (&part[..k], &part[k + 1..]),
            None => (part, ""),
        };
        let key = match query_unescape(raw_key) {
            Ok(k) => k,
            Err(_) => continue,
        };
        let value = match query_unescape(raw_value) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if key == name && first.is_none() {
            first = Some(value);
        }
    }
    first.unwrap_or_default()
}

/// Go: strconv.Atoi —— 返回 (值, 是否成功)。语法错返回 0；范围错返回
/// 截断值（ParseInt 语义：正溢出 MaxInt64、负溢出 MinInt64）。
fn go_atoi(s: &str) -> (i64, bool) {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return (0, false);
    }
    let mut start = 0;
    let neg = match bytes[0] {
        b'+' => {
            start = 1;
            false
        }
        b'-' => {
            start = 1;
            true
        }
        _ => false,
    };
    if start >= bytes.len() {
        return (0, false); // 只有符号 → 语法错误
    }
    let mut n: u64 = 0;
    for &c in &bytes[start..] {
        if !c.is_ascii_digit() {
            return (0, false); // 语法错误 → 0（溢出后不会到达这里）
        }
        match n
            .checked_mul(10)
            .and_then(|v| v.checked_add((c - b'0') as u64))
        {
            Some(v) => n = v,
            None => {
                // ParseUint 溢出立即返回 maxVal；ParseInt 按符号截断
                return if neg {
                    (i64::MIN, false)
                } else {
                    (i64::MAX, false)
                };
            }
        }
    }
    if neg {
        if n > 1u64 << 63 {
            return (i64::MIN, false);
        }
        if n == 1u64 << 63 {
            return (i64::MIN, true);
        }
        ((n as i64).wrapping_neg(), true)
    } else if n >= 1u64 << 63 {
        (i64::MAX, false)
    } else {
        (n as i64, true)
    }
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

// ---------- 红果文档回退：DOM 遍历 ----------

/// Go: HTMLNodes —— 栈式 DFS，pending 初值 [root]（root 自身参与匹配），
/// 弹出后先匹配再按 LastChild→PrevSibling 压栈。
fn html_nodes(arena: &Arena, root: usize, pred: impl Fn(&NodeData) -> bool) -> Vec<usize> {
    let mut found = Vec::new();
    let mut pending = vec![root];
    while let Some(idx) = pending.pop() {
        let node = arena.get(idx);
        if pred(node) {
            found.push(idx);
        }
        let mut child = node.last_child;
        while let Some(c) = child {
            let cd = arena.get(c);
            pending.push(c);
            child = cd.prev_sibling;
        }
    }
    found
}

/// Go: HTMLAttr —— 按 key 精确匹配返回 val。
fn html_attr(node: &NodeData, name: &str) -> String {
    for attr in &node.attrs {
        if attr.key == name.as_bytes() {
            return go_lossy(&attr.val);
        }
    }
    String::new()
}

/// Go: HTMLText —— 收集 TextNode（父为 script/style 跳过），每节点 data+' '
/// 后 strings.Fields join 单空格。
fn html_text(arena: &Arena, root: usize) -> String {
    let mut out = String::new();
    for idx in html_nodes(arena, root, |n| n.ntype == TEXT_NODE) {
        let node = arena.get(idx);
        if let Some(p) = node.parent {
            let pd = arena.get(p);
            if pd.data == b"script" || pd.data == b"style" {
                continue;
            }
        }
        out.push_str(&go_lossy(&node.data));
        out.push(' ');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------- 红果文档回退：URL / 详情 ID ----------

/// Go: hongguoRankingURLPage —— 校验 /rank/{path} 页码链接。
fn hongguo_ranking_url_page(address: &str, path: &str) -> (i64, bool) {
    let parsed = match url_parse(address) {
        Ok(u) => u,
        Err(()) => return (0, false),
    };
    if parsed.user.is_some() {
        return (0, false);
    }
    // TrimRight(Path, "/") —— 剥全部尾部 '/'
    let mut trimmed = parsed.path.clone();
    while trimmed.last() == Some(&b'/') {
        trimmed.pop();
    }
    let expected = format!("/rank/{path}");
    if trimmed != expected.as_bytes() {
        return (0, false);
    }
    if !parsed.host.is_empty() {
        let host = url_hostname(&parsed);
        if host != "hongguoduanju.com" && host != "www.hongguoduanju.com" {
            return (0, false);
        }
    }
    let value = query_get(&parsed.raw_query, "page");
    if value.is_empty() {
        return (1, true);
    }
    let (page, ok) = go_atoi(&value);
    (page, ok && (1..=500).contains(&page))
}

/// Go: hongguoRankingDramaID —— 校验 /detail?series_id=... 链接。
fn hongguo_ranking_drama_id(address: &str) -> String {
    let parsed = match url_parse(address) {
        Ok(u) => u,
        Err(()) => return String::new(),
    };
    if parsed.user.is_some() || parsed.path != b"/detail" {
        return String::new();
    }
    if !parsed.host.is_empty() {
        let host = url_hostname(&parsed);
        if host != "hongguoduanju.com" && host != "www.hongguoduanju.com" {
            return String::new();
        }
    }
    let id = query_get(&parsed.raw_query, "series_id");
    if !hongguo_numeric_id().is_match(&id) {
        return String::new();
    }
    id
}

// ---------- 红果文档回退：条目结构 ----------

/// 文档回退条目的中间结构：校验循环需要 rank/source_id/title，
/// drama 保存 marshal 产物。
struct RankItem {
    rank: i64,
    metric: String,
    source_id: String,
    title: String,
    drama: String,
}

impl RankItem {
    fn marshal(&self) -> String {
        marshal_ranking_item(self.rank, &self.metric, &self.drama)
    }
}

// ---------- 红果文档回退：JSONLD ----------

/// 解码 itemListElement 元素（position/name/url）。
fn decode_ld_element(node: &Node) -> Result<(i64, String, String), ()> {
    match node.kind {
        Kind::Null => Ok((0, String::new(), String::new())),
        Kind::Object => {
            let mut position = 0i64;
            let mut name = String::new();
            let mut url = String::new();
            for (k, v) in &node.obj {
                if fold_eq(k, "position") {
                    position = decode_int(v)?;
                } else if fold_eq(k, "name") {
                    name = decode_string(v)?;
                } else if fold_eq(k, "url") {
                    url = decode_string(v)?;
                }
            }
            Ok((position, name, url))
        }
        _ => Err(()),
    }
}

/// Go: parseHongguoRankingJSONLD —— 逐个 script[type=application/ld+json]
/// 匹配 ItemList；命中即返回。
fn parse_hongguo_ranking_jsonld(body: &str, path: &str, page: i64) -> Option<Vec<RankItem>> {
    for caps in ranking_jsonld().captures_iter(body) {
        let content = match caps.get(1) {
            Some(c) => c.as_str(),
            None => continue,
        };
        // json.Unmarshal 严格校验（尾部垃圾 → 错误 → continue）
        let node = match parse(content.as_bytes()) {
            Ok(n) => n,
            Err(_) => continue,
        };
        if node.kind != Kind::Object {
            continue;
        }
        let mut ty = String::new();
        let mut url = String::new();
        let mut elements: Option<Vec<(i64, String, String)>> = None;
        let mut failed = false;
        for (k, v) in &node.obj {
            if fold_eq(k, "@type") {
                match decode_string(v) {
                    Ok(s) => ty = s,
                    Err(()) => {
                        failed = true;
                        break;
                    }
                }
            } else if fold_eq(k, "url") {
                match decode_string(v) {
                    Ok(s) => url = s,
                    Err(()) => {
                        failed = true;
                        break;
                    }
                }
            } else if fold_eq(k, "itemListElement") {
                match v.kind {
                    Kind::Null => elements = None,
                    Kind::Array => {
                        let mut out = Vec::with_capacity(v.arr.len());
                        let mut bad = false;
                        for el in &v.arr {
                            match decode_ld_element(el) {
                                Ok(e) => out.push(e),
                                Err(()) => {
                                    bad = true;
                                    break;
                                }
                            }
                        }
                        if bad {
                            failed = true;
                            break;
                        }
                        elements = Some(out);
                    }
                    _ => {
                        failed = true;
                        break;
                    }
                }
            }
        }
        if failed {
            continue;
        }
        if ty != "ItemList" {
            continue;
        }
        let elements = match elements {
            Some(e) => e,
            None => continue, // nil slice → len 0 → continue
        };
        let (actual, valid) = hongguo_ranking_url_page(&url, path);
        if !valid || actual != page || elements.is_empty() || elements.len() > 20 {
            continue;
        }
        let mut items = Vec::with_capacity(elements.len());
        for (position, name, el_url) in elements {
            let id = hongguo_ranking_drama_id(&el_url);
            let title = name.trim().to_string();
            items.push(RankItem {
                rank: position,
                metric: String::new(),
                source_id: id.clone(),
                title: title.clone(),
                drama: marshal_drama(&Drama {
                    id: provider_drama_id("hongguo", &id),
                    source: "hongguo".to_string(),
                    source_id: id,
                    title: title.clone(),
                    name: title,
                    channel_name: "红果".to_string(),
                    ..Default::default()
                }),
            });
        }
        return Some(items);
    }
    None
}

// ---------- 红果文档回退：article 解析 ----------

/// Go: parseHongguoRankingArticle —— 无效返回 None（调用方 → incomplete）。
fn parse_hongguo_ranking_article(arena: &Arena, article: usize) -> Option<RankItem> {
    let label = html_attr(arena.get(article), "aria-labelledby");
    // strings.TrimPrefix
    let id = match label.strip_prefix("rank-title-") {
        Some(rest) => rest.to_string(),
        None => label.clone(),
    };
    if !hongguo_numeric_id().is_match(&id) {
        return None;
    }
    let headings: Vec<usize> = html_nodes(arena, article, |n| {
        (n.data == b"h2" || n.data == b"h3") && html_attr(n, "id") == label
    });
    if headings.len() != 1 {
        return None;
    }
    let heading = headings[0];
    let parent = arena.get(heading).parent?;
    let parent_href = html_attr(arena.get(parent), "href");
    if hongguo_ranking_drama_id(&parent_href) != id {
        return None;
    }
    let title = html_text(arena, heading);
    if title.is_empty() || title.chars().count() > 200 {
        return None;
    }
    let mut drama = Drama {
        id: provider_drama_id("hongguo", &id),
        source: "hongguo".to_string(),
        source_id: id.clone(),
        title: title.clone(),
        name: title.clone(),
        channel_name: "红果".to_string(),
        ..Default::default()
    };
    let mut rank: i64 = 0;
    let links: Vec<usize> = html_nodes(arena, article, |n| {
        n.data == b"a" && html_attr(n, "aria-label").starts_with("查看")
    });
    for link_idx in links {
        let href = html_attr(arena.get(link_idx), "href");
        if hongguo_ranking_drama_id(&href) != id {
            return None;
        }
        let text = html_text(arena, link_idx);
        let (value, ok) = go_atoi(&text);
        if ok && value > 0 && (rank == 0 || rank == value) {
            rank = value;
        }
        let images: Vec<usize> = html_nodes(arena, link_idx, |n| n.data == b"img");
        for img_idx in images {
            let src = html_attr(arena.get(img_idx), "src");
            let cover = hongguo_cover_address(&[src]);
            if !cover.is_empty() {
                drama.cover = Some(string_node(&cover));
                drama.cover_url = Some(string_node(&cover));
                break;
            }
        }
    }
    // 遍历 TextNode：热度 / 评分
    for node_idx in html_nodes(arena, article, |n| n.ntype == TEXT_NODE) {
        let data = &arena.get(node_idx).data;
        let text = go_lossy(data).trim().to_string();
        if hongguo_ranking_metric().is_match(&text) {
            drama.heat = text.clone();
        }
        if let Some(rest) = text.strip_prefix("评分") {
            drama.score = rest.trim().to_string();
        }
    }
    // 遍历 p：tags / 描述
    for p_idx in html_nodes(arena, article, |n| n.data == b"p") {
        let mut tags: Vec<String> = Vec::new();
        let mut child = arena.get(p_idx).first_child;
        while let Some(c) = child {
            let cd = arena.get(c);
            if cd.data == b"span"
                && let Some(fc) = cd.first_child
                && Some(fc) == cd.last_child
                && arena.get(fc).ntype == TEXT_NODE
            {
                let value = html_text(arena, c);
                if !value.is_empty() && value.chars().count() <= 20 && !value.contains("热度") {
                    tags.push(value);
                }
            }
            child = arena.get(c).next_sibling;
        }
        if !tags.is_empty() {
            drama.tags = Some(tags.clone());
            drama.category_name = tags[0].clone();
        } else {
            let pd = arena.get(p_idx);
            if let Some(fc) = pd.first_child
                && Some(fc) == pd.last_child
                && arena.get(fc).ntype == TEXT_NODE
            {
                let desc = html_text(arena, p_idx);
                drama.desc = desc.clone();
                drama.intro = desc;
            }
        }
    }
    // Go: return (item, rank > 0) —— rank 为 0 视为无效条目
    if rank == 0 {
        return None;
    }
    Some(RankItem {
        rank,
        metric: drama.heat.clone(),
        source_id: id,
        title: title.clone(),
        drama: marshal_drama(&drama),
    })
}

// ---------- 红果文档回退：主流程 ----------

/// Go: parseHongguoRankingDocument —— canonical 校验 + 分页校验 + JSONLD /
/// article 双路取数 + 行序校验。
fn parse_hongguo_ranking_document(
    body: &str,
    path: &str,
    page: i64,
    loader: Option<&Node>,
) -> Result<String, &'static str> {
    if body.len() > 4 << 20 {
        return Err(ERR_HG_FORMAT);
    }
    let parser = match parse_with_options(body.as_bytes().to_vec(), true) {
        Ok(p) => p,
        Err(_) => return Err(ERR_HG_INCOMPLETE),
    };
    let arena = &parser.arena;
    let doc = parser.doc;
    // identified 初值 = len(loader) > 0
    let mut identified = loader.map(|l| !l.obj.is_empty()).unwrap_or(false);
    for node_idx in html_nodes(arena, doc, |n| {
        n.data == b"link" && html_attr(n, "rel") == "canonical"
    }) {
        let href = html_attr(arena.get(node_idx), "href");
        let (actual, valid) = hongguo_ranking_url_page(&href, path);
        if !valid || actual != page {
            return Err(ERR_HG_FORMAT);
        }
        identified = true;
    }
    if !identified {
        return Err(ERR_HG_INCOMPLETE);
    }
    let pagination: Vec<usize> = html_nodes(arena, doc, |n| {
        n.data == b"nav" && html_attr(n, "aria-label") == "榜单分页"
    });
    if pagination.len() != 1 {
        return Err(ERR_HG_INCOMPLETE);
    }
    let current: Vec<usize> = html_nodes(arena, pagination[0], |n| {
        html_attr(n, "aria-current") == "page"
    });
    if current.len() != 1 || html_text(arena, current[0]) != page.to_string() {
        return Err(ERR_HG_FORMAT);
    }
    let updated_text = map_string(loader, &["updatedText"]);
    let mut items: Vec<RankItem> = Vec::new();
    let mut has_more = false;
    let mut maximum_page = page;
    for link_idx in html_nodes(arena, pagination[0], |n| n.data == b"a") {
        let href = html_attr(arena.get(link_idx), "href");
        let (actual, valid) = hongguo_ranking_url_page(&href, path);
        if !valid {
            return Err(ERR_HG_FORMAT);
        }
        if actual > maximum_page {
            maximum_page = actual;
        }
        if html_attr(arena.get(link_idx), "rel") == "next" {
            if actual != page.wrapping_add(1) {
                return Err(ERR_HG_FORMAT);
            }
            has_more = true;
        }
    }
    let mut total_pages: i64 = 0;
    if !has_more {
        if maximum_page != page {
            return Err(ERR_HG_FORMAT);
        }
        total_pages = page;
    }
    // 先试 JSONLD，未命中再遍历 ol[aria-label!=""] 的 article 列表
    let mut jsonld_found = false;
    if let Some(jsonld_items) = parse_hongguo_ranking_jsonld(body, path, page) {
        items = jsonld_items;
        jsonld_found = true;
    }
    if !jsonld_found {
        for list_idx in html_nodes(arena, doc, |n| {
            n.data == b"ol" && !html_attr(n, "aria-label").is_empty()
        }) {
            let articles: Vec<usize> = html_nodes(arena, list_idx, |n| {
                n.data == b"article" && html_attr(n, "aria-labelledby").starts_with("rank-title-")
            });
            if articles.is_empty() {
                continue;
            }
            if !items.is_empty() || articles.len() > 20 {
                return Err(ERR_HG_FORMAT);
            }
            for article_idx in articles {
                match parse_hongguo_ranking_article(arena, article_idx) {
                    Some(item) => items.push(item),
                    None => return Err(ERR_HG_INCOMPLETE),
                }
            }
        }
    }
    if items.is_empty() {
        return Err(ERR_HG_INCOMPLETE);
    }
    // 校验循环：行序 / 去重 / 数值范围
    let mut seen: Vec<String> = Vec::new();
    let mut previous: i64 = page.wrapping_sub(1).wrapping_mul(20);
    for item in &items {
        if !hongguo_numeric_id().is_match(&item.source_id)
            || item.title.is_empty()
            || item.rank <= previous
            || item.rank > page.wrapping_mul(20)
            || seen.iter().any(|s| s == &item.source_id)
        {
            return Err(ERR_HG_FORMAT);
        }
        seen.push(item.source_id.clone());
        previous = item.rank;
    }
    if has_more && items.len() != 20 {
        return Err(ERR_HG_INCOMPLETE);
    }
    let marshaled: Vec<String> = items.iter().map(|i| i.marshal()).collect();
    Ok(marshal_ranking_page(
        marshaled,
        has_more,
        total_pages,
        &updated_text,
    ))
}

/// Port of `PortParseHongguoRanking` (`core/portapi_rankings_douban.go:45`).
pub fn port_parse_hongguo_ranking(
    body: String,
    path: String,
    upstream_key: String,
    page: i64,
) -> Result<String, String> {
    // JSON 路径复用第 13 单元的 port_parse_hongguo_ranking_data（信封语义一致）
    let json_result = portapi_rankings_hongguo_rs::port::port_parse_hongguo_ranking_data(
        body.clone(),
        path.clone(),
        upstream_key,
        page,
    )?;
    if json_result == "{\"found\":false}" {
        // 文档回退：重新计算 loader（同一 body，结果一致）
        let loader_key = format!("rank_{path}/page");
        let root = parse_router_data(&body);
        let loader = nested_map(root.as_ref(), &["loaderData", &loader_key]);
        match parse_hongguo_ranking_document(&body, &path, page, loader) {
            Ok(page_json) => Ok(envelope_page(page_json)),
            Err(msg) => Ok(envelope_error(msg)),
        }
    } else {
        Ok(json_result)
    }
}

/// Port of `PortHongguoRankingURLPage` (`core/portapi_rankings_douban.go:55`).
pub fn port_hongguo_ranking_url_page(address: String, path: String) -> Result<String, String> {
    let (page, valid) = hongguo_ranking_url_page(&address, &path);
    Ok(format!("{{\"page\":{page},\"valid\":{valid}}}"))
}

/// Port of `PortHongguoRankingDramaID` (`core/portapi_rankings_douban.go:68`).
pub fn port_hongguo_ranking_drama_id(address: String) -> Result<String, String> {
    Ok(hongguo_ranking_drama_id(&address))
}
