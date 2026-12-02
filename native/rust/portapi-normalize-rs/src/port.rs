//! Rust port of `core/app_runtime.go` 归一集群第二批：
//! nativeNormalize（榜单条目归一）与 nativeDramaCategory（分类归一）。
//!
//! 桥接口径：两个导出均以 Drama JSON 串入参。Go 包装用普通 Unmarshal 解码
//! Drama（触发 Drama.UnmarshalJSON 的 actors 兼容逻辑，对齐层在共享 crate
//! go-compat::gostruct::decode_drama，aux 匿名结构体错误路径以「.」开头）；
//! 解码错误以 "ERR:"+msg 普通返回（非 Rust error）。出参为 nativeDrama 的
//! json.Marshal 结果（字段声明序 + omitempty；VIP 为 nil 指针 → "vip":null；
//! float64 非有限值（Inf/NaN）marshal 报错 → "ERR:json: unsupported value: …"）。
//! 依赖：SanitizeText（portapi-models-rs）、providerReleaseDate
//! （portapi-sort-rs）、nativeText / flexDurationSeconds（自 runtime crate
//! 复制，保持 crate 自包含）、源别名表（provider/specs.go 静态 sourceEntries，
//! 录制时 Go 进程无 JS 模块注册，静态表即全集）。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Drama, decode_drama};
use go_compat::json::{Kind, Node, go_float_json, go_quote, parse};
use go_compat::stdlib::{go_f64_to_i64, go_parse_f64, url_parse};
use serde_json::{Value, json};

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

// ---------- 源别名表（provider/specs.go sourceEntries，43 条 150 别名） ----------

/// aliasIndex：键 = ToLower(TrimSpace(alias))，值 = 规范源 ID。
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

// ---------- 复制自 portapi-runtime-rs 的私有函数 ----------

/// nativeText（provider.NativeText）：string → TrimSpace；map 按
/// url/src/cover/image/pic 键递归；数组递归；数字经 float64 截断为 int
/// （Go int(f) 溢出回绕，go_f64_to_i64）；其余 → ""。None = Go nil any。
fn native_text_opt(node: Option<&Node>) -> String {
    match node {
        Some(n) => native_text(n),
        None => String::new(),
    }
}

fn native_text(node: &Node) -> String {
    match node.kind {
        Kind::String => go_trim(&node.str_val).to_string(),
        Kind::Object => {
            // Go map 解码重复键后者覆盖：倒序找最后一个
            for key in ["url", "src", "cover", "image", "pic"] {
                if let Some((_, v)) = node.obj.iter().rev().find(|(k, _)| k == key) {
                    let text = native_text(v);
                    if !text.is_empty() {
                        return text;
                    }
                }
            }
            String::new()
        }
        Kind::Array => {
            for entry in &node.arr {
                let text = native_text(entry);
                if !text.is_empty() {
                    return text;
                }
            }
            String::new()
        }
        // Go: float64 → strconv.Itoa(int(v))，int 截断回绕
        Kind::Number => go_f64_to_i64(node.num).to_string(),
        _ => String::new(),
    }
}

/// flexDurationSeconds：数字=秒；字符串支持 "1:05:30"/"45:12" 冒号分级与
/// 纯数字秒；无效返回 0。
fn flex_duration_seconds(node: &Node) -> f64 {
    match node.kind {
        // json.Number.Float64() = ParseFloat(字面量)：溢出报错 → 落到末尾返回 0
        Kind::Number => go_parse_f64(&node.lit).unwrap_or(0.0),
        Kind::String => {
            let text = go_trim(&node.str_val);
            if text.is_empty() {
                return 0.0;
            }
            if let Ok(n) = go_parse_f64(text) {
                return n;
            }
            // 冒号分级：段数 2–3，每段 TrimSpace 后 ParseFloat 且非负
            let parts: Vec<&str> = text.split(':').collect();
            if parts.len() < 2 || parts.len() > 3 {
                return 0.0;
            }
            let mut total = 0.0f64;
            for part in parts {
                let n = match go_parse_f64(go_trim(part)) {
                    Ok(n) => n,
                    Err(_) => return 0.0,
                };
                if n < 0.0 {
                    return 0.0;
                }
                total = total * 60.0 + n;
            }
            total
        }
        // null/bool/嵌套结构 → 0
        _ => 0.0,
    }
}

// ---------- 依赖的本地工具 ----------

/// Go strconv.Atoi（ParseInt base10 / 64 位）：语法错 → 0（调用点丢弃
/// err）；范围溢出 → 饱和值（Go ErrRange 返回 MaxInt64/MinInt64，调用点
/// 的上限校验必然淘汰，与 0 等价但保持忠实）。
fn go_atoi(s: &str) -> i64 {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let neg = match bytes.first() {
        Some(b'+') => {
            i = 1;
            false
        }
        Some(b'-') => {
            i = 1;
            true
        }
        _ => false,
    };
    if i >= bytes.len() {
        return 0; // 空串或只有符号 → 语法错 → 0
    }
    let mut acc: i64 = 0;
    for &b in &bytes[i..] {
        if !b.is_ascii_digit() {
            return 0;
        }
        let d = (b - b'0') as i64;
        match acc.checked_mul(10).and_then(|x| {
            if neg {
                x.checked_sub(d)
            } else {
                x.checked_add(d)
            }
        }) {
            Some(v) => acc = v,
            None => return if neg { i64::MIN } else { i64::MAX },
        }
    }
    acc
}

/// Go splitHostPort（net/url Hostname() 语义）：末段为合法可选端口则剥离；
/// IPv6 去 []。
fn url_hostname(host: &[u8]) -> String {
    let host = std::str::from_utf8(host).unwrap_or("");
    let mut h = host;
    if let Some(colon) = host.rfind(':')
        && valid_optional_port(&host[colon..])
    {
        h = &host[..colon];
    }
    if h.starts_with('[') && h.ends_with(']') {
        h = &h[1..h.len() - 1];
    }
    h.to_string()
}

/// Go validOptionalPort：":" + 纯数字（空数字段也算合法）。
fn valid_optional_port(port: &str) -> bool {
    if port.is_empty() || !port.starts_with(':') {
        return false;
    }
    port[1..].bytes().all(|b| b.is_ascii_digit())
}

/// Go provider.HTTPMediaURL：url.Parse(TrimSpace) 成功且 scheme 为
/// http/https 且 Hostname() 非空且 User 为 nil（URL 带 user:pass@ 则 false）。
fn is_provider_http_media_url(raw: &str) -> bool {
    match url_parse(go_trim(raw)) {
        Ok(u) => {
            (u.scheme == "http" || u.scheme == "https")
                && !url_hostname(&u.host).is_empty()
                && u.user.is_none()
        }
        Err(()) => false,
    }
}

/// Go firstNonEmpty（core/source_constants.go 版本）：非空即返回，
/// 不 TrimSpace。
fn first_non_empty(values: &[&str]) -> String {
    for v in values {
        if !v.is_empty() {
            return (*v).to_string();
        }
    }
    String::new()
}

/// Go provider.SanitizeText（委托 portapi-models-rs，纯字符串入参）。
fn sanitize_text(s: &str) -> String {
    portapi_models_rs::port::port_sanitize_text(s.to_string()).unwrap_or_default()
}

/// Go providerReleaseDate（委托 portapi-sort-rs，纯字符串入参）。
fn provider_release_date(value: &str) -> String {
    portapi_sort_rs::port::port_provider_release_date(value.to_string()).unwrap_or_default()
}

/// Go Drama.DisplayTitle：title → name → "短剧"（TrimSpace 判断）。
fn display_title(d: &Drama) -> String {
    if !go_trim(&d.title).is_empty() {
        return d.title.clone();
    }
    if !go_trim(&d.name).is_empty() {
        return d.name.clone();
    }
    "短剧".to_string()
}

// ---------- nativeDramaCategory ----------

/// nativeDramaCategory：分类字段链非空即返回；否则 ChannelName 命中词表
/// 返回 ChannelName；否则 ""。
fn native_drama_category(d: &Drama) -> String {
    let category = first_non_empty(&[
        &d.category_name,
        &d.category_name_snake,
        &d.type_name,
        &d.type_name_snake,
        &d.sort_name,
        &d.sort_name_snake,
        &d.category,
    ]);
    if !category.is_empty() {
        return category;
    }
    match d.channel_name.as_str() {
        "真人剧" | "短剧" | "漫剧" | "AI 剧" | "AI剧" | "AI 短剧" | "AI 漫剧" | "AI 换脸"
        | "AI 魔改" => d.channel_name.clone(),
        _ => String::new(),
    }
}

// ---------- nativeNormalize ----------

/// nativeNormalize 本体：返回 nativeDrama 的 Go json.Marshal 结果；
/// marshal 阶段 float64 非有限值报 Go 错误（"json: unsupported value: …"）。
fn native_normalize(d: &Drama) -> Result<String, String> {
    // cover 候选链 12 字段：逐个 nativeText，"//" 前缀补 https:，
    // 命中媒体 URL 即采纳。
    let cover_fields = [
        &d.cover,
        &d.cover_url,
        &d.cover_url_snake,
        &d.image,
        &d.image_url,
        &d.image_url_snake,
        &d.img,
        &d.pic,
        &d.picture,
        &d.poster,
        &d.thumb,
        &d.thumbnail,
    ];
    let mut cover = String::new();
    for field in cover_fields {
        let mut candidate = native_text_opt(field.as_ref());
        if candidate.starts_with("//") {
            candidate = format!("https:{candidate}");
        }
        if is_provider_http_media_url(&candidate) {
            cover = candidate;
            break;
        }
    }
    // 正规集数 5 字段直接信任；上限 100000 防脏大值溢出。
    let mut episodes: i64 = 0;
    for field in [
        &d.total_episode,
        &d.total_episode_snake,
        &d.episode_count,
        &d.episode_count_snake,
        &d.episodes,
    ] {
        let count = go_atoi(&native_text_opt(field.as_ref()));
        if count > episodes && count <= 100000 {
            episodes = count;
        }
    }
    // 弱证据 3 字段（ChapterCount/Total 等）：正规字段全空时兜底且上限 999。
    if episodes == 0 {
        for field in [&d.chapter_count, &d.chapter_count_snake, &d.total] {
            let count = go_atoi(&native_text_opt(field.as_ref()));
            if count > episodes && count <= 999 {
                episodes = count;
            }
        }
    }
    // ID 反解失败且 Source 非空：榜单专用源（豆瓣）直接采信 Source/SourceID；
    // SourceID 空则从 ID 剥前缀。
    let (source, source_id) = match split_provider_drama_id(&d.id) {
        Some(pair) => pair,
        None => {
            if !d.source.is_empty() {
                let mut source_id = d.source_id.clone();
                if source_id.is_empty() {
                    let prefix = format!("{}:", d.source);
                    source_id = d.id.strip_prefix(&prefix).unwrap_or(&d.id).to_string();
                }
                (d.source.clone(), source_id)
            } else {
                (String::new(), String::new())
            }
        }
    };
    // 简介/标题/标签/演员/分类/ReleaseStatus 统一清洗。
    let description = sanitize_text(&first_non_empty(&[&d.desc, &d.intro]));
    let title = sanitize_text(&display_title(d));
    let tags: Vec<String> = d
        .tags
        .as_ref()
        .map(|list| list.iter().map(|t| sanitize_text(t)).collect())
        .unwrap_or_default();
    let actors: Vec<String> = d
        .actors
        .as_ref()
        .map(|list| list.iter().map(|a| sanitize_text(a)).collect())
        .unwrap_or_default();
    let category = sanitize_text(&native_drama_category(d));
    let online_date = provider_release_date(&d.online_date);
    let duration = d
        .duration
        .as_ref()
        .map(flex_duration_seconds)
        .unwrap_or(0.0);

    marshal_native_drama(
        &d.id,
        &source,
        &source_id,
        &title,
        &description,
        &cover,
        &category,
        episodes,
        d.vip,
        &d.heat,
        &d.views,
        &online_date,
        &d.area,
        &d.year,
        duration,
        &d.score,
        &tags,
        &actors,
        &sanitize_text(&d.release_status),
        &d.content_kind,
    )
}

/// Go json.Marshal(nativeDrama)：字段声明序 + omitempty；VIP 为 nil 指针
/// → "vip":null；float64 非有限值报 "json: unsupported value: …"。
#[allow(clippy::too_many_arguments)]
fn marshal_native_drama(
    id: &str,
    source: &str,
    source_id: &str,
    title: &str,
    description: &str,
    cover: &str,
    category: &str,
    episodes: i64,
    vip: Option<bool>,
    heat: &str,
    views: &str,
    online_date: &str,
    area: &str,
    year: &str,
    duration: f64,
    score: &str,
    tags: &[String],
    actors: &[String],
    release_status: &str,
    content_kind: &str,
) -> Result<String, String> {
    let mut parts = vec![
        "\"metadataSchema\":2".to_string(),
        format!("\"id\":{}", go_quote(id)),
        format!("\"source\":{}", go_quote(source)),
        format!("\"sourceId\":{}", go_quote(source_id)),
        format!("\"title\":{}", go_quote(title)),
        format!("\"description\":{}", go_quote(description)),
        format!("\"cover\":{}", go_quote(cover)),
        format!("\"episodes\":{episodes}"),
        format!("\"category\":{}", go_quote(category)),
    ];
    match vip {
        None => parts.push("\"vip\":null".to_string()),
        Some(v) => parts.push(format!("\"vip\":{v}")),
    }
    for (name, val) in [
        ("heat", heat),
        ("views", views),
        ("onlineDate", online_date),
        ("area", area),
        ("year", year),
    ] {
        if !val.is_empty() {
            parts.push(format!("\"{name}\":{}", go_quote(val)));
        }
    }
    // Duration omitempty：0 省略；非有限值 Go marshal 报错。
    if duration != 0.0 {
        let rendered = go_float_json(duration).ok_or_else(|| {
            format!(
                "json: unsupported value: {}",
                if duration.is_nan() {
                    "NaN"
                } else if duration > 0.0 {
                    "+Inf"
                } else {
                    "-Inf"
                }
            )
        })?;
        parts.push(format!("\"duration\":{rendered}"));
    }
    if !score.is_empty() {
        parts.push(format!("\"score\":{}", go_quote(score)));
    }
    if !tags.is_empty() {
        let items: Vec<String> = tags.iter().map(|t| go_quote(t)).collect();
        parts.push(format!("\"tags\":[{}]", items.join(",")));
    }
    if !actors.is_empty() {
        let items: Vec<String> = actors.iter().map(|a| go_quote(a)).collect();
        parts.push(format!("\"actors\":[{}]", items.join(",")));
    }
    if !release_status.is_empty() {
        parts.push(format!("\"releaseStatus\":{}", go_quote(release_status)));
    }
    if !content_kind.is_empty() {
        parts.push(format!("\"contentKind\":{}", go_quote(content_kind)));
    }
    Ok(format!("{{{}}}", parts.join(",")))
}

// ---------- 端口函数 ----------

/// PortNativeNormalize：Drama JSON → nativeDrama JSON；解码错误以
/// "ERR:"+msg 普通返回（与 Go 包装一致）。
pub fn port_native_normalize(drama_json: String) -> Result<Value, String> {
    let node = match parse(drama_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(json!(format!("ERR:{e}"))),
    };
    let (d, err) = decode_drama(&node, "");
    if let Some(e) = err {
        return Ok(json!(format!("ERR:{e}")));
    }
    match native_normalize(&d) {
        Ok(out) => Ok(json!(out)),
        Err(e) => Ok(json!(format!("ERR:{e}"))),
    }
}

/// PortNativeDramaCategory：Drama JSON → 分类字符串；解码错误以
/// "ERR:"+msg 普通返回。
pub fn port_native_drama_category(drama_json: String) -> Result<Value, String> {
    let node = match parse(drama_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(json!(format!("ERR:{e}"))),
    };
    let (d, err) = decode_drama(&node, "");
    if let Some(e) = err {
        return Ok(json!(format!("ERR:{e}")));
    }
    Ok(json!(native_drama_category(&d)))
}
