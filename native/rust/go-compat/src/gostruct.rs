//! Go encoding/json 结构体解码/序列化的对齐层（Drama / Chapter / SortMetadataState）。
//!
//! Go 结构体字段解码有大量方言：类型错误消息带字段路径（aux 匿名结构体以
//! 「.」开头、切片元素无 "Go struct field" 前缀）、int 字段只收整数字面量、
//! any 字段数字经 float64（±Inf 溢出报错、下溢不报）、json.RawMessage 保留
//! 原文字节。Marshal 按字段声明序 + omitempty，any 字段数字经 float64 往返、
//! 对象键排序、HTML 转义。逐项按 go1.27 沙箱实测对齐。

use crate::gotime::{format_rfc3339, parse_rfc3339};
use crate::json::{Kind, Node, compact_raw, go_float_json, go_quote};

// ---------- Go encoding/json 类型错误消息 ----------

/// UnmarshalTypeError 的 value 部分：数字目标是 int/uint/float 家族时带
/// 原始字面量（Go literalStore 的溢出/分数分支：Value: "number " + s，实测
/// "cannot unmarshal number 1.5 into Go struct field nativeDrama.episodes of
/// type int"）；其余类型错配用 kind 名（Go 实测不带字面量，如 string 字段
/// 收数字）。
fn type_value(node: &Node, typ: &str) -> String {
    match node.kind {
        Kind::Number
            if typ.starts_with("int") || typ.starts_with("uint") || typ.starts_with("float") =>
        {
            format!("number {}", node.lit)
        }
        _ => node.kind.name().to_string(),
    }
}

/// 字段类型错误：`json: cannot unmarshal X into Go struct field <path> of type <typ>`。
/// path 由调用方拼好：aux 匿名结构体 → ".vip"；切片元素 → "0.vip"；嵌套 →
/// ".sortMetadata.version"。
pub fn err_field(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go struct field {} of type {}",
        type_value(node, typ),
        path,
        typ
    )
}

/// 切片元素类型错误：无 "Go struct field" 前缀（Go 实测 `.tags.0`）。
pub fn err_elem(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into {} of type {}",
        type_value(node, typ),
        path,
        typ
    )
}

/// 顶层类型错误：`json: cannot unmarshal X into Go value of type <typ>`。
pub fn err_top(node: &Node, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go value of type {}",
        node.kind.name(),
        typ
    )
}

/// string 字段解码：null → 零值；string → 原值；其他 → 类型错误。
pub fn decode_string(node: &Node, path: &str) -> Result<String, String> {
    match node.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(node.str_val.clone()),
        _ => Err(err_field(node, path, "string")),
    }
}

/// bool 字段解码（*bool 同型：报错时类型名不带指针）。
pub fn decode_bool(node: &Node, path: &str) -> Result<bool, String> {
    match node.kind {
        Kind::Null => Ok(false),
        Kind::Bool => Ok(node.bool_val),
        _ => Err(err_field(node, path, "bool")),
    }
}

/// int/int64 字段解码：Go 只接受整数字面量（1.0 / 1e2 均报错，实测）。
pub fn decode_int(node: &Node, path: &str, typ: &str) -> Result<i64, String> {
    match node.kind {
        Kind::Null => Ok(0),
        Kind::Number => node
            .lit
            .parse::<i64>()
            .map_err(|_| err_field(node, path, typ)),
        _ => Err(err_field(node, path, typ)),
    }
}

/// any 字段解码：任何值（含 null）都接受；但数字须能按 float64 解码
/// （Go: interface{} 收数字经 ParseFloat，±Inf 溢出报 UnmarshalTypeError，
/// 下溢为 0 不报）。嵌套数组/对象内的数字同样检查，路径按容器类型拼：
/// 对象成员走字段样式（"Go struct field .cover.a"），数组元素走元素样式（".cover.0"）。
pub fn decode_any(node: &Node, path: &str) -> Result<Option<Node>, String> {
    check_any_number(node, path, false)?;
    Ok(Some(node.clone()))
}

/// 递归检查 any 值里的数字是否可按 float64 解码（溢出 → 报错）。
pub fn check_any_number(node: &Node, path: &str, elem: bool) -> Result<(), String> {
    match node.kind {
        Kind::Number => {
            // Rust 对溢出字面量解析为 ±inf；Go ParseFloat 溢出同样报错
            //（float64 目标 → type_value 带原始字面量）。
            if node.num.is_infinite() {
                return Err(if elem {
                    err_elem(node, path, "float64")
                } else {
                    err_field(node, path, "float64")
                });
            }
            Ok(())
        }
        Kind::Array => {
            for (i, e) in node.arr.iter().enumerate() {
                check_any_number(e, &format!("{path}.{i}"), true)?;
            }
            Ok(())
        }
        Kind::Object => {
            for (k, v) in &node.obj {
                check_any_number(v, &format!("{path}.{k}"), false)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

// ---------- SortMetadataState ----------

/// SortMetadataState 的解码视图。
#[derive(Clone, Debug)]
pub struct SortMetadataState {
    pub vip_checked: bool,
    pub version: i64,
    /// (epoch 秒, 纳秒, 偏移秒)
    pub checked_at: (i64, u32, i32),
    pub pending: bool,
    pub cover_checked: bool,
}

impl Default for SortMetadataState {
    fn default() -> Self {
        // Go 零值 time.Time = 0001-01-01T00:00:00Z，即相对 Unix 纪元的负秒数
        // （days_from_civil(1970,1,1) = 0，故直接取公元 1 年的天数偏移）
        Self {
            vip_checked: false,
            version: 0,
            checked_at: (crate::gotime::days_from_civil(1, 1, 1) * 86400, 0, 0),
            pending: false,
            cover_checked: false,
        }
    }
}

/// SortMetadataState 字段名（声明序），用于精确匹配与 fold 回退。
const META_FIELDS: [&str; 5] = [
    "vipChecked",
    "version",
    "checkedAt",
    "pending",
    "coverChecked",
];

/// Go 解码键匹配：先精确匹配（map 查找），再按声明序 fold 匹配取第一个。
fn resolve_field<'a>(fields: &[&'a str], key: &str) -> Option<&'a str> {
    for f in fields {
        if *f == key {
            return Some(f);
        }
    }
    fields.iter().find(|f| f.eq_ignore_ascii_case(key)).copied()
}

/// bool 字段错型：保持零值并报错（Go saveError 后继续）。
fn decode_bool_loose(v: &Node, path: &str) -> (bool, Option<String>) {
    match v.kind {
        Kind::Bool => (v.bool_val, None),
        // null → 零值不报错；错型 → 零值 + 类型错误
        _ => (false, Some(err_field(v, path, "bool"))),
    }
}

/// 解码 SortMetadataState：Go save-and-continue 语义——错型字段保持零值、
/// 记录首个错误后继续解码后续键；已解析字段保留。prefix 为错误字段路径
/// 前缀（如 ".sortMetadata"）。
pub fn decode_meta(node: &Node, prefix: &str) -> (SortMetadataState, Option<String>) {
    let mut meta = SortMetadataState::default();
    let mut first_err: Option<String> = None;
    if node.kind != Kind::Object {
        // null → 零值无错；顶层错型 → 报错、结构体保持零值
        let err = if node.kind == Kind::Null {
            None
        } else {
            Some(err_field(node, prefix, "provider.SortMetadataState"))
        };
        return (meta, err);
    }
    for (k, v) in &node.obj {
        let Some(name) = resolve_field(&META_FIELDS, k) else {
            continue;
        };
        let err = match name {
            "vipChecked" => {
                let (val, err) = decode_bool_loose(v, &format!("{prefix}.vipChecked"));
                meta.vip_checked = val;
                err
            }
            "version" => match v.kind {
                Kind::Number => match v.lit.parse::<i64>() {
                    Ok(n) => {
                        meta.version = n;
                        None
                    }
                    Err(_) => (0, Some(err_field(v, &format!("{prefix}.version"), "int"))).1,
                },
                Kind::Null => (0, None).1,
                _ => (0, Some(err_field(v, &format!("{prefix}.version"), "int"))).1,
            },
            "checkedAt" => match v.kind {
                Kind::Null => None,
                Kind::String => match parse_rfc3339(&v.str_val) {
                    Ok(t) => {
                        meta.checked_at = t;
                        None
                    }
                    Err(e) => Some(e),
                },
                _ => Some(err_field(v, &format!("{prefix}.checkedAt"), "time.Time")),
            },
            "pending" => {
                let (val, err) = decode_bool_loose(v, &format!("{prefix}.pending"));
                meta.pending = val;
                err
            }
            "coverChecked" => {
                let (val, err) = decode_bool_loose(v, &format!("{prefix}.coverChecked"));
                meta.cover_checked = val;
                err
            }
            _ => None,
        };
        if first_err.is_none() {
            first_err = err;
        }
    }
    (meta, first_err)
}

/// Marshal SortMetadataState：字段声明序 + omitempty。
pub fn marshal_meta(m: &SortMetadataState) -> String {
    let mut parts = Vec::new();
    if m.vip_checked {
        parts.push("\"vipChecked\":true".to_string());
    }
    parts.push(format!("\"version\":{}", m.version));
    parts.push(format!(
        "\"checkedAt\":{}",
        go_quote(&format_rfc3339(
            m.checked_at.0,
            m.checked_at.1,
            m.checked_at.2
        ))
    ));
    if m.pending {
        parts.push("\"pending\":true".to_string());
    }
    if m.cover_checked {
        parts.push("\"coverChecked\":true".to_string());
    }
    format!("{{{}}}", parts.join(","))
}

// ---------- Drama ----------

/// Drama 的解码视图（字段序 = models.go 声明序）。
#[derive(Default)]
pub struct Drama {
    pub vip: Option<bool>,
    pub id: String,
    pub source: String,
    pub source_id: String,
    pub title: String,
    pub name: String,
    pub desc: String,
    pub intro: String,
    pub cover: Option<Node>,
    pub cover_url: Option<Node>,
    pub cover_url_snake: Option<Node>,
    pub image: Option<Node>,
    pub image_url: Option<Node>,
    pub image_url_snake: Option<Node>,
    pub img: Option<Node>,
    pub pic: Option<Node>,
    pub picture: Option<Node>,
    pub poster: Option<Node>,
    pub thumb: Option<Node>,
    pub thumbnail: Option<Node>,
    pub total_episode: Option<Node>,
    pub total_episode_snake: Option<Node>,
    pub chapter_count: Option<Node>,
    pub chapter_count_snake: Option<Node>,
    pub episode_count: Option<Node>,
    pub episode_count_snake: Option<Node>,
    pub total: Option<Node>,
    pub episodes: Option<Node>,
    pub duration: Option<Node>,
    pub channel_name: String,
    pub category: String,
    pub category_name: String,
    pub category_name_snake: String,
    pub type_name: String,
    pub type_name_snake: String,
    pub sort_name: String,
    pub sort_name_snake: String,
    pub remark: String,
    pub score: String,
    pub views: String,
    pub heat: String,
    pub online_date: String,
    pub area: String,
    pub year: String,
    pub tags: Option<Vec<String>>,
    pub actors: Option<Vec<String>>,
    pub release_status: String,
    pub content_kind: String,
    pub sort_metadata: Option<SortMetadataState>,
}

/// firstStringField：已知键优先，兜底取对象里第一个非空字符串值
/// （Go map 遍历随机，录制用例不覆盖多字符串对象，这里按文档序取）。
fn first_string_field(obj: &Node, keys: &[&str]) -> Option<String> {
    for k in keys {
        for (ok, ov) in &obj.obj {
            if ok == k
                && let Kind::String = ov.kind
                && !ov.str_val.is_empty()
            {
                return Some(ov.str_val.clone());
            }
        }
    }
    for (_, v) in &obj.obj {
        if let Kind::String = v.kind
            && !v.str_val.is_empty()
        {
            return Some(v.str_val.clone());
        }
    }
    None
}

/// Drama.UnmarshalJSON 的 actors 兼容：字符串数组直取；对象数组按
/// firstStringField 取名；两者都失败 → nil（不报错）。
fn decode_actors(node: &Node) -> Option<Vec<String>> {
    match node.kind {
        Kind::Null => None,
        Kind::Array => {
            let all_strings = node
                .arr
                .iter()
                .all(|e| matches!(e.kind, Kind::String | Kind::Null));
            if all_strings {
                return Some(
                    node.arr
                        .iter()
                        .map(|e| {
                            if e.kind == Kind::String {
                                e.str_val.clone()
                            } else {
                                String::new()
                            }
                        })
                        .collect(),
                );
            }
            let all_objects = node
                .arr
                .iter()
                .all(|e| matches!(e.kind, Kind::Object | Kind::Null));
            if all_objects {
                let mut out = Vec::new();
                for e in &node.arr {
                    if e.kind == Kind::Object
                        && let Some(name) = first_string_field(
                            e,
                            &[
                                "name",
                                "actor",
                                "actorName",
                                "nickName",
                                "nickname",
                                "title",
                            ],
                        )
                    {
                        out.push(name);
                    }
                }
                return Some(out);
            }
            None
        }
        _ => None,
    }
}

/// Drama 字段名（声明序，与 models.go 一致），用于精确匹配与 fold 回退。
const DRAMA_FIELDS: [&str; 49] = [
    "vip",
    "id",
    "source",
    "sourceId",
    "title",
    "name",
    "desc",
    "intro",
    "cover",
    "coverUrl",
    "cover_url",
    "image",
    "imageUrl",
    "image_url",
    "img",
    "pic",
    "picture",
    "poster",
    "thumb",
    "thumbnail",
    "totalEpisode",
    "total_episode",
    "chapterCount",
    "chapter_count",
    "episodeCount",
    "episode_count",
    "total",
    "episodes",
    "duration",
    "channelName",
    "category",
    "categoryName",
    "category_name",
    "typeName",
    "type_name",
    "sortName",
    "sort_name",
    "remark",
    "score",
    "views",
    "heat",
    "onlineDate",
    "area",
    "year",
    "tags",
    "actors",
    "releaseStatus",
    "contentKind",
    "sortMetadata",
];

/// string 字段解码（save-and-continue）：null → 零值；string → 原值；
/// 错型 → 保持零值并报错。
fn decode_string_loose(v: &Node, path: &str) -> (String, Option<String>) {
    match v.kind {
        Kind::Null => (String::new(), None),
        Kind::String => (v.str_val.clone(), None),
        _ => (String::new(), Some(err_field(v, path, "string"))),
    }
}

/// any 字段解码：数字溢出报错且字段保持 nil，其余照单全收。
fn decode_any_loose(v: &Node, path: &str) -> (Option<Node>, Option<String>) {
    match decode_any(v, path) {
        Ok(n) => (n, None),
        Err(e) => (None, Some(e)),
    }
}

/// 应用单个字段解码（save-and-continue）：返回首个错误（如有），
/// 错型时字段按 Go 指针分配/零值语义落位。
fn apply_drama_field(d: &mut Drama, name: &str, v: &Node, prefix: &str) -> Option<String> {
    match name {
        "vip" => {
            d.vip = match v.kind {
                Kind::Null => None,
                Kind::Bool => Some(v.bool_val),
                // 错型：*bool 已分配，保持零值 false
                _ => Some(false),
            };
            if v.kind == Kind::Bool || v.kind == Kind::Null {
                None
            } else {
                Some(err_field(v, &format!("{prefix}.vip"), "bool"))
            }
        }
        "id" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.id"));
            d.id = val;
            err
        }
        "source" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.source"));
            d.source = val;
            err
        }
        "sourceId" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.sourceId"));
            d.source_id = val;
            err
        }
        "title" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.title"));
            d.title = val;
            err
        }
        "name" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.name"));
            d.name = val;
            err
        }
        "desc" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.desc"));
            d.desc = val;
            err
        }
        "intro" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.intro"));
            d.intro = val;
            err
        }
        "cover" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.cover"));
            d.cover = val;
            err
        }
        "coverUrl" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.coverUrl"));
            d.cover_url = val;
            err
        }
        "cover_url" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.cover_url"));
            d.cover_url_snake = val;
            err
        }
        "image" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.image"));
            d.image = val;
            err
        }
        "imageUrl" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.imageUrl"));
            d.image_url = val;
            err
        }
        "image_url" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.image_url"));
            d.image_url_snake = val;
            err
        }
        "img" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.img"));
            d.img = val;
            err
        }
        "pic" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.pic"));
            d.pic = val;
            err
        }
        "picture" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.picture"));
            d.picture = val;
            err
        }
        "poster" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.poster"));
            d.poster = val;
            err
        }
        "thumb" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.thumb"));
            d.thumb = val;
            err
        }
        "thumbnail" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.thumbnail"));
            d.thumbnail = val;
            err
        }
        "totalEpisode" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.totalEpisode"));
            d.total_episode = val;
            err
        }
        "total_episode" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.total_episode"));
            d.total_episode_snake = val;
            err
        }
        "chapterCount" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.chapterCount"));
            d.chapter_count = val;
            err
        }
        "chapter_count" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.chapter_count"));
            d.chapter_count_snake = val;
            err
        }
        "episodeCount" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.episodeCount"));
            d.episode_count = val;
            err
        }
        "episode_count" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.episode_count"));
            d.episode_count_snake = val;
            err
        }
        "total" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.total"));
            d.total = val;
            err
        }
        "episodes" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.episodes"));
            d.episodes = val;
            err
        }
        "duration" => {
            let (val, err) = decode_any_loose(v, &format!("{prefix}.duration"));
            d.duration = val;
            err
        }
        "channelName" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.channelName"));
            d.channel_name = val;
            err
        }
        "category" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.category"));
            d.category = val;
            err
        }
        "categoryName" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.categoryName"));
            d.category_name = val;
            err
        }
        "category_name" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.category_name"));
            d.category_name_snake = val;
            err
        }
        "typeName" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.typeName"));
            d.type_name = val;
            err
        }
        "type_name" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.type_name"));
            d.type_name_snake = val;
            err
        }
        "sortName" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.sortName"));
            d.sort_name = val;
            err
        }
        "sort_name" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.sort_name"));
            d.sort_name_snake = val;
            err
        }
        "remark" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.remark"));
            d.remark = val;
            err
        }
        "score" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.score"));
            d.score = val;
            err
        }
        "views" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.views"));
            d.views = val;
            err
        }
        "heat" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.heat"));
            d.heat = val;
            err
        }
        "onlineDate" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.onlineDate"));
            d.online_date = val;
            err
        }
        "area" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.area"));
            d.area = val;
            err
        }
        "year" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.year"));
            d.year = val;
            err
        }
        "tags" => {
            match v.kind {
                Kind::Null => {
                    d.tags = None;
                    None
                }
                Kind::Array => {
                    // 元素错型：该元素落零值、记录首个错误后继续
                    let mut out = Vec::with_capacity(v.arr.len());
                    let mut first_err: Option<String> = None;
                    for (i, e) in v.arr.iter().enumerate() {
                        match e.kind {
                            Kind::Null => out.push(String::new()),
                            Kind::String => out.push(e.str_val.clone()),
                            _ => {
                                if first_err.is_none() {
                                    first_err =
                                        Some(err_elem(e, &format!("{prefix}.tags.{i}"), "string"));
                                }
                                out.push(String::new());
                            }
                        }
                    }
                    d.tags = Some(out);
                    first_err
                }
                // 错型：切片保持 nil
                _ => Some(err_field(v, &format!("{prefix}.tags"), "[]string")),
            }
        }
        "actors" => {
            d.actors = decode_actors(v);
            None
        }
        "releaseStatus" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.releaseStatus"));
            d.release_status = val;
            err
        }
        "contentKind" => {
            let (val, err) = decode_string_loose(v, &format!("{prefix}.contentKind"));
            d.content_kind = val;
            err
        }
        "sortMetadata" => {
            match v.kind {
                Kind::Null => {
                    d.sort_metadata = None;
                    None
                }
                Kind::Object => {
                    let (meta, err) = decode_meta(v, &format!("{prefix}.sortMetadata"));
                    d.sort_metadata = Some(meta);
                    err
                }
                // 错型：*SortMetadataState 已分配，保持零值结构
                _ => {
                    d.sort_metadata = Some(SortMetadataState::default());
                    Some(err_field(
                        v,
                        &format!("{prefix}.sortMetadata"),
                        "provider.SortMetadataState",
                    ))
                }
            }
        }
        _ => None,
    }
}

/// 解码 Drama（经 aux：actors 为 RawMessage 不查型，其余字段查型）。
/// Go save-and-continue 语义：错型字段保持零值（指针字段已分配 → 零值）、
/// 记录首个错误后继续解码后续键；键匹配先精确、再按声明序 fold 回退；
/// 重复键后者覆盖。prefix 为错误字段路径前缀（aux 匿名结构体 → ""）。
pub fn decode_drama(node: &Node, prefix: &str) -> (Drama, Option<String>) {
    let mut d = Drama::default();
    if node.kind != Kind::Object {
        // null → 零值无错；顶层错型 → 报错、结构体保持零值。Go 实测错误
        // 类型为 UnmarshalJSON 内的 aux 匿名结构体（json.RawMessage 在
        // go1.27 的类型名是 jsontext.Value），非 provider.Drama。
        let err = if node.kind == Kind::Null {
            None
        } else {
            Some(format!(
                "json: cannot unmarshal {} into Go value of type struct {{ Actors jsontext.Value \"json:\\\"actors\\\"\"; *provider.alias }}",
                node.kind.name()
            ))
        };
        return (d, err);
    }
    let mut first_err: Option<String> = None;
    for (k, v) in &node.obj {
        let Some(name) = resolve_field(&DRAMA_FIELDS, k) else {
            continue;
        };
        let err = apply_drama_field(&mut d, name, v, prefix);
        if first_err.is_none() {
            first_err = err;
        }
    }
    (d, first_err)
}

/// any 字段的 Marshal 输出：数字经 float64 往返、对象键排序、HTML 转义。
pub fn marshal_any(node: &Node) -> String {
    match node.kind {
        Kind::Null => "null".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => go_float_json(node.num).unwrap_or_else(|| "0".to_string()),
        Kind::String => go_quote(&node.str_val),
        Kind::Array => {
            let items: Vec<String> = node.arr.iter().map(marshal_any).collect();
            format!("[{}]", items.join(","))
        }
        Kind::Object => {
            // Go map[string]any：重复键后者覆盖，marshal 按键字节序排序
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = marshal_any(v);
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

/// Marshal Drama：字段声明序 + omitempty（any 字段无 omitempty，恒输出）。
pub fn marshal_drama(d: &Drama) -> String {
    let mut parts = Vec::new();
    if let Some(v) = d.vip {
        parts.push(format!("\"vip\":{}", v));
    }
    parts.push(format!("\"id\":{}", go_quote(&d.id)));
    if !d.source.is_empty() {
        parts.push(format!("\"source\":{}", go_quote(&d.source)));
    }
    if !d.source_id.is_empty() {
        parts.push(format!("\"sourceId\":{}", go_quote(&d.source_id)));
    }
    parts.push(format!("\"title\":{}", go_quote(&d.title)));
    parts.push(format!("\"name\":{}", go_quote(&d.name)));
    parts.push(format!("\"desc\":{}", go_quote(&d.desc)));
    parts.push(format!("\"intro\":{}", go_quote(&d.intro)));
    for (name, node) in [
        ("cover", &d.cover),
        ("coverUrl", &d.cover_url),
        ("cover_url", &d.cover_url_snake),
        ("image", &d.image),
        ("imageUrl", &d.image_url),
        ("image_url", &d.image_url_snake),
        ("img", &d.img),
        ("pic", &d.pic),
        ("picture", &d.picture),
        ("poster", &d.poster),
        ("thumb", &d.thumb),
        ("thumbnail", &d.thumbnail),
        ("totalEpisode", &d.total_episode),
        ("total_episode", &d.total_episode_snake),
        ("chapterCount", &d.chapter_count),
        ("chapter_count", &d.chapter_count_snake),
        ("episodeCount", &d.episode_count),
        ("episode_count", &d.episode_count_snake),
        ("total", &d.total),
        ("episodes", &d.episodes),
        ("duration", &d.duration),
    ] {
        let rendered = node
            .as_ref()
            .map(marshal_any)
            .unwrap_or_else(|| "null".to_string());
        parts.push(format!("\"{name}\":{rendered}"));
    }
    parts.push(format!("\"channelName\":{}", go_quote(&d.channel_name)));
    parts.push(format!("\"category\":{}", go_quote(&d.category)));
    parts.push(format!("\"categoryName\":{}", go_quote(&d.category_name)));
    parts.push(format!(
        "\"category_name\":{}",
        go_quote(&d.category_name_snake)
    ));
    parts.push(format!("\"typeName\":{}", go_quote(&d.type_name)));
    parts.push(format!("\"type_name\":{}", go_quote(&d.type_name_snake)));
    parts.push(format!("\"sortName\":{}", go_quote(&d.sort_name)));
    parts.push(format!("\"sort_name\":{}", go_quote(&d.sort_name_snake)));
    for (name, val) in [
        ("remark", &d.remark),
        ("score", &d.score),
        ("views", &d.views),
        ("heat", &d.heat),
        ("onlineDate", &d.online_date),
        ("area", &d.area),
        ("year", &d.year),
    ] {
        if !val.is_empty() {
            parts.push(format!("\"{name}\":{}", go_quote(val)));
        }
    }
    if let Some(tags) = &d.tags
        && !tags.is_empty()
    {
        let items: Vec<String> = tags.iter().map(|t| go_quote(t)).collect();
        parts.push(format!("\"tags\":[{}]", items.join(",")));
    }
    if let Some(actors) = &d.actors
        && !actors.is_empty()
    {
        let items: Vec<String> = actors.iter().map(|a| go_quote(a)).collect();
        parts.push(format!("\"actors\":[{}]", items.join(",")));
    }
    if !d.release_status.is_empty() {
        parts.push(format!("\"releaseStatus\":{}", go_quote(&d.release_status)));
    }
    if !d.content_kind.is_empty() {
        parts.push(format!("\"contentKind\":{}", go_quote(&d.content_kind)));
    }
    if let Some(meta) = &d.sort_metadata {
        parts.push(format!("\"sortMetadata\":{}", marshal_meta(meta)));
    }
    format!("{{{}}}", parts.join(","))
}

// ---------- Chapter ----------

/// Chapter 的解码视图。
#[derive(Default)]
pub struct Chapter {
    pub vip: bool,
    pub id: String,
    pub source: String,
    pub title: String,
    pub video_url: String,
    pub current_episode: Option<Node>,
    pub current_episode_raw: String,
    pub media_size: i64,
    pub page_url: String,
    pub referer: String,
    pub vertical: Option<bool>,
}

/// 解码 Chapter。data 为整段入参字节（Node 只存区间偏移，RawMessage 取原文用）。
/// prefix：直接解码 → "Chapter"（错误路径 `Chapter.vip`）；[]Chapter 元素 →
/// ".0"（Go 实测结构体名为空、下标在前，错误路径 `.0.vip`）。
pub fn decode_chapter(node: &Node, data: &[u8], prefix: &str) -> Result<Chapter, String> {
    let mut c = Chapter::default();
    match node.kind {
        Kind::Null => Ok(c),
        Kind::Object => {
            for (k, v) in &node.obj {
                match k.as_str() {
                    "vip" => c.vip = decode_bool(v, &format!("{prefix}.vip"))?,
                    "id" => c.id = decode_string(v, &format!("{prefix}.id"))?,
                    "source" => c.source = decode_string(v, &format!("{prefix}.source"))?,
                    "title" => c.title = decode_string(v, &format!("{prefix}.title"))?,
                    "videoUrl" => c.video_url = decode_string(v, &format!("{prefix}.videoUrl"))?,
                    "currentEpisode" => {
                        // json.RawMessage：接受任何合法 JSON（含 null）；按 Go 解码器
                        // 保留值的原文字节（不含首尾空白），Marshal 时再压缩+HTML 转义
                        c.current_episode = Some(v.clone());
                        c.current_episode_raw = compact_raw(&data[v.start..v.end]);
                    }
                    "mediaSize" => {
                        c.media_size = decode_int(v, &format!("{prefix}.mediaSize"), "int64")?
                    }
                    "pageUrl" => c.page_url = decode_string(v, &format!("{prefix}.pageUrl"))?,
                    "referer" => c.referer = decode_string(v, &format!("{prefix}.referer"))?,
                    "vertical" => {
                        c.vertical = match v.kind {
                            Kind::Null => None,
                            Kind::Bool => Some(v.bool_val),
                            _ => return Err(err_field(v, &format!("{prefix}.vertical"), "bool")),
                        }
                    }
                    _ => {}
                }
            }
            Ok(c)
        }
        _ => Err(err_top(node, "provider.Chapter")),
    }
}

/// Marshal Chapter：字段声明序 + omitempty；RawMessage 紧凑输出。
pub fn marshal_chapter(c: &Chapter) -> String {
    let mut parts = Vec::new();
    if c.vip {
        parts.push("\"vip\":true".to_string());
    }
    parts.push(format!("\"id\":{}", go_quote(&c.id)));
    if !c.source.is_empty() {
        parts.push(format!("\"source\":{}", go_quote(&c.source)));
    }
    parts.push(format!("\"title\":{}", go_quote(&c.title)));
    parts.push(format!("\"videoUrl\":{}", go_quote(&c.video_url)));
    let raw = if c.current_episode_raw.is_empty() {
        "null".to_string()
    } else {
        c.current_episode_raw.clone()
    };
    parts.push(format!("\"currentEpisode\":{raw}"));
    parts.push(format!("\"mediaSize\":{}", c.media_size));
    if !c.page_url.is_empty() {
        parts.push(format!("\"pageUrl\":{}", go_quote(&c.page_url)));
    }
    if !c.referer.is_empty() {
        parts.push(format!("\"referer\":{}", go_quote(&c.referer)));
    }
    if let Some(v) = c.vertical {
        parts.push(format!("\"vertical\":{v}"));
    }
    format!("{{{}}}", parts.join(","))
}

/// Chapter.EpisodeString：字符串 → 整数字面量 → float64，逐级尝试。
/// 实测语义：1e2 经 float 路径得 "100"；0.5 → "0"；1e400 解码失败 → fallback。
pub fn episode_string(c: &Chapter, fallback: i64) -> String {
    if let Some(node) = &c.current_episode {
        // RawMessage 非空且字面量 != "null"（null 节点即字面量 "null"）
        match node.kind {
            Kind::String => {
                // Go 返回 TrimSpace 后的字符串（非空才走这里）
                let s = node.str_val.trim();
                if !s.is_empty() {
                    return s.to_string();
                }
            }
            Kind::Number => {
                // int 尝试：Go 只接受整数字面量（ParseInt）
                if let Ok(n) = node.lit.parse::<i64>()
                    && n > 0
                {
                    return n.to_string();
                }
                // float64 尝试：溢出（1e400）时 Go 解码失败 → fallback
                let f = node.num;
                if f.is_finite() && f > 0.0 {
                    return crate::stdlib::go_f64_to_i64(f).to_string();
                }
            }
            _ => {}
        }
    }
    fallback.to_string()
}
