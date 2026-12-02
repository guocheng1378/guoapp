//! The Rust port of `core/portapi_rankings_core.go`（榜单核心：榜单表 + 查找 +
//! 单页判定 + 去图 + 站源榜单组装）。
//!
//! Go 包装层约定：错误不外抛，统一以固定文案返回（"false"/"null"/rankEnvelope），
//! 因此这里所有 port 函数都返回 `Ok`；错型差异只影响输出的文案内容。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Drama, decode_drama, err_top, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse};

/// Drama 自定义 UnmarshalJSON 的 aux 匿名结构体类型名：顶层/元素错型时
/// Go 报错里的类型字面量（与 provider_rankings 探针实测一致）。
const DRAMA_AUX_TYPE: &str =
    "struct { Actors jsontext.Value \"json:\\\"actors\\\"\"; *provider.alias }";

/// 黄果 AI 站源标识：singlePageRankingBoard 判定该源榜单为整页静态内容。
const SOURCE_HUANGGUO_AI: &str = "huangguoai";

/// 缓存 TTL 时长（纳秒）：1 小时 / 6 小时 / 12 小时。
const TTL_HOUR: i64 = 3_600_000_000_000;
const TTL_SIX_HOURS: i64 = 21_600_000_000_000;
const TTL_TWELVE_HOURS: i64 = 43_200_000_000_000;

/// 榜单表条目：Go rankingBoard 的未导出字段（path/upstreamKey/ttl）以显式值承载。
struct Board {
    id: &'static str,
    source: &'static str,
    name: &'static str,
    description: &'static str,
    /// 站源目录榜的分类路径（豆瓣榜不使用）。
    path: &'static str,
    /// 豆瓣 subject_collection 合集 ID，或红果/黄豆榜的站点 tab 键。
    upstream_key: &'static str,
    /// 缓存 TTL 纳秒；0 表示用默认 rankingCacheTTL（5 分钟）。
    ttl_nanos: i64,
}

/// Go rankingBoards 表（core/provider_rankings.go，声明序全量 42 块）。
/// 豆瓣官方合集 + 站源目录榜（红果/黄豆/黄果AI/剧果/野果/真果·鉴/影视工厂/云追）。
static BOARDS: [Board; 42] = [
    // —— 豆瓣官方合集 ——
    Board {
        id: "douban-realtime",
        source: "douban",
        name: "实时热门电影",
        description: "",
        path: "",
        upstream_key: "movie_real_time_hotest",
        ttl_nanos: 0,
    },
    Board {
        id: "douban-weekly",
        source: "douban",
        name: "一周口碑电影榜",
        description: "",
        path: "",
        upstream_key: "movie_weekly_best",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "douban-top250",
        source: "douban",
        name: "豆瓣Top250",
        description: "",
        path: "",
        upstream_key: "movie_top250",
        ttl_nanos: TTL_TWELVE_HOURS,
    },
    Board {
        id: "douban-showing",
        source: "douban",
        name: "影院热映",
        description: "",
        path: "",
        upstream_key: "movie_showing",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "douban-latest",
        source: "douban",
        name: "近期热门电影",
        description: "",
        path: "",
        upstream_key: "movie_latest",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "douban-tv-hot",
        source: "douban",
        name: "近期热门剧集",
        description: "",
        path: "",
        upstream_key: "tv_hot",
        ttl_nanos: 0,
    },
    Board {
        id: "douban-tv-domestic",
        source: "douban",
        name: "近期热门国产剧",
        description: "",
        path: "",
        upstream_key: "tv_domestic",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "douban-tv-american",
        source: "douban",
        name: "近期热门美剧",
        description: "",
        path: "",
        upstream_key: "tv_american",
        ttl_nanos: TTL_SIX_HOURS,
    },
    Board {
        id: "douban-tv-japanese",
        source: "douban",
        name: "近期热门日剧",
        description: "",
        path: "",
        upstream_key: "tv_japanese",
        ttl_nanos: TTL_SIX_HOURS,
    },
    Board {
        id: "douban-tv-korean",
        source: "douban",
        name: "近期热门韩剧",
        description: "",
        path: "",
        upstream_key: "tv_korean",
        ttl_nanos: TTL_SIX_HOURS,
    },
    Board {
        id: "douban-show-domestic",
        source: "douban",
        name: "近期热门国内综艺",
        description: "",
        path: "",
        upstream_key: "show_domestic",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "douban-show-foreign",
        source: "douban",
        name: "近期热门国外综艺",
        description: "",
        path: "",
        upstream_key: "show_foreign",
        ttl_nanos: TTL_SIX_HOURS,
    },
    // —— 站源目录榜 ——
    Board {
        id: "hongguo-hot",
        source: "hongguo",
        name: "总热播榜",
        description: "红果观看、互动等综合热度；每日更新。",
        path: "hot-drama",
        upstream_key: "hongguo",
        ttl_nanos: 0,
    },
    Board {
        id: "hongguo-real",
        source: "hongguo",
        name: "真人剧榜",
        description: "红果真人剧热播榜；每日更新。",
        path: "hot-real-drama",
        upstream_key: "real",
        ttl_nanos: 0,
    },
    Board {
        id: "hongguo-comic",
        source: "hongguo",
        name: "漫剧榜",
        description: "红果漫剧热播榜；每日更新。",
        path: "hot-comic-drama",
        upstream_key: "comic",
        ttl_nanos: 0,
    },
    Board {
        id: "hongguo-ai",
        source: "hongguo",
        name: "AI剧榜",
        description: "红果 AI 剧热播榜；每日更新。",
        path: "hot-ai-drama",
        upstream_key: "ai",
        ttl_nanos: 0,
    },
    Board {
        id: "huangdou-all",
        source: "huangdou",
        name: "总榜",
        description: "黄豆短剧总榜，保留站点返回的顺序。",
        path: "",
        upstream_key: "all",
        ttl_nanos: 0,
    },
    Board {
        id: "huangdou-mogai",
        source: "huangdou",
        name: "魔改榜",
        description: "黄豆站点魔改榜。",
        path: "",
        upstream_key: "mogai",
        ttl_nanos: 0,
    },
    Board {
        id: "huangdou-search",
        source: "huangdou",
        name: "搜索榜",
        description: "黄豆站点搜索榜。",
        path: "",
        upstream_key: "search",
        ttl_nanos: 0,
    },
    Board {
        id: "huangdou-favorite",
        source: "huangdou",
        name: "收藏榜",
        description: "黄豆站点收藏榜。",
        path: "",
        upstream_key: "favorite",
        ttl_nanos: 0,
    },
    Board {
        id: "huangdou-finish",
        source: "huangdou",
        name: "完结榜",
        description: "黄豆站点完结榜。",
        path: "",
        upstream_key: "finish",
        ttl_nanos: 0,
    },
    Board {
        id: "huangguo-hot",
        source: "huangguoai",
        name: "热播榜",
        description: "黄果站点热播 TOP 20；每日更新。",
        path: "ranks/hot",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "huangguo-recommend",
        source: "huangguoai",
        name: "推荐榜",
        description: "黄果 AI 成人短剧最新上新。",
        path: "ai-duanju",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "huangguo-potential",
        source: "huangguoai",
        name: "潜力榜",
        description: "黄果 AI 成人漫剧最新上新。",
        path: "ai-manju",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "huangju-hot",
        source: "huangju",
        name: "热门榜",
        description: "剧果目录热门顺序，按源站返回顺序展示。",
        path: "",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "huangju-new",
        source: "huangju",
        name: "最新榜",
        description: "剧果最新目录顺序，按源站返回顺序展示。",
        path: "@new",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "yeguo-recommend",
        source: "yeguo",
        name: "目录榜",
        description: "野果默认目录顺序，按源站返回顺序展示。",
        path: "",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "dongpiandi-hot",
        source: "dongpiandi",
        name: "热度榜",
        description: "真果·鉴全类型热门短剧与影视，热度来自站点真实热度值。",
        path: "",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "dongpiandi-short-drama",
        source: "dongpiandi",
        name: "短剧榜",
        description: "真果·鉴短剧热门，按源站返回顺序展示。",
        path: "short_drama",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "dongpiandi-series",
        source: "dongpiandi",
        name: "电视剧榜",
        description: "真果·鉴电视剧热门，按源站返回顺序展示。",
        path: "series",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "dongpiandi-movie",
        source: "dongpiandi",
        name: "电影榜",
        description: "真果·鉴电影热门，按源站返回顺序展示。",
        path: "movie",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "dongpiandi-anime",
        source: "dongpiandi",
        name: "动画榜",
        description: "真果·鉴动画热门，按源站返回顺序展示。",
        path: "anime",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "dongpiandi-variety",
        source: "dongpiandi",
        name: "综艺榜",
        description: "真果·鉴综艺热门，按源站返回顺序展示。",
        path: "variety",
        upstream_key: "",
        ttl_nanos: 0,
    },
    Board {
        id: "yingshigongchang-new",
        source: "yingshigongchang",
        name: "最近更新榜",
        description: "影视工厂最新收录与更新，按源站返回顺序展示。",
        path: "",
        upstream_key: "",
        ttl_nanos: 0,
    },
    // —— 云追视频（yunzhui）：日榜/总榜，path 为 type_id|area|sort，复用目录接口 ——
    Board {
        id: "yunzhui-daily-drama",
        source: "yunzhui",
        name: "国产剧日榜",
        description: "云追国产剧每日热度。",
        path: "2|内地|日榜",
        upstream_key: "",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "yunzhui-daily-movie",
        source: "yunzhui",
        name: "电影日榜",
        description: "云追电影每日热度。",
        path: "1||日榜",
        upstream_key: "",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "yunzhui-daily-variety",
        source: "yunzhui",
        name: "综艺日榜",
        description: "云追综艺每日热度。",
        path: "3||日榜",
        upstream_key: "",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "yunzhui-daily-short",
        source: "yunzhui",
        name: "短剧日榜",
        description: "云追短剧每日热度。",
        path: "31||日榜",
        upstream_key: "",
        ttl_nanos: TTL_HOUR,
    },
    Board {
        id: "yunzhui-total-drama",
        source: "yunzhui",
        name: "国产剧总榜",
        description: "云追国产剧总热度。",
        path: "2|内地|最热",
        upstream_key: "",
        ttl_nanos: TTL_TWELVE_HOURS,
    },
    Board {
        id: "yunzhui-total-movie",
        source: "yunzhui",
        name: "电影总榜",
        description: "云追电影总热度。",
        path: "1||最热",
        upstream_key: "",
        ttl_nanos: TTL_TWELVE_HOURS,
    },
    Board {
        id: "yunzhui-total-variety",
        source: "yunzhui",
        name: "综艺总榜",
        description: "云追综艺总热度。",
        path: "3||最热",
        upstream_key: "",
        ttl_nanos: TTL_TWELVE_HOURS,
    },
    Board {
        id: "yunzhui-total-short",
        source: "yunzhui",
        name: "短剧总榜",
        description: "云追短剧总热度。",
        path: "31||最热",
        upstream_key: "",
        ttl_nanos: TTL_TWELVE_HOURS,
    },
];

/// portRankingBoardJSON 的 Go json.Marshal 输出：字段声明序
/// （id,source,name,description,path,upstreamKey,ttlNanos），无 omitempty，
/// 空串照常输出，字符串走 Go 转义。
fn marshal_board(board: &Board) -> String {
    format!(
        "{{\"id\":{},\"source\":{},\"name\":{},\"description\":{},\"path\":{},\"upstreamKey\":{},\"ttlNanos\":{}}}",
        go_quote(board.id),
        go_quote(board.source),
        go_quote(board.name),
        go_quote(board.description),
        go_quote(board.path),
        go_quote(board.upstream_key),
        board.ttl_nanos,
    )
}

/// Port of `PortRankingBoards`：榜单表声明序全量输出（JSON 数组）。
pub fn port_ranking_boards() -> Result<String, String> {
    let parts: Vec<String> = BOARDS.iter().map(marshal_board).collect();
    Ok(format!("[{}]", parts.join(",")))
}

/// Port of `PortFindRankingBoard`：按 ID 查找；未命中返回 "null"。
pub fn port_find_ranking_board(id: String) -> Result<String, String> {
    if let Some(board) = BOARDS.iter().find(|board| board.id == id) {
        Ok(marshal_board(board))
    } else {
        Ok("null".to_string())
    }
}

/// portRankingBoardJSON 解码：返回 source 字段值；任何错型
/// 返回 None，由调用方统一按 Go 包装输出 "false"。
/// 重复键后者覆盖（Go json 语义）；未知字段忽略。
fn decode_board_source(node: &Node) -> Option<String> {
    // 顶层 null 解进结构体保持零值（source 为空串），不报错。
    if node.kind == Kind::Null {
        return Some(String::new());
    }
    if node.kind != Kind::Object {
        return None;
    }
    // 字段值按「后者覆盖」先收集，再统一查型。
    let mut fields: Vec<(&str, &Node)> = Vec::new();
    for (key, value) in &node.obj {
        fields.retain(|(name, _)| *name != key.as_str());
        fields.push((key.as_str(), value));
    }
    let mut source = String::new();
    for (key, value) in fields {
        match key {
            // string 字段：null → 零值；string → 原值；其他 → 错型。
            "id" | "source" | "name" | "description" | "path" | "upstreamKey" => {
                let text = match value.kind {
                    Kind::Null => String::new(),
                    Kind::String => value.str_val.clone(),
                    _ => return None,
                };
                if key == "source" {
                    source = text;
                }
            }
            // int64 字段：null → 0；整数字面量 → 值；小数/指数/越界/其他 → 错型。
            "ttlNanos" => match value.kind {
                Kind::Null | Kind::Number => {
                    if value.kind == Kind::Number && !lit_is_int64(&value.lit) {
                        return None;
                    }
                }
                _ => return None,
            },
            // 未知字段忽略。
            _ => {}
        }
    }
    Some(source)
}

/// Go json 解码 int64 的字面量校验：仅接受可选负号开头的纯整数字面量
/// （小数、指数、越界均报错；错误文案不影响输出，统一按错型处理）。
fn lit_is_int64(lit: &str) -> bool {
    let digits = lit.strip_prefix('-').unwrap_or(lit);
    !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && lit.parse::<i64>().is_ok()
}

/// Port of `PortSinglePageRankingBoard`：黄果 AI 榜单为整页静态内容，无分页。
/// 解码失败/错型按 Go 包装返回 "false"。
pub fn port_single_page_ranking_board(board_json: String) -> Result<String, String> {
    let node = match parse(board_json.as_bytes()) {
        Ok(node) => node,
        // 语法错误 → Go Unmarshal 报错 → "false"。
        Err(_) => return Ok("false".to_string()),
    };
    let source = match decode_board_source(&node) {
        Some(source) => source,
        None => return Ok("false".to_string()),
    };
    Ok(if source == SOURCE_HUANGGUO_AI {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

/// Drama 经 aux 解码（Object/Null 走 decode_drama，prefix 为空）；
/// 其他 kind → Go 报 aux 匿名结构体错型（结构体保持零值）。
/// 返回前修正错误文案：go-compat 的 err_field 对数字统一带字面量，但 Go
/// 只在整型目标（int/int64 等）报错时带字面量，string/bool/切片/结构体/
/// time.Time 目标均为裸 "number"（Go 探针实测），这里按目标类型裁剪。
fn decode_drama_aux(node: &Node) -> (Drama, Option<String>) {
    let (drama, err) = match node.kind {
        Kind::Object | Kind::Null => decode_drama(node, ""),
        _ => (Drama::default(), Some(err_top(node, DRAMA_AUX_TYPE))),
    };
    (drama, err.map(|message| fix_number_literal(&message)))
}

/// 裁剪字段错误里的数字字面量：`cannot unmarshal number <lit> into Go struct
/// field <path> of type <typ>`，仅当 <typ> 非整型时去掉 <lit>。
fn fix_number_literal(message: &str) -> String {
    let Some(rest) = message
        .strip_prefix("json: cannot unmarshal number ")
        .and_then(|rest| rest.split_once(" into Go struct field "))
    else {
        return message.to_string();
    };
    let literal = rest.0;
    let Some(typ) = rest.1.rsplit_once(" of type ").map(|(_, typ)| typ) else {
        return message.to_string();
    };
    // 整型目标保留字面量（Go 实测：1.5/1e400/越界整数均带原字面量）。
    const INT_TYPES: [&str; 10] = [
        "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64",
    ];
    if INT_TYPES.contains(&typ) || literal.is_empty() || literal.contains(' ') {
        return message.to_string();
    }
    format!(
        "json: cannot unmarshal number into Go struct field {} of type {typ}",
        rest.1
            .rsplit_once(" of type ")
            .map(|(path, _)| path)
            .unwrap_or("")
    )
}

/// rankEnvelopeError：错误信封 `{"found":true,"error":"..."}`（error 走 Go 转义）。
fn envelope_error(message: &str) -> String {
    format!("{{\"found\":true,\"error\":{}}}", go_quote(message))
}

/// Port of `PortRankingDramaWithoutImages`：解码后置空 12 个图片字段再编码。
pub fn port_ranking_drama_without_images(drama_json: String) -> Result<String, String> {
    let node = match parse(drama_json.as_bytes()) {
        Ok(node) => node,
        Err(message) => return Ok(envelope_error(&message)),
    };
    let (mut drama, err) = decode_drama_aux(&node);
    if let Some(message) = err {
        return Ok(envelope_error(&message));
    }
    // rankingDramaWithoutImages：12 个图片字段置 nil。
    drama = without_images(drama);
    Ok(marshal_drama(&drama))
}

/// Port of `PortProviderRankingPageFrom`：站源榜单组装（云追等复用目录页抓取）。
/// 入参 provider.Drama 数组；出参完整 rankingPage JSON（FetchedAt 为零值，
/// 由缓存层回填）。
pub fn port_provider_ranking_page_from(items_json: String, page: i64) -> Result<String, String> {
    let node = match parse(items_json.as_bytes()) {
        Ok(node) => node,
        Err(message) => return Ok(envelope_error(&message)),
    };
    // 顶层 null 解进切片保持零值（nil 切片），不报错。
    if node.kind != Kind::Array {
        if node.kind == Kind::Null {
            return Ok(marshal_ranking_page(Vec::new(), page));
        }
        return Ok(envelope_error(&err_top(&node, "[]provider.Drama")));
    }
    let mut dramas: Vec<Drama> = Vec::with_capacity(node.arr.len());
    // Go save-and-continue：首个错型元素记录错误、继续解码；包装层只输出首个错误。
    let mut first_err: Option<String> = None;
    for elem in &node.arr {
        let (drama, err) = decode_drama_aux(elem);
        if first_err.is_none() {
            first_err = err;
        }
        dramas.push(drama);
    }
    if let Some(message) = first_err {
        return Ok(envelope_error(&message));
    }
    Ok(marshal_ranking_page(dramas, page))
}

/// rankingDramaWithoutImages：12 个图片字段置 nil（any 字段无 omitempty，
/// 编码输出 null）。
fn without_images(mut drama: Drama) -> Drama {
    drama.cover = None;
    drama.cover_url = None;
    drama.cover_url_snake = None;
    drama.image = None;
    drama.image_url = None;
    drama.image_url_snake = None;
    drama.img = None;
    drama.pic = None;
    drama.picture = None;
    drama.poster = None;
    drama.thumb = None;
    drama.thumbnail = None;
    drama
}

/// rankingPage 的 Go json.Marshal 输出：字段声明序
/// （boardId,page,items,hasMore,totalPages,fetchedAt），updatedText/stale/warning
/// 为 omitempty（零值省略）；items 恒输出（空切片 → []）。
/// 注意：Go 的 providerRankingPageFrom 只填 Items/HasMore，Page 字段恒为
/// 零值 0（页码仅参与 rank 计算）；rank = (page-1)*20 + index + 1（Go int
/// 溢出回绕）；metric 取 drama.heat（omitempty）；drama 已去图。
fn marshal_ranking_page(dramas: Vec<Drama>, page: i64) -> String {
    // Go：len(items) >= 20。
    let has_more = dramas.len() >= 20;
    let mut items = String::new();
    for (index, source) in dramas.into_iter().enumerate() {
        if index > 0 {
            items.push(',');
        }
        // Go int 溢出回绕语义。
        let rank = page
            .wrapping_sub(1)
            .wrapping_mul(20)
            .wrapping_add(index as i64)
            .wrapping_add(1);
        // 组装时逐条去图（Go：Drama: rankingDramaWithoutImages(drama)）。
        let drama = without_images(source);
        items.push_str(&format!("{{\"rank\":{rank}"));
        // metric omitempty：heat 为空省略。
        if !drama.heat.is_empty() {
            items.push_str(&format!(",\"metric\":{}", go_quote(&drama.heat)));
        }
        items.push_str(&format!(",\"drama\":{}}}", marshal_drama(&drama)));
    }
    format!(
        "{{\"boardId\":\"\",\"page\":0,\"items\":[{items}],\"hasMore\":{has_more},\"totalPages\":0,\"fetchedAt\":\"0001-01-01T00:00:00Z\"}}"
    )
}
