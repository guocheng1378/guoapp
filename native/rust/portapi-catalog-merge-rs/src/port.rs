//! Rust port of `core/app_catalog_cache.go` 剧库目录缓存合并纯函数集群：
//! migrateNativeDrama / mergeNativeCatalog / mergeNativeDrama /
//! nativeGenericCategory / catalogBaseSource。
//!
//! 桥接口径：nativeDrama / []nativeDrama 以 JSON 串入参，按 Go 1.27
//! encoding/json 结构体解码语义移植（save-and-continue 首错返回、字段路径
//! 用原始 JSON 键、int 字段只收整数字面量、float64 溢出报错带字面量、
//! 顶层切片元素错误路径带前导点且无结构体名前缀——沙箱实测）；解码错误
//! 以 "ERR:"+msg 普通返回（非 Rust error）；结果按字段声明序 + omitempty
//! marshal（HTML 转义与 Go 一致）。

#![forbid(unsafe_code)]

// 错误文案规则（Go 1.27 实测）：数值转换目标（int/float64）的数字错型带
// 原始字面量（"number 1.5"），走 go-compat 的 decode_int/err_field；
// string/bool/切片目标的数字错型不带字面量（裸 "number"），用本地 plain 版本。
use go_compat::gostruct::{decode_int, err_field, err_top};
use go_compat::json::{Kind, Node, go_float_json, go_quote, parse};

/// string/bool/切片目标字段错误：数字不带字面量。
fn err_field_plain(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go struct field {path} of type {typ}",
        node.kind.name()
    )
}

/// 切片元素错误：无 "Go struct field" 前缀，数字不带字面量。
fn err_elem_plain(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into {path} of type {typ}",
        node.kind.name()
    )
}

/// string 字段解码：null → 零值；string → 原值；其他 → 类型错误（无字面量）。
fn decode_string_field(node: &Node, path: &str) -> Result<String, String> {
    match node.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(node.str_val.clone()),
        _ => Err(err_field_plain(node, path, "string")),
    }
}

/// core.nativeDramaMetadataSchema。
const NATIVE_DRAMA_METADATA_SCHEMA: i64 = 2;
/// provider.SourceHuangdou（specs.go）。
const SOURCE_HUANGDOU: &str = "huangdou";
/// provider.SourceDongpiandi（specs.go）。
const SOURCE_DONGPIANDI: &str = "dongpiandi";

/// nativeDrama 的解码视图（Go json.Unmarshal 语义）。
#[derive(Clone, Default)]
struct NativeDrama {
    metadata_schema: i64,
    id: String,
    source: String,
    source_id: String,
    title: String,
    description: String,
    cover: String,
    episodes: i64,
    category: String,
    vip: Option<bool>,
    heat: String,
    views: String,
    online_date: String,
    area: String,
    year: String,
    duration: f64,
    score: String,
    tags: Option<Vec<String>>,
    actors: Option<Vec<String>>,
    release_status: String,
    content_kind: String,
}

/// JSON tag 名表（Go 字段匹配先精确后 EqualFold；tag 均为 ASCII，
/// eq_ignore_ascii_case 与 EqualFold 等价）。
const DRAMA_TAGS: [&str; 21] = [
    "metadataSchema",
    "id",
    "source",
    "sourceId",
    "title",
    "description",
    "cover",
    "episodes",
    "category",
    "vip",
    "heat",
    "views",
    "onlineDate",
    "area",
    "year",
    "duration",
    "score",
    "tags",
    "actors",
    "releaseStatus",
    "contentKind",
];

/// Go 字段匹配：先精确、后大小写折叠；重复键后者覆盖（外层循环天然如此）。
fn resolve_field(key: &str) -> Option<usize> {
    if let Some(i) = DRAMA_TAGS.iter().position(|f| *f == key) {
        return Some(i);
    }
    DRAMA_TAGS.iter().position(|f| f.eq_ignore_ascii_case(key))
}

/// float64 字段解码：null → 0；数字溢出 ±Inf 报错（带字面量，go-compat
/// err_field 的 type_value 处理）；下溢为 0 不报错。
fn decode_f64_field(node: &Node, path: &str) -> Result<f64, String> {
    match node.kind {
        Kind::Null => Ok(0.0),
        Kind::Number => {
            if node.num.is_infinite() {
                Err(err_field(node, path, "float64"))
            } else {
                Ok(node.num)
            }
        }
        _ => Err(err_field(node, path, "float64")),
    }
}

/// *bool 字段解码：null → None（nil）；bool → Some；其他 → 类型错误
/// （类型名 bool 不带指针）。
fn decode_vip_field(node: &Node, path: &str) -> Result<Option<bool>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Bool => Ok(Some(node.bool_val)),
        _ => Err(err_field_plain(node, path, "bool")),
    }
}

/// []string 字段解码：null → None（nil）；数组逐元素（null 元素 → 空串、
/// 非字符串元素报元素错误——路径 `{path}.{i}` 无 "Go struct field" 前缀）；
/// 其他 → 字段错误（类型 []string）。
fn decode_string_slice(node: &Node, path: &str) -> Result<Option<Vec<String>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Array => {
            let mut out = Vec::with_capacity(node.arr.len());
            for (i, e) in node.arr.iter().enumerate() {
                match e.kind {
                    Kind::Null => out.push(String::new()),
                    Kind::String => out.push(e.str_val.clone()),
                    _ => return Err(err_elem_plain(e, &format!("{path}.{i}"), "string")),
                }
            }
            Ok(Some(out))
        }
        _ => Err(err_field_plain(node, path, "[]string")),
    }
}

/// 解码 nativeDrama（Go save-and-continue：首错保存继续解码——包装层只
/// 关心首错文案，故短路返回）。prefix 为已累计的错误字段路径前缀：
/// 顶层结构体 → "nativeDrama"；切片元素 → ".0"（前导点、无结构体名，
/// Go 1.27 实测）。
fn decode_drama_at(node: &Node, prefix: &str) -> Result<NativeDrama, String> {
    match node.kind {
        Kind::Null => Ok(NativeDrama::default()),
        Kind::Object => {
            let mut d = NativeDrama::default();
            for (key, value) in &node.obj {
                let Some(field) = resolve_field(key) else {
                    continue;
                };
                let path = format!("{prefix}.{key}");
                let result = match field {
                    0 => decode_int(value, &path, "int").map(|v| d.metadata_schema = v),
                    1 => decode_string_field(value, &path).map(|v| d.id = v),
                    2 => decode_string_field(value, &path).map(|v| d.source = v),
                    3 => decode_string_field(value, &path).map(|v| d.source_id = v),
                    4 => decode_string_field(value, &path).map(|v| d.title = v),
                    5 => decode_string_field(value, &path).map(|v| d.description = v),
                    6 => decode_string_field(value, &path).map(|v| d.cover = v),
                    7 => decode_int(value, &path, "int").map(|v| d.episodes = v),
                    8 => decode_string_field(value, &path).map(|v| d.category = v),
                    9 => decode_vip_field(value, &path).map(|v| d.vip = v),
                    10 => decode_string_field(value, &path).map(|v| d.heat = v),
                    11 => decode_string_field(value, &path).map(|v| d.views = v),
                    12 => decode_string_field(value, &path).map(|v| d.online_date = v),
                    13 => decode_string_field(value, &path).map(|v| d.area = v),
                    14 => decode_string_field(value, &path).map(|v| d.year = v),
                    15 => decode_f64_field(value, &path).map(|v| d.duration = v),
                    16 => decode_string_field(value, &path).map(|v| d.score = v),
                    17 => decode_string_slice(value, &path).map(|v| d.tags = v),
                    18 => decode_string_slice(value, &path).map(|v| d.actors = v),
                    19 => decode_string_field(value, &path).map(|v| d.release_status = v),
                    20 => decode_string_field(value, &path).map(|v| d.content_kind = v),
                    _ => unreachable!(),
                };
                result?;
            }
            Ok(d)
        }
        _ => Err(err_top(node, "core.nativeDrama")),
    }
}

/// 解码 []nativeDrama：null → nil（空 Vec 等价，merge 输出口径一致）；
/// 数组逐元素（元素路径 `{prefix}.{i}`）；其他 → 顶层错误（类型
/// []core.nativeDrama）。
fn decode_drama_slice_at(node: &Node, prefix: &str) -> Result<Vec<NativeDrama>, String> {
    match node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => {
            let mut items = Vec::with_capacity(node.arr.len());
            for (i, elem) in node.arr.iter().enumerate() {
                let elem_prefix = format!("{prefix}.{i}");
                match elem.kind {
                    Kind::Object | Kind::Null => items.push(decode_drama_at(elem, &elem_prefix)?),
                    _ => return Err(err_elem_plain(elem, &elem_prefix, "core.nativeDrama")),
                }
            }
            Ok(items)
        }
        _ => Err(err_top(node, "[]core.nativeDrama")),
    }
}

/// Marshal nativeDrama：字段声明序 + omitempty（前十个字段无 omitempty 恒
/// 输出，vip 为 *bool nil → null）；HTML 转义走 go_quote。
fn marshal_drama(d: &NativeDrama) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(21);
    parts.push(format!("\"metadataSchema\":{}", d.metadata_schema));
    parts.push(format!("\"id\":{}", go_quote(&d.id)));
    parts.push(format!("\"source\":{}", go_quote(&d.source)));
    parts.push(format!("\"sourceId\":{}", go_quote(&d.source_id)));
    parts.push(format!("\"title\":{}", go_quote(&d.title)));
    parts.push(format!("\"description\":{}", go_quote(&d.description)));
    parts.push(format!("\"cover\":{}", go_quote(&d.cover)));
    parts.push(format!("\"episodes\":{}", d.episodes));
    parts.push(format!("\"category\":{}", go_quote(&d.category)));
    parts.push(format!(
        "\"vip\":{}",
        match d.vip {
            None => "null".to_string(),
            Some(b) => b.to_string(),
        }
    ));
    if !d.heat.is_empty() {
        parts.push(format!("\"heat\":{}", go_quote(&d.heat)));
    }
    if !d.views.is_empty() {
        parts.push(format!("\"views\":{}", go_quote(&d.views)));
    }
    if !d.online_date.is_empty() {
        parts.push(format!("\"onlineDate\":{}", go_quote(&d.online_date)));
    }
    if !d.area.is_empty() {
        parts.push(format!("\"area\":{}", go_quote(&d.area)));
    }
    if !d.year.is_empty() {
        parts.push(format!("\"year\":{}", go_quote(&d.year)));
    }
    if d.duration != 0.0 {
        let rendered = go_float_json(d.duration).unwrap_or_else(|| "0".to_string());
        parts.push(format!("\"duration\":{rendered}"));
    }
    if !d.score.is_empty() {
        parts.push(format!("\"score\":{}", go_quote(&d.score)));
    }
    if let Some(tags) = d.tags.as_ref().filter(|t| !t.is_empty()) {
        parts.push(format!("\"tags\":{}", marshal_string_slice(tags)));
    }
    if let Some(actors) = d.actors.as_ref().filter(|t| !t.is_empty()) {
        parts.push(format!("\"actors\":{}", marshal_string_slice(actors)));
    }
    if !d.release_status.is_empty() {
        parts.push(format!("\"releaseStatus\":{}", go_quote(&d.release_status)));
    }
    if !d.content_kind.is_empty() {
        parts.push(format!("\"contentKind\":{}", go_quote(&d.content_kind)));
    }
    format!("{{{}}}", parts.join(","))
}

fn marshal_string_slice(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| go_quote(s)).collect();
    format!("[{}]", parts.join(","))
}

/// Marshal []nativeDrama：nil → "null"、空 → "[]"（Go 实测口径）。
fn marshal_drama_slice(items: &[NativeDrama]) -> String {
    let parts: Vec<String> = items.iter().map(marshal_drama).collect();
    format!("[{}]", parts.join(","))
}

/// migrateNativeDrama：schema 0 的黄豆条目 VIP=false 语义迁移为 nil；
/// schema<2 的东拼底条目集数清零（旧版把播放量当集数写盘）；最后盖版本号。
fn migrate_native_drama(mut drama: NativeDrama) -> NativeDrama {
    if drama.metadata_schema == 0 && drama.source == SOURCE_HUANGDOU && drama.vip == Some(false) {
        drama.vip = None;
    }
    if drama.metadata_schema < NATIVE_DRAMA_METADATA_SCHEMA && drama.source == SOURCE_DONGPIANDI {
        drama.episodes = 0;
    }
    drama.metadata_schema = NATIVE_DRAMA_METADATA_SCHEMA;
    drama
}

/// nativeGenericCategory：泛化分类白名单（9 个值，含带空格变体）。
fn native_generic_category(category: &str) -> bool {
    matches!(
        category,
        "短剧" | "真人剧" | "漫剧" | "AI剧" | "AI 剧" | "AI短剧" | "AI 短剧" | "AI漫剧" | "AI 漫剧"
    )
}

/// mergeNativeDrama：先双方 migrate；previous 有 ID 且 fresh 不匹配 → 整体
/// 取 fresh；逐字段回填（空/泛化分类/unknown 状态才回填，集数/时长为 0、
/// VIP 为 nil、切片为空才回填）。
fn merge_native_drama(previous: NativeDrama, mut fresh: NativeDrama) -> NativeDrama {
    let previous = migrate_native_drama(previous);
    fresh = migrate_native_drama(fresh);
    if !previous.id.is_empty() && fresh.id != previous.id {
        return fresh;
    }
    if fresh.source.is_empty() {
        fresh.source = previous.source.clone();
    }
    if fresh.source_id.is_empty() {
        fresh.source_id = previous.source_id.clone();
    }
    if fresh.title.is_empty() || fresh.title == "短剧" {
        fresh.title = previous.title.clone();
    }
    if fresh.description.is_empty() {
        fresh.description = previous.description.clone();
    }
    if fresh.cover.is_empty() {
        fresh.cover = previous.cover.clone();
    }
    if fresh.category.is_empty()
        || (native_generic_category(&fresh.category)
            && !previous.category.is_empty()
            && !native_generic_category(&previous.category))
    {
        fresh.category = previous.category.clone();
    }
    if fresh.episodes == 0 {
        fresh.episodes = previous.episodes;
    }
    if fresh.vip.is_none() {
        fresh.vip = previous.vip;
    }
    if fresh.heat.is_empty() {
        fresh.heat = previous.heat.clone();
    }
    if fresh.views.is_empty() {
        fresh.views = previous.views.clone();
    }
    if fresh.online_date.is_empty() {
        fresh.online_date = previous.online_date.clone();
    }
    if fresh.area.is_empty() {
        fresh.area = previous.area.clone();
    }
    if fresh.year.is_empty() {
        fresh.year = previous.year.clone();
    }
    if fresh.score.is_empty() {
        fresh.score = previous.score.clone();
    }
    if fresh.duration == 0.0 {
        fresh.duration = previous.duration;
    }
    if fresh.tags.as_ref().is_none_or(|t| t.is_empty()) {
        fresh.tags = previous.tags;
    }
    if fresh.actors.as_ref().is_none_or(|t| t.is_empty()) {
        fresh.actors = previous.actors;
    }
    if fresh.release_status.is_empty() || fresh.release_status == "unknown" {
        fresh.release_status = previous.release_status.clone();
    }
    if fresh.content_kind.is_empty() {
        fresh.content_kind = previous.content_kind.clone();
    }
    fresh
}

/// mergeNativeCatalog：按 ID 去重合并（首列表内重复 ID 后者覆盖索引，
/// 与 Go map 写入序一致）；命中则逐字段合并，未命中追加。
fn merge_native_catalog(first: Vec<NativeDrama>, second: Vec<NativeDrama>) -> Vec<NativeDrama> {
    let mut items = first;
    let mut indices: std::collections::HashMap<String, usize> =
        std::collections::HashMap::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        indices.insert(item.id.clone(), index);
    }
    for item in second {
        if let Some(&index) = indices.get(&item.id) {
            let merged = merge_native_drama(items[index].clone(), item);
            items[index] = merged;
        } else {
            indices.insert(item.id.clone(), items.len());
            items.push(item);
        }
    }
    items
}

// ---------- 桥接入口（解码错误以 "ERR:" 前缀普通返回） ----------

pub fn port_migrate_native_drama(drama_json: String) -> Result<String, String> {
    let node = match parse(drama_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let drama = match decode_drama_at(&node, "nativeDrama") {
        Ok(d) => d,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    Ok(marshal_drama(&migrate_native_drama(drama)))
}

pub fn port_merge_native_catalog(
    first_json: String,
    second_json: String,
) -> Result<String, String> {
    let first_node = match parse(first_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let first = match decode_drama_slice_at(&first_node, "") {
        Ok(d) => d,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let second_node = match parse(second_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let second = match decode_drama_slice_at(&second_node, "") {
        Ok(d) => d,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    Ok(marshal_drama_slice(&merge_native_catalog(first, second)))
}

pub fn port_merge_native_drama(
    previous_json: String,
    fresh_json: String,
) -> Result<String, String> {
    let previous_node = match parse(previous_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let previous = match decode_drama_at(&previous_node, "nativeDrama") {
        Ok(d) => d,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let fresh_node = match parse(fresh_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let fresh = match decode_drama_at(&fresh_node, "nativeDrama") {
        Ok(d) => d,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    Ok(marshal_drama(&merge_native_drama(previous, fresh)))
}

pub fn port_native_generic_category(category: String) -> Result<bool, String> {
    Ok(native_generic_category(&category))
}

pub fn port_catalog_base_source(key: String) -> Result<String, String> {
    // strings.Cut(key, "|")：取首个 "|" 前的段；无分隔符返回原串。
    Ok(key.split('|').next().unwrap_or("").to_string())
}
