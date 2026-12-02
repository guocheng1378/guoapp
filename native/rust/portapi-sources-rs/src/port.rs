//! Rust port of `core/app_sources.go` 站源任务管理纯函数集群：
//! 记录恢复修复（PortSourceRecordRestore）、状态组装（PortSourceStatus）、
//! 启动校验闸门（PortSourceStartGate）、任务收尾分类（PortSourceTaskFinish）、
//! 补齐资料选择（PortSourcePendingMetadata）、分页推进（PortSourceNextPage）。
//!
//! 桥接口径：记录/条目以 JSON 串入参出参，按 Go 1.27 encoding/json 结构体
//! 解码语义移植（save-and-continue 首错短路、字段路径用原始 JSON 键、
//! int 字段只收整数字面量、时间字段按 time.Time 的 RFC3339 方言解析输出、
//! map 键 marshal 按字节序排序）；解码错误以 "ERR:"+msg 普通返回。
//! 时间一律显式注入（空串按 Go time.Time 零值），不消费真实时钟。

#![forbid(unsafe_code)]

use go_compat::gostruct::{decode_int, err_field, err_top};
use go_compat::gotime::{format_rfc3339, parse_rfc3339};
use go_compat::json::{Kind, Node, go_float_json, go_quote, parse};
use go_compat::stdlib::url_parse;

// ---------- 复制自 portapi-catalog-merge-rs 的 nativeDrama 解码/序列化 ----------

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

// ---------- 复制自 portapi-normalize-rs 的来源归一/反解 ----------

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

static ALIAS_TABLE: &[(&str, &str)] = &[
    ("hongguo", "hongguo"),
    ("hongguoduanju.com", "hongguo"),
    ("huangju", "huangju"),
    ("huangju.net", "huangju"),
    ("api.huangju.net", "huangju"),
    ("huangguo", "huangguoai"),
    ("huangguoai", "huangguoai"),
    ("huangguoai.com", "huangguoai"),
    ("huangguoai.io", "huangguoai"),
    ("heitao", "heitao"),
    ("heitaodj.com", "heitao"),
    ("www.heitaodj.com", "heitao"),
    ("hanxiaoquan", "hanxiaoquan"),
    ("韩小圈", "hanxiaoquan"),
    ("jennyhow.com", "hanxiaoquan"),
    ("www.jennyhow.com", "hanxiaoquan"),
    ("jinguoduanju", "jinguoduanju"),
    ("禁果短剧", "jinguoduanju"),
    ("jinguoduanju.app", "jinguoduanju"),
    ("jgdj.app", "jinguoduanju"),
    ("beabox", "beabox"),
    ("笔盒", "beabox"),
    ("beabox.cc", "beabox"),
    ("www.beabox.cc", "beabox"),
    ("beabox.live", "beabox"),
    ("bihe198.com", "beabox"),
    ("beabox.net", "beabox"),
    ("www.beabox.net", "beabox"),
    ("cloudfront", "cloudfront"),
    ("yeguo", "yeguo"),
    ("ygdj7.com", "yeguo"),
    ("www.ygdj7.com", "yeguo"),
    ("attract.vgbyziuz.cc", "yeguo"),
    ("as.vgbyziuz.cc", "yeguo"),
    ("anyway.vgbyziuz.cc", "yeguo"),
    ("analyze.buxefaex.cc", "yeguo"),
    ("delta.ygrwdsgt.cc", "yeguo"),
    ("yeguodj.com", "yeguo"),
    ("www.yeguodj.com", "yeguo"),
    ("ocdjlxow.cc", "yeguo"),
    ("www.ocdjlxow.cc", "yeguo"),
    ("awlaxemk.cc", "yeguo"),
    ("vuenadqi.cc", "yeguo"),
    ("yaguo", "yaguo"),
    ("xingya", "yaguo"),
    ("星芽", "yaguo"),
    ("app.whjzjx.cn", "yaguo"),
    ("maoguo", "maoguo"),
    ("qimao", "maoguo"),
    ("七猫", "maoguo"),
    ("api-store.qmplaylet.com", "maoguo"),
    ("fanguo", "fanguo"),
    ("xifan", "fanguo"),
    ("西饭", "fanguo"),
    ("xifan-api-cn.youlishipin.com", "fanguo"),
    ("heguo", "heguo"),
    ("hema", "heguo"),
    ("河马", "heguo"),
    ("www.kuaikaw.cn", "heguo"),
    ("kuaikaw.cn", "heguo"),
    ("xingguo", "xingguo"),
    ("xingxing", "xingguo"),
    ("星星", "xingguo"),
    ("read.api.duodutek.com", "xingguo"),
    ("huaguo", "huaguo"),
    ("huasheng", "huaguo"),
    ("花生", "huaguo"),
    ("www.zywest263.com", "huaguo"),
    ("wangguo", "wangguo"),
    ("duanjuwangzhan", "wangguo"),
    ("短剧网站", "wangguo"),
    ("www.duanju2.com", "wangguo"),
    ("faguo", "faguo"),
    ("168", "faguo"),
    ("xzyx168", "faguo"),
    ("www.xzyx168.com", "faguo"),
    ("wuguo", "wuguo"),
    ("wuwu", "wuguo"),
    ("五五", "wuguo"),
    ("www.duanju55.com", "wuguo"),
    ("yingshigongchang", "yingshigongchang"),
    ("影视工厂", "yingshigongchang"),
    ("cj.lziapi.com", "yingshigongchang"),
    ("360zy", "360zy"),
    ("360", "360zy"),
    ("360zy.com", "360zy"),
    ("modu", "modu"),
    ("魔都", "modu"),
    ("moduapi.cc", "modu"),
    ("caiji.moduapi.cc", "modu"),
    ("dytt", "dytt"),
    ("电影天堂", "dytt"),
    ("dyttzyapi.com", "dytt"),
    ("caiji.dyttzyapi.com", "dytt"),
    ("shandian", "shandian"),
    ("闪电", "shandian"),
    ("sdzyapi.com", "shandian"),
    ("hongniu", "hongniu"),
    ("红牛", "hongniu"),
    ("hongniuzy2.com", "hongniu"),
    ("niuniuzy", "niuniuzy"),
    ("niuniuzy.me", "niuniuzy"),
    ("api.niuniuzy.me", "niuniuzy"),
    ("wsyzy", "wsyzy"),
    ("无水印", "wsyzy"),
    ("wsyzy.net", "wsyzy"),
    ("api.wsyzy.net", "wsyzy"),
    ("yunzhui", "yunzhui"),
    ("云追", "yunzhui"),
    ("u.gslock.com", "yunzhui"),
    ("zy155", "zy155"),
    ("155", "zy155"),
    ("155api.com", "zy155"),
    ("155zy2.com", "zy155"),
    ("yutu", "yutu"),
    ("apiyutu.com", "yutu"),
    ("fanhao", "fanhao"),
    ("fhapi9.com", "fanhao"),
    ("lsbzy", "lsbzy"),
    ("apilsbzy1.com", "lsbzy"),
    ("hsck", "hsck"),
    ("hsckzy.xyz", "hsck"),
    ("danaizi", "danaizi"),
    ("apidanaizi.com", "danaizi"),
    ("jkun", "jkun"),
    ("jkunzyapi.com", "jkun"),
    ("lebo", "lebo"),
    ("lbapi9.com", "lebo"),
    ("senlin", "senlin"),
    ("slapibf.com", "senlin"),
    ("beiyong.slapibf.com", "senlin"),
    ("doudou", "doudou"),
    ("doudouzy.com", "doudou"),
    ("api.douapi.cc", "doudou"),
    ("didi", "didi"),
    ("didizy.com", "didi"),
    ("api.ddapi.cc", "didi"),
    ("heiliao", "heiliao"),
    ("heiliaozy.cc", "heiliao"),
    ("heiliaozyapi.com", "heiliao"),
    ("taohua", "taohua"),
    ("thzy1.me", "taohua"),
    ("thzy8.me", "taohua"),
    ("souav", "souav"),
    ("souavzyw.com", "souav"),
    ("api.souavzyw.net", "souav"),
    ("ckzy", "ckzy"),
    ("ckzy.me", "ckzy"),
    ("aosika", "aosika"),
    ("aosikazy.com", "aosika"),
];

/// Go provider.Canonical：ToLower(TrimSpace) 查别名表，未命中返回
/// TrimSpace 原值。
fn canonical(source: &str) -> String {
    let key = go_trim(source).to_lowercase();
    match ALIAS_TABLE.iter().find(|(a, _)| *a == key) {
        Some((_, c)) => c.to_string(),
        None => key,
    }
}

/// Go provider.KnownSource：规范化后命中注册表（静态表）即已知。
fn known_source(source: &str) -> bool {
    let c = canonical(source);
    ALIAS_TABLE.iter().any(|(_, known)| *known == c)
}

/// Go provider.SplitDramaID：TrimSpace → Cut(":") → Canonical →
/// sourceID 非空且 KnownSource 才 ok。
fn split_provider_drama_id(id: &str) -> Option<(String, String)> {
    let trimmed = go_trim(id);
    let (before, after, found) = match trimmed.find(':') {
        Some(pos) => (&trimmed[..pos], &trimmed[pos + 1..], true),
        None => (trimmed, "", false),
    };
    let source = canonical(before);
    if !found || go_trim(after).is_empty() || !known_source(&source) {
        return None;
    }
    Some((source, go_trim(after).to_string()))
}

// ---------- Go time.Time 对齐层 ----------

/// Go time.Time：epoch 秒 + 纳秒 + 原始偏移（marshal 保留偏移）。
#[derive(Clone, Copy, Debug)]
pub struct GoTime {
    secs: i64,
    nanos: u32,
    offset: i32,
}

impl Default for GoTime {
    fn default() -> Self {
        Self::zero()
    }
}

impl GoTime {
    /// Go time.Time 零值（0001-01-01T00:00:00 UTC）。
    pub fn zero() -> Self {
        GoTime {
            secs: -62135596800,
            nanos: 0,
            offset: 0,
        }
    }

    pub fn is_zero(&self) -> bool {
        self.secs == -62135596800 && self.nanos == 0
    }

    /// encoding/json 的 time.Time 解码：null 是 no-op（保持零值），字符串走
    /// RFC3339 方言（错误文案由 go-compat 对齐），其他类型报字段错误。
    pub fn from_json(node: &Node, path: &str) -> Result<GoTime, String> {
        match node.kind {
            Kind::Null => Ok(GoTime::zero()),
            Kind::String => match parse_rfc3339(&node.str_val) {
                Ok((secs, nanos, offset)) => Ok(GoTime {
                    secs,
                    nanos,
                    offset,
                }),
                Err(msg) => Err(msg),
            },
            _ => Err(err_field_plain(node, path, "time.Time")),
        }
    }

    /// 包装层注入时间（sourcesParseTime 口径）：空串或解析失败按零值。
    pub fn parse_lenient(raw: &str) -> GoTime {
        if raw.is_empty() {
            return GoTime::zero();
        }
        match parse_rfc3339(raw) {
            Ok((secs, nanos, offset)) => GoTime {
                secs,
                nanos,
                offset,
            },
            Err(_) => GoTime::zero(),
        }
    }

    /// 绝对时间比较（偏移不影响先后）。
    pub fn before(&self, other: &GoTime) -> bool {
        (self.secs, self.nanos) < (other.secs, other.nanos)
    }

    /// time.Sub：i128 差值后钳制到 ±maxDuration（Go 实测口径）。
    pub fn sub_nanos(&self, other: &GoTime) -> i64 {
        let diff = (self.secs as i128 - other.secs as i128) * 1_000_000_000
            + (self.nanos as i128 - other.nanos as i128);
        diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64
    }

    /// Marshal：RFC3339 纳秒（小数去尾零），保留原偏移；输出为带引号的
    /// JSON 字符串（Go time.Time marshal 语义）。
    pub fn marshal(&self) -> String {
        go_quote(&format_rfc3339(self.secs, self.nanos, self.offset))
    }
}

// ---------- nativeSourceRecord / nativeSourceHealth 解码与序列化 ----------

/// map[string]time.Time 的解码视图：文档序后者覆盖，marshal 按键字节序。
pub type TimeMap = Vec<(String, GoTime)>;

/// 解码 map[string]time.Time：null → None（no-op）；对象逐键；其他报错。
fn decode_time_map(node: &Node, path: &str) -> Result<Option<TimeMap>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Object => {
            let mut out: TimeMap = Vec::new();
            for (key, value) in &node.obj {
                // Go map 值解码错误路径：字段路径 + "." + 原始键。
                let entry = GoTime::from_json(value, &format!("{path}.{key}"))?;
                match out.iter_mut().find(|(k, _)| k == key) {
                    Some(slot) => slot.1 = entry,
                    None => out.push((key.clone(), entry)),
                }
            }
            Ok(Some(out))
        }
        _ => Err(err_field_plain(node, path, "map[string]time.Time")),
    }
}

/// marshal map[string]time.Time：键字节序排序 + HTML 转义；nil → "null"。
fn marshal_time_map(map: &Option<TimeMap>) -> String {
    let Some(entries) = map else {
        return "null".to_string();
    };
    let mut sorted: Vec<&(String, GoTime)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let parts: Vec<String> = sorted
        .iter()
        .map(|(k, v)| format!("{}:{}", go_quote(k), v.marshal()))
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// map 取值：缺失键 → 零值（Go map 取零值语义）。
fn time_map_get(map: &Option<TimeMap>, key: &str) -> GoTime {
    match map {
        Some(entries) => entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| *v)
            .unwrap_or_else(GoTime::zero),
        None => GoTime::zero(),
    }
}

/// nativeHealthStep 的解码视图。
#[derive(Clone, Default)]
struct HealthStep {
    name: String,
    state: String,
    message: String,
    host: String,
    http_status: i64,
    elapsed_ms: i64,
    cf_ray: String,
}

const STEP_TAGS: [&str; 7] = [
    "name",
    "state",
    "message",
    "host",
    "httpStatus",
    "elapsedMs",
    "cfRay",
];

fn resolve_step_field(key: &str) -> Option<usize> {
    if let Some(i) = STEP_TAGS.iter().position(|f| *f == key) {
        return Some(i);
    }
    STEP_TAGS.iter().position(|f| f.eq_ignore_ascii_case(key))
}

impl HealthStep {
    fn from_node(node: &Node, prefix: &str) -> Result<HealthStep, String> {
        let mut step = HealthStep::default();
        match node.kind {
            Kind::Null => Ok(step),
            Kind::Object => {
                for (key, value) in &node.obj {
                    let Some(field) = resolve_step_field(key) else {
                        continue;
                    };
                    let path = format!("{prefix}.{key}");
                    let result = match field {
                        0 => decode_string_field(value, &path).map(|v| step.name = v),
                        1 => decode_string_field(value, &path).map(|v| step.state = v),
                        2 => decode_string_field(value, &path).map(|v| step.message = v),
                        3 => decode_string_field(value, &path).map(|v| step.host = v),
                        4 => decode_int(value, &path, "int").map(|v| step.http_status = v),
                        5 => decode_int(value, &path, "int64").map(|v| step.elapsed_ms = v),
                        6 => decode_string_field(value, &path).map(|v| step.cf_ray = v),
                        _ => unreachable!(),
                    };
                    result?;
                }
                Ok(step)
            }
            _ => Err(err_elem_plain(node, prefix, "core.nativeHealthStep")),
        }
    }

    fn marshal(&self) -> String {
        let mut parts = Vec::with_capacity(7);
        parts.push(format!("\"name\":{}", go_quote(&self.name)));
        parts.push(format!("\"state\":{}", go_quote(&self.state)));
        parts.push(format!("\"message\":{}", go_quote(&self.message)));
        if !self.host.is_empty() {
            parts.push(format!("\"host\":{}", go_quote(&self.host)));
        }
        if self.http_status != 0 {
            parts.push(format!("\"httpStatus\":{}", self.http_status));
        }
        parts.push(format!("\"elapsedMs\":{}", self.elapsed_ms));
        if !self.cf_ray.is_empty() {
            parts.push(format!("\"cfRay\":{}", go_quote(&self.cf_ray)));
        }
        format!("{{{}}}", parts.join(","))
    }
}

/// nativeSourceHealth 的解码视图。
#[derive(Clone, Default)]
struct SourceHealth {
    checked_at: GoTime,
    state: String,
    sample: String,
    steps: Option<Vec<HealthStep>>,
}

const HEALTH_TAGS: [&str; 4] = ["checkedAt", "state", "sample", "steps"];

fn resolve_health_field(key: &str) -> Option<usize> {
    if let Some(i) = HEALTH_TAGS.iter().position(|f| *f == key) {
        return Some(i);
    }
    HEALTH_TAGS.iter().position(|f| f.eq_ignore_ascii_case(key))
}

impl SourceHealth {
    fn from_node(node: &Node, prefix: &str) -> Result<SourceHealth, String> {
        let mut health = SourceHealth::default();
        match node.kind {
            Kind::Null => Ok(health),
            Kind::Object => {
                for (key, value) in &node.obj {
                    let Some(field) = resolve_health_field(key) else {
                        continue;
                    };
                    let path = format!("{prefix}.{key}");
                    let result = match field {
                        0 => GoTime::from_json(value, &path).map(|v| health.checked_at = v),
                        1 => decode_string_field(value, &path).map(|v| health.state = v),
                        2 => decode_string_field(value, &path).map(|v| health.sample = v),
                        3 => match value.kind {
                            Kind::Null => {
                                let _: () = health.steps = None;
                                Ok(())
                            }
                            Kind::Array => {
                                let mut steps = Vec::with_capacity(value.arr.len());
                                for (i, elem) in value.arr.iter().enumerate() {
                                    steps
                                        .push(HealthStep::from_node(elem, &format!("{path}.{i}"))?);
                                }
                                let _: () = health.steps = Some(steps);
                                Ok(())
                            }
                            _ => Err(err_field_plain(value, &path, "[]core.nativeHealthStep")),
                        },
                        _ => unreachable!(),
                    };
                    result?;
                }
                Ok(health)
            }
            _ => Err(err_field_plain(node, prefix, "core.nativeSourceHealth")),
        }
    }

    fn marshal(&self) -> String {
        let mut parts = Vec::with_capacity(4);
        parts.push(format!("\"checkedAt\":{}", self.checked_at.marshal()));
        parts.push(format!("\"state\":{}", go_quote(&self.state)));
        parts.push(format!("\"sample\":{}", go_quote(&self.sample)));
        let steps = match &self.steps {
            None => "null".to_string(),
            Some(items) => {
                let parts: Vec<String> = items.iter().map(HealthStep::marshal).collect();
                format!("[{}]", parts.join(","))
            }
        };
        parts.push(format!("\"steps\":{steps}"));
        format!("{{{}}}", parts.join(","))
    }
}

/// nativeSourceRecord 的解码视图。
#[derive(Clone, Default)]
struct SourceRecord {
    operation: String,
    running: bool,
    stage: String,
    completed: i64,
    total: i64,
    added: i64,
    error: String,
    needs_save: bool,
    started_at: GoTime,
    finished_at: GoTime,
    retry_at: GoTime,
    health: Option<SourceHealth>,
    metadata_checked: Option<TimeMap>,
    metadata_retry_at: Option<TimeMap>,
    metadata_cursor: String,
}

const RECORD_TAGS: [&str; 15] = [
    "operation",
    "running",
    "stage",
    "completed",
    "total",
    "added",
    "error",
    "needsSave",
    "startedAt",
    "finishedAt",
    "retryAt",
    "health",
    "metadataChecked",
    "metadataRetryAt",
    "metadataCursor",
];

fn resolve_record_field(key: &str) -> Option<usize> {
    if let Some(i) = RECORD_TAGS.iter().position(|f| *f == key) {
        return Some(i);
    }
    RECORD_TAGS.iter().position(|f| f.eq_ignore_ascii_case(key))
}

impl SourceRecord {
    /// 解码 nativeSourceRecord：顶层 null → 零值；对象逐键（先精确后
    /// EqualFold，重复键后者覆盖）；其他报顶层错误。
    fn from_node(node: &Node, prefix: &str) -> Result<SourceRecord, String> {
        let mut record = SourceRecord::default();
        match node.kind {
            Kind::Null => Ok(record),
            Kind::Object => {
                for (key, value) in &node.obj {
                    let Some(field) = resolve_record_field(key) else {
                        continue;
                    };
                    let path = format!("{prefix}.{key}");
                    let result = match field {
                        0 => decode_string_field(value, &path).map(|v| record.operation = v),
                        1 => match value.kind {
                            Kind::Null => {
                                let _: () = record.running = false;
                                Ok(())
                            }
                            Kind::Bool => {
                                let _: () = record.running = value.bool_val;
                                Ok(())
                            }
                            _ => Err(err_field_plain(value, &path, "bool")),
                        },
                        2 => decode_string_field(value, &path).map(|v| record.stage = v),
                        3 => decode_int(value, &path, "int").map(|v| record.completed = v),
                        4 => decode_int(value, &path, "int").map(|v| record.total = v),
                        5 => decode_int(value, &path, "int").map(|v| record.added = v),
                        6 => decode_string_field(value, &path).map(|v| record.error = v),
                        7 => match value.kind {
                            Kind::Null => {
                                let _: () = record.needs_save = false;
                                Ok(())
                            }
                            Kind::Bool => {
                                let _: () = record.needs_save = value.bool_val;
                                Ok(())
                            }
                            _ => Err(err_field_plain(value, &path, "bool")),
                        },
                        8 => GoTime::from_json(value, &path).map(|v| record.started_at = v),
                        9 => GoTime::from_json(value, &path).map(|v| record.finished_at = v),
                        10 => GoTime::from_json(value, &path).map(|v| record.retry_at = v),
                        11 => match value.kind {
                            Kind::Null => {
                                let _: () = record.health = None;
                                Ok(())
                            }
                            Kind::Object => SourceHealth::from_node(value, &path)
                                .map(|v| record.health = Some(v)),
                            _ => Err(err_field_plain(value, &path, "core.nativeSourceHealth")),
                        },
                        12 => decode_time_map(value, &path).map(|v| record.metadata_checked = v),
                        13 => decode_time_map(value, &path).map(|v| record.metadata_retry_at = v),
                        14 => decode_string_field(value, &path).map(|v| record.metadata_cursor = v),
                        _ => unreachable!(),
                    };
                    result?;
                }
                Ok(record)
            }
            _ => Err(err_top(node, "core.nativeSourceRecord")),
        }
    }

    /// Marshal：字段声明序 + omitempty（时间字段恒输出，零值打
    /// "0001-01-01T00:00:00Z"）。
    fn marshal(&self) -> String {
        let mut parts = Vec::with_capacity(15);
        parts.push(format!("\"operation\":{}", go_quote(&self.operation)));
        parts.push(format!("\"running\":{}", self.running));
        parts.push(format!("\"stage\":{}", go_quote(&self.stage)));
        parts.push(format!("\"completed\":{}", self.completed));
        parts.push(format!("\"total\":{}", self.total));
        parts.push(format!("\"added\":{}", self.added));
        if !self.error.is_empty() {
            parts.push(format!("\"error\":{}", go_quote(&self.error)));
        }
        if self.needs_save {
            parts.push("\"needsSave\":true".to_string());
        }
        parts.push(format!("\"startedAt\":{}", self.started_at.marshal()));
        parts.push(format!("\"finishedAt\":{}", self.finished_at.marshal()));
        parts.push(format!("\"retryAt\":{}", self.retry_at.marshal()));
        if let Some(health) = &self.health {
            parts.push(format!("\"health\":{}", health.marshal()));
        }
        if let Some(map) = &self.metadata_checked
            && !map.is_empty()
        {
            parts.push(format!(
                "\"metadataChecked\":{}",
                marshal_time_map(&self.metadata_checked)
            ));
        }
        if let Some(map) = &self.metadata_retry_at
            && !map.is_empty()
        {
            parts.push(format!(
                "\"metadataRetryAt\":{}",
                marshal_time_map(&self.metadata_retry_at)
            ));
        }
        if !self.metadata_cursor.is_empty() {
            parts.push(format!(
                "\"metadataCursor\":{}",
                go_quote(&self.metadata_cursor)
            ));
        }
        format!("{{{}}}", parts.join(","))
    }
}

// ---------- 友好错误翻译（provider.FriendlyError 对齐） ----------

/// friendlyErrorHints：顺序即匹配优先级，大小写敏感原文包含判断。
const FRIENDLY_ERROR_HINTS: [(&str, &str); 14] = [
    ("no such host", "域名无法解析，站点可能已更换地址或下线"),
    ("connection refused", "站点拒绝连接，服务可能已下线"),
    ("connection reset", "连接被站点重置，请稍后重试"),
    ("connection timed out", "连接超时，站点响应缓慢或不可达"),
    (
        "timeout awaiting response headers",
        "连接超时，站点响应缓慢或不可达",
    ),
    (
        "context deadline exceeded",
        "连接超时，站点响应缓慢或不可达",
    ),
    ("Client.Timeout", "连接超时，站点响应缓慢或不可达"),
    ("i/o timeout", "连接超时，站点响应缓慢或不可达"),
    ("network is unreachable", "网络不可达，请检查设备网络后重试"),
    ("no route to host", "网络不可达，请检查设备网络后重试"),
    ("tls:", "安全连接验证失败，站点证书异常"),
    ("x509:", "安全连接验证失败，站点证书异常"),
    ("EOF", "连接被中断，请稍后重试"),
    ("broken pipe", "连接被中断，请稍后重试"),
];

/// RedactErrorString：URL 字面量脱敏（用户名换 redacted、查询串与片段
/// 打码）；解析失败整段替换为占位文案。
fn redact_error_string(s: &str) -> String {
    let re = regex::Regex::new(r#"(?i)(?:https?|socks5h?)://[^\s"'<>]+"#).unwrap();
    re.replace_all(s, |caps: &regex::Captures| {
        let raw = caps.get(0).unwrap().as_str();
        let Ok(mut url) = url_parse(raw) else {
            return "[无效 URL 已隐藏]".to_string();
        };
        if url.host.is_empty() {
            return raw.to_string();
        }
        if let Some(user) = &url.user {
            let _ = user;
            url.user = Some(go_compat::stdlib::UserInfo {
                username: b"redacted".to_vec(),
                password: Vec::new(),
                password_set: false,
            });
        }
        if !url.raw_query.is_empty() {
            url.raw_query = "[redacted]".to_string();
        }
        if !url.fragment.is_empty() || !url.raw_fragment.is_empty() {
            url.fragment = b"redacted".to_vec();
            url.raw_fragment = Vec::new();
        }
        url.to_url_string()
    })
    .to_string()
}

/// friendlyErrorText：先脱敏再按提示表翻译。
fn friendly_error_text(err_msg: &str) -> String {
    let text = redact_error_string(err_msg);
    for (hint, replacement) in FRIENDLY_ERROR_HINTS {
        if text.contains(hint) {
            return replacement.to_string();
        }
    }
    text
}

// ---------- 端口函数 ----------

/// PortSourceRecordRestore：loadSourceRecords 的逐记录修复。
/// 解码错误以 "ERR:"+msg 普通返回（生成 lib.rs 对 Err 会 panic）。
pub fn port_source_record_restore(records_json: String) -> Result<String, String> {
    match port_source_record_restore_inner(records_json) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_source_record_restore_inner(records_json: String) -> Result<String, String> {
    let node = parse(records_json.as_bytes())?;
    let mut out: Vec<(String, SourceRecord)> = Vec::new();
    match node.kind {
        Kind::Null => {}
        Kind::Object => {
            for (source, value) in &node.obj {
                // map 值解码错误路径：前导点 + map 键（无结构体类型名）。
                let record = match value.kind {
                    Kind::Null | Kind::Object => {
                        SourceRecord::from_node(value, &format!(".{source}"))?
                    }
                    _ => {
                        return Err(err_field_plain(
                            value,
                            &format!(".{source}"),
                            "core.nativeSourceRecord",
                        ));
                    }
                };
                // isHuangguoProviderSource：录制进程无 JS 模块注册，静态
                // 注册表即全集，且 43 条 spec 全部属于黄豆果/短剧族。
                if !known_source(source) {
                    continue;
                }
                let mut record = record;
                if record.running {
                    record.running = false;
                    record.stage = "任务已中断".to_string();
                    record.error = "上次任务未完成，已保留已更新内容，可重新开始".to_string();
                }
                if record.needs_save {
                    record.needs_save = false;
                    record.stage = "上次保存未完成".to_string();
                    record.error = "已恢复可读取的缓存，请重新更新".to_string();
                }
                match out.iter_mut().find(|(k, _)| k == source) {
                    Some(slot) => slot.1 = record,
                    None => out.push((source.clone(), record)),
                }
            }
        }
        _ => return Err(err_top(&node, "map[string]core.nativeSourceRecord")),
    }
    out.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let parts: Vec<String> = out
        .iter()
        .map(|(k, v)| format!("{}:{}", go_quote(k), v.marshal()))
        .collect();
    Ok(format!("{{{}}}", parts.join(",")))
}

/// PortSourceStatus：sourceStatusLocked 的状态组装。
/// 解码错误以 "ERR:"+msg 普通返回（生成 lib.rs 对 Err 会 panic）。
pub fn port_source_status(
    source: String,
    record_json: String,
    state_json: String,
    vip_flags_json: String,
    warning: String,
    count: i64,
) -> Result<String, String> {
    match port_source_status_inner(
        source,
        record_json,
        state_json,
        vip_flags_json,
        warning,
        count,
    ) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_source_status_inner(
    source: String,
    record_json: String,
    state_json: String,
    vip_flags_json: String,
    warning: String,
    count: i64,
) -> Result<String, String> {
    let record_node = parse(record_json.as_bytes())?;
    let record = SourceRecord::from_node(&record_node, "nativeSourceRecord")?;
    let state_node = parse(state_json.as_bytes())?;
    // sourcesState 平铺入参：page/hasMore/updatedAt/found。
    let mut page = 0i64;
    let mut has_more = false;
    let mut updated_at = GoTime::zero();
    let mut found = false;
    match state_node.kind {
        Kind::Object => {
            for (key, value) in &state_node.obj {
                let path = format!("sourcesState.{key}");
                let field = if let Some(i) = ["page", "hasMore", "updatedAt", "found"]
                    .iter()
                    .position(|f| *f == key)
                {
                    i
                } else if let Some(i) = ["page", "hasMore", "updatedAt", "found"]
                    .iter()
                    .position(|f| f.eq_ignore_ascii_case(key))
                {
                    i
                } else {
                    continue;
                };
                match field {
                    0 => page = decode_int(value, &path, "int")?,
                    1 => match value.kind {
                        Kind::Null => {}
                        Kind::Bool => has_more = value.bool_val,
                        _ => return Err(err_field_plain(value, &path, "bool")),
                    },
                    2 => updated_at = GoTime::from_json(value, &path)?,
                    3 => match value.kind {
                        Kind::Null => {}
                        Kind::Bool => found = value.bool_val,
                        _ => return Err(err_field_plain(value, &path, "bool")),
                    },
                    _ => {}
                }
            }
        }
        Kind::Null => {}
        _ => return Err(err_top(&state_node, "core.sourcesState")),
    }
    let flags_node = parse(vip_flags_json.as_bytes())?;
    let mut vip_flags: Vec<bool> = Vec::new();
    match flags_node.kind {
        Kind::Null => {}
        Kind::Array => {
            for (i, elem) in flags_node.arr.iter().enumerate() {
                match elem.kind {
                    Kind::Null => vip_flags.push(false),
                    Kind::Bool => vip_flags.push(elem.bool_val),
                    // Go []bool 元素解码错误路径：".{索引}"。
                    _ => {
                        return Err(err_elem_plain(elem, &format!(".{i}"), "bool"));
                    }
                }
            }
        }
        _ => return Err(err_top(&flags_node, "[]bool")),
    }
    let source = canonical(&source);
    let mut unknown_vip = 0i64;
    if source == "huangdou" {
        for flag in &vip_flags {
            if *flag {
                unknown_vip += 1;
            }
        }
    }
    let mut stage = record.stage.clone();
    if !warning.is_empty() && !record.running && stage == "已完成" {
        stage = "等待保存".to_string();
    }
    let mut parts = Vec::with_capacity(18);
    parts.push(format!("\"unknownVip\":{unknown_vip}"));
    parts.push(format!("\"source\":{}", go_quote(&source)));
    parts.push(format!("\"count\":{count}"));
    parts.push(format!("\"page\":{}", std::cmp::max(1, page)));
    parts.push(format!("\"hasMore\":{}", !found || has_more));
    parts.push(format!("\"updatedAt\":{}", updated_at.marshal()));
    parts.push(format!("\"operation\":{}", go_quote(&record.operation)));
    parts.push(format!("\"running\":{}", record.running));
    parts.push(format!("\"stage\":{}", go_quote(&stage)));
    parts.push(format!("\"completed\":{}", record.completed));
    parts.push(format!("\"total\":{}", record.total));
    parts.push(format!("\"added\":{}", record.added));
    if !record.error.is_empty() {
        parts.push(format!("\"error\":{}", go_quote(&record.error)));
    }
    if !warning.is_empty() {
        parts.push(format!("\"storageError\":{}", go_quote(&warning)));
    }
    parts.push(format!("\"startedAt\":{}", record.started_at.marshal()));
    parts.push(format!("\"finishedAt\":{}", record.finished_at.marshal()));
    parts.push(format!("\"retryAt\":{}", record.retry_at.marshal()));
    if let Some(health) = &record.health {
        parts.push(format!("\"health\":{}", health.marshal()));
    }
    Ok(format!("{{{}}}", parts.join(",")))
}

/// PortSourceStartGate：startSourceTask 的校验前缀；"OK" 放行，否则
/// "ERR:"+文案。解码错误以 "ERR:"+msg 普通返回（生成 lib.rs 对 Err 会 panic）。
pub fn port_source_start_gate(
    source: String,
    operation: String,
    drama_id: String,
    drama_source: String,
    retry_at_json: String,
    now_json: String,
) -> Result<String, String> {
    match port_source_start_gate_inner(
        source,
        operation,
        drama_id,
        drama_source,
        retry_at_json,
        now_json,
    ) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_source_start_gate_inner(
    source: String,
    operation: String,
    drama_id: String,
    drama_source: String,
    retry_at_json: String,
    now_json: String,
) -> Result<String, String> {
    let source = canonical(&source);
    let available = portapi_build_rs::port::port_native_source_available(source.clone())?;
    if !available.as_bool().unwrap_or(false) {
        return Ok("ERR:当前版本不包含此站源".to_string());
    }
    match operation.as_str() {
        "update" | "more" | "metadata" | "vipMetadata" | "check" | "checkCatalog" | "retrySave" => {
        }
        _ => return Ok("ERR:无效的站源操作".to_string()),
    }
    if operation == "vipMetadata" && source != "huangdou" {
        return Ok("ERR:当前站源不需要补齐 VIP 资料".to_string());
    }
    if !drama_id.is_empty() {
        let drama_available =
            portapi_build_rs::port::port_native_drama_available(drama_id.clone(), drama_source)?;
        if !drama_available.as_bool().unwrap_or(false)
            || split_provider_drama_id(&drama_id)
                .map(|(s, _)| s)
                .unwrap_or_default()
                != source
        {
            return Ok("ERR:当前版本不包含此站源".to_string());
        }
    }
    let retry_at = GoTime::parse_lenient(&retry_at_json);
    let now = GoTime::parse_lenient(&now_json);
    if now.before(&retry_at) {
        let seconds = std::cmp::max(1, trunc_add_point_nine_nine_nine(retry_at.sub_nanos(&now)));
        return Ok(format!("ERR:站源暂时暂停请求，请在 {seconds} 秒后重试"));
    }
    Ok("OK".to_string())
}

/// int(d.Seconds()+0.999)：Go int 截断（向零取整）。
fn trunc_add_point_nine_nine_nine(duration_nanos: i64) -> i64 {
    let seconds = duration_nanos as f64 / 1e9;
    (seconds + 0.999) as i64
}

/// PortSourceTaskFinish：runSourceTask 收尾分类。
/// 解码错误以 "ERR:"+msg 普通返回（生成 lib.rs 对 Err 会 panic）。
pub fn port_source_task_finish(
    record_json: String,
    kind: String,
    err_msg: String,
    now_json: String,
    backoff_until_json: String,
    persistence_needs_save: bool,
) -> Result<String, String> {
    match port_source_task_finish_inner(
        record_json,
        kind,
        err_msg,
        now_json,
        backoff_until_json,
        persistence_needs_save,
    ) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_source_task_finish_inner(
    record_json: String,
    kind: String,
    err_msg: String,
    now_json: String,
    backoff_until_json: String,
    persistence_needs_save: bool,
) -> Result<String, String> {
    let record_node = parse(record_json.as_bytes())?;
    let mut record = SourceRecord::from_node(&record_node, "nativeSourceRecord")?;
    let now = GoTime::parse_lenient(&now_json);
    // kind → 错误文案与分类标志（与包装层预置错误一一对应）。
    enum ErrKind {
        None,
        Canceled,
        Deadline,
        Persistence,
        PersistenceCanceled,
        PersistenceDeadline,
        Backoff,
        Other,
    }
    let err_kind = match kind.as_str() {
        "none" => ErrKind::None,
        "canceled" => ErrKind::Canceled,
        "deadline" => ErrKind::Deadline,
        "persistence" => ErrKind::Persistence,
        "persistence_canceled" => ErrKind::PersistenceCanceled,
        "persistence_deadline" => ErrKind::PersistenceDeadline,
        "backoff" => ErrKind::Backoff,
        _ => ErrKind::Other,
    };
    record.running = false;
    record.finished_at = now;
    record.stage = "已完成".to_string();
    let is_error = !matches!(err_kind, ErrKind::None);
    if is_error {
        // friendlyErrorText 的输入文案（与包装层错误值 Error() 一致）。
        let label_text = format!(
            "{err_msg}尚未保存，最新结果仅在本次运行中保留；请检查剩余空间和存储权限后重试保存"
        );
        let text = match err_kind {
            ErrKind::Canceled => friendly_error_text("context canceled"),
            ErrKind::Deadline => friendly_error_text("context deadline exceeded"),
            ErrKind::Persistence | ErrKind::PersistenceCanceled | ErrKind::PersistenceDeadline => {
                friendly_error_text(&label_text)
            }
            ErrKind::Backoff => friendly_error_text(&err_msg),
            ErrKind::Other => friendly_error_text(&err_msg),
            ErrKind::None => String::new(),
        };
        record.stage = "未完成".to_string();
        record.error = text;
        match err_kind {
            ErrKind::Persistence | ErrKind::PersistenceCanceled | ErrKind::PersistenceDeadline => {
                record.needs_save = persistence_needs_save;
                record.error = String::new();
                record.stage = "已保存，可继续更新".to_string();
                if record.needs_save {
                    record.stage = "等待保存".to_string();
                }
            }
            _ => {}
        }
        match err_kind {
            ErrKind::Canceled | ErrKind::PersistenceCanceled => {
                record.stage = "已停止".to_string();
                record.error = "已保留更新内容，可稍后继续".to_string();
            }
            _ => {}
        }
        match err_kind {
            ErrKind::Deadline | ErrKind::PersistenceDeadline => {
                record.error = "本次站源任务超时，已保留更新内容，可继续更新".to_string();
            }
            _ => {}
        }
        if let ErrKind::Backoff = err_kind {
            record.retry_at = GoTime::parse_lenient(&backoff_until_json);
        }
    }
    Ok(record.marshal())
}

/// PortSourcePendingMetadata：updateSource 补齐资料选择循环。
/// 解码错误以 "ERR:"+msg 普通返回（生成 lib.rs 对 Err 会 panic）。
pub fn port_source_pending_metadata(
    items_json: String,
    cursor: String,
    checked_json: String,
    retry_at_json: String,
    operation: String,
    source: String,
    now_json: String,
) -> Result<String, String> {
    match port_source_pending_metadata_inner(
        items_json,
        cursor,
        checked_json,
        retry_at_json,
        operation,
        source,
        now_json,
    ) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_source_pending_metadata_inner(
    items_json: String,
    cursor: String,
    checked_json: String,
    retry_at_json: String,
    operation: String,
    source: String,
    now_json: String,
) -> Result<String, String> {
    let items_node = parse(items_json.as_bytes())?;
    let items = decode_drama_slice_at(&items_node, "")?;
    let checked_node = parse(checked_json.as_bytes())?;
    let checked = decode_time_map(&checked_node, "")?;
    let retry_node = parse(retry_at_json.as_bytes())?;
    let retry_at = decode_time_map(&retry_node, "")?;
    let now = GoTime::parse_lenient(&now_json);
    let mut pending: Vec<NativeDrama> = Vec::new();
    let mut start = 0usize;
    for (index, drama) in items.iter().enumerate() {
        if drama.id == cursor {
            start = index + 1;
            break;
        }
    }
    for scanned in 0..items.len() {
        let drama = &items[(start + scanned) % items.len()];
        if pending.len() >= 8 {
            break;
        }
        if operation == "vipMetadata" && drama.vip.is_some() {
            continue;
        }
        if operation != "vipMetadata"
            && now.sub_nanos(&time_map_get(&checked, &drama.id)) < 24 * 3600 * 1_000_000_000
        {
            continue;
        }
        if now.before(&time_map_get(&retry_at, &drama.id)) {
            continue;
        }
        if operation == "metadata"
            || operation == "vipMetadata"
            || drama.episodes <= 0
            || drama.description.is_empty()
            || source == "huangdou" && drama.vip.is_none()
        {
            pending.push(drama.clone());
        }
    }
    // Go 的 pending 是 nil 切片：无入选项时 marshal 为 "null"。
    if pending.is_empty() {
        Ok("null".to_string())
    } else {
        Ok(marshal_drama_slice(&pending))
    }
}

/// PortSourceNextPage：loadMoreSourceCatalogPages 单步推进。
/// 无更多返回 "null"；越过接口上限返回 "ERR:"+文案；否则页码十进制字面量。
pub fn port_source_next_page(page: i64, has_more: bool, item_count: i64) -> Result<String, String> {
    port_source_next_page_inner(page, has_more, item_count)
}

fn port_source_next_page_inner(
    page: i64,
    has_more: bool,
    item_count: i64,
) -> Result<String, String> {
    if !has_more {
        return Ok("null".to_string());
    }
    let mut next = page + 1;
    if item_count == 0 {
        next = 1;
    }
    if next > 1000000 {
        return Ok("ERR:站源分页已达到接口范围，已保留目录位置".to_string());
    }
    Ok(format!("{next}"))
}
