//! Rust port of `core/provider_duanju.go` + `core/provider_duanju_dispatch.go` 纯函数集群：
//! 站源规格查询（SpecOf/DuanjuSource/ForHost 静态表）、分类校验、静态分类表、
//! 查询转义、媒体结构映射、搜索/分页能力查询。
//! 网络/Downloader 方法按范围跳过；PlainText/Absolute/SourceName/LooksLikeMedia
//! 已在 helpers/webmedia/drpy-source 迁过不重复。

#![forbid(unsafe_code)]

// 复用 merge crate 的机械生成别名表与 Unicode 简单映射表（数据与 Go 逐字一致）。
#[allow(dead_code)]
#[path = "../../portapi-merge-rs/src/alias_table.rs"]
mod alias_table;

#[allow(dead_code)]
#[path = "../../portapi-merge-rs/src/unicode_tables.rs"]
mod unicode_tables;

// 生成的规格/主机数据表放 tables/（与 lib.rs/wire.rs 同为机械生成物，不占手写端口行数）。
#[path = "../tables/spec_table.rs"]
mod spec_table;

use alias_table::ALIAS_INDEX;
use go_compat::json::{Kind, Node, go_quote, parse};
// Go 标准库语义（base64.StdEncoding / strings.EqualFold）走共享 crate，不再逐 crate 复制。
use portapi_go_std::{b64_decode_strict, base64_std, go_equal_fold};
use spec_table::{HOST_INDEX, SPECS, SUFFIX_HOSTS};
use unicode_tables::to_lower;

/// Go strings.TrimSpace。
fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go strings.ToLower：逐 rune 简单映射（机械生成表）。
fn go_to_lower(s: &str) -> String {
    s.chars().map(to_lower).collect()
}

/// Go: provider.Canonical —— 别名表命中返回 ID，否则 TrimSpace 原文。
fn provider_canonical(source: &str) -> String {
    let key = go_to_lower(go_trim(source));
    for (alias, id) in ALIAS_INDEX {
        if *alias == key {
            return id.to_string();
        }
    }
    go_trim(source).to_string()
}

/// Go: provider.SpecOf —— 规范名命中静态注册表返回规格。
fn spec_of(source: &str) -> Option<&'static spec_table::SpecRow> {
    let canonical = provider_canonical(source);
    SPECS.iter().find(|s| s.id == canonical)
}

/// Go: provider.DuanjuSource —— SpecOf 命中且 Family 为 duanju。
pub fn port_is_duanju_provider_source(source: String) -> Result<bool, String> {
    Ok(spec_of(&source).is_some_and(|s| s.family == "duanju"))
}

/// Go: provider.ForHost —— 精确主机表命中，否则按声明序匹配点后缀。
pub fn port_duanju_source_for_host(host: String) -> Result<String, String> {
    let host = go_to_lower(go_trim(&host));
    if host.is_empty() {
        return Ok(String::new());
    }
    for (h, id) in HOST_INDEX {
        if *h == host {
            return Ok(id.to_string());
        }
    }
    for (id, suffix) in SUFFIX_HOSTS {
        if host.ends_with(suffix) {
            return Ok(id.to_string());
        }
    }
    Ok(String::new())
}

/// Go: duanjuSourceSpecFor = provider.SpecOf；命中输出 Spec 全字段 JSON
/// （字段声明序，Headers 恒 null），未命中输出 "null"。
pub fn port_duanju_source_spec_for(source: String) -> Result<String, String> {
    let Some(spec) = spec_of(&source) else {
        return Ok("null".to_string());
    };
    // Go json.Marshal(Spec)：字段声明序，字符串经 HTML 转义。
    Ok(format!(
        "{{\"ID\":{},\"Name\":{},\"Base\":{},\"Kind\":{},\"Agent\":\"\",\"Referer\":\"\",\"Headers\":null,\"Category\":{},\"Family\":{},\"Searcher\":{},\"Paged\":{},\"Browser\":{}}}",
        go_quote(spec.id),
        go_quote(spec.name),
        go_quote(spec.base),
        go_quote(spec.kind),
        go_quote(spec.category),
        go_quote(spec.family),
        spec.searcher,
        spec.paged,
        spec.browser,
    ))
}

// ---------- 分类校验（validDuanjuCategory 逐字转写） ----------

/// huangdouModuleCategoryPattern：`^f\|[0-9]{1,10}\|[a-z:._-]{0,32}\|[a-z0-9:._-]{0,32}$` 手写扫描。
fn huangdou_module_category_pattern(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 2 || b[0] != b'f' || b[1] != b'|' {
        return false;
    }
    let mut i = 2usize;
    // [0-9]{1,10}
    let start = i;
    while i < b.len() && i - start < 10 && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == start || (i < b.len() && b[i].is_ascii_digit()) {
        return false;
    }
    if i >= b.len() || b[i] != b'|' {
        return false;
    }
    i += 1;
    // [a-z:._-]{0,32}
    let seg = |bytes: &[u8], i: &mut usize, extra_digit: bool| -> bool {
        let start = *i;
        while *i < bytes.len() && *i - start < 32 {
            let c = bytes[*i];
            let ok = c.is_ascii_lowercase()
                || matches!(c, b':' | b'.' | b'_' | b'-')
                || (extra_digit && c.is_ascii_digit());
            if !ok {
                break;
            }
            *i += 1;
        }
        true
    };
    seg(b, &mut i, false);
    if i >= b.len() || b[i] != b'|' {
        return false;
    }
    i += 1;
    seg(b, &mut i, true);
    i == b.len()
}

/// webProviderNumericID：`^[1-9][0-9]{0,17}$` 手写扫描。
fn web_provider_numeric_id(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 18 || b[0] == b'0' || !b[0].is_ascii_digit() {
        return false;
    }
    b.iter().all(|c| c.is_ascii_digit())
}

/// Go: validDuanjuCategory（moduleCatalog 注入 moduleDeclaresCapability 运行时结果）。
pub fn port_valid_duanju_category(
    source: String,
    category: String,
    module_catalog: bool,
) -> Result<bool, String> {
    if category.is_empty() {
        return Ok(true);
    }
    // 黄豆 JS 模块接管后用 f|... 复合分类 id，同 validNativeCategory 放行口径。
    if provider_canonical(&source) == "huangdou" && module_catalog {
        return Ok(category == "@new"
            || category == "@hot"
            || huangdou_module_category_pattern(&category));
    }
    if category.len() > 128 || category.contains(['|', '/', '\\', '\0', '\r', '\n']) {
        return Ok(false);
    }
    match provider_canonical(&source).as_str() {
        "heguo" | "xingguo" | "yaguo" | "maoguo" => {
            // strings.SplitN(category, "-", 2)[0]
            let head = match category.split_once('-') {
                Some((head, _)) => head,
                None => category.as_str(),
            };
            Ok(web_provider_numeric_id(head))
        }
        "fanguo" => Ok(true),
        _ => Ok(true),
    }
}

// ---------- 静态分类表 ----------

/// duanjuStaticCategories（provider_duanju.go 声明序）。
static STATIC_CATEGORIES: &[(&str, &[(&str, &str)])] = &[
    ("yaguo", &[("1", "剧场"), ("9", "榜单")]),
    ("maoguo", &[("0", "推荐")]),
    (
        "fanguo",
        &[
            ("都市", "都市"),
            ("甜宠", "甜宠"),
            ("逆袭", "逆袭"),
            ("战神", "战神"),
            ("古装", "古装"),
            ("穿越", "穿越"),
            ("萌宝", "萌宝"),
        ],
    ),
    (
        "xingguo",
        &[
            ("1287", "推荐一"),
            ("1288", "推荐二"),
            ("1289", "推荐三"),
            ("1290", "推荐四"),
            ("1291", "推荐五"),
        ],
    ),
    (
        "heguo",
        &[
            ("462", "甜宠"),
            ("1102", "古装仙侠"),
            ("1145", "现代言情"),
            ("1170", "青春"),
            ("585", "豪门恩怨"),
            ("417-464", "逆袭"),
            ("439-465", "重生"),
            ("1159", "系统"),
            ("1147", "总裁"),
            ("943", "职场商战"),
        ],
    ),
    ("huaguo", &[("27", "短剧")]),
];

/// Go: PortDuanjuStaticCategories —— Go json.Marshal(map)：键排序输出。
pub fn port_duanju_static_categories() -> Result<String, String> {
    // Go map 序列化按键字典序：fanguo < heguo < huaguo < maoguo < xingguo < yaguo。
    let mut keys: Vec<&str> = STATIC_CATEGORIES.iter().map(|(k, _)| *k).collect();
    keys.sort_unstable();
    let mut out = String::from("{");
    for (n, key) in keys.iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        out.push_str(&go_quote(key));
        out.push_str(":[");
        let items: &[(&str, &str)] = STATIC_CATEGORIES
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| *v)
            .unwrap_or(&[]);
        for (m, (id, name)) in items.iter().enumerate() {
            if m > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"ID\":{},\"Name\":{}}}",
                go_quote(id),
                go_quote(name)
            ));
        }
        out.push(']');
    }
    out.push('}');
    Ok(out)
}

/// Go: duanjuFirstCategory —— 静态表首项 ID，未命中空串。
pub fn port_duanju_first_category(source: String) -> Result<String, String> {
    let canonical = provider_canonical(&source);
    for (key, items) in STATIC_CATEGORIES {
        if *key == canonical {
            return Ok(items
                .first()
                .map(|(id, _)| id.to_string())
                .unwrap_or_default());
        }
    }
    Ok(String::new())
}

// ---------- 查询转义 ----------

/// Go: duanjuQueryEscape = url.QueryEscape(strings.TrimSpace(value))。
/// 空格 → '+'，字母数字与 -_.~ 保留，其余按 UTF-8 字节 %XX 大写。
pub fn port_duanju_query_escape(value: String) -> Result<String, String> {
    let trimmed = go_trim(&value);
    let mut out = String::with_capacity(trimmed.len());
    for &b in trimmed.as_bytes() {
        match b {
            b' ' => out.push('+'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    Ok(out)
}

// ---------- 媒体结构映射（providerMediaFromResolved） ----------

/// provider.Media 的解码视图（Go json.Unmarshal 语义）。
#[derive(Clone, Default)]
struct Media {
    url: String,
    referer: String,
    duration: i64,
    playlist: String,
    hls_key: Option<Vec<u8>>,
    cenc_key: Option<Vec<u8>>,
    quality: i64,
    variants: Option<Vec<Media>>,
}

/// []byte 字段解码：null → None（nil）、字符串 → base64 StdEncoding 严格解码、
/// 其他 → 类型错误（类型名 []uint8，base64 错误追加 `: illegal base64 data ...`；
/// 数字错型不带字面量——Go 实测 `number` 而非 `number 5`）。
fn decode_byte_slice(node: &Node, path: &str) -> Result<Option<Vec<u8>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::String => {
            let raw = node.str_val.as_bytes();
            // Go json 对 []byte 用 base64.StdEncoding；错误文案带 CorruptInputError 偏移。
            match b64_decode_strict(raw) {
                Ok(data) => Ok(Some(data)),
                Err(offset) => Err(format!(
                    "json: cannot unmarshal string into Go struct field {} of type []uint8: illegal base64 data at input byte {}",
                    path, offset
                )),
            }
        }
        _ => Err(gostruct_err_field(node, path, "[]uint8")),
    }
}

/// int/int64 字段解码：Go 只接受整数字面量（1.0 / 1e2 均报错，实测）；
/// 错误文案带原始字面量（`number 1.5` / `number 1e400`）。
fn decode_int_field(node: &Node, path: &str, typ: &str) -> Result<i64, String> {
    match node.kind {
        Kind::Null => Ok(0),
        Kind::Number => node
            .lit
            .parse::<i64>()
            .map_err(|_| gostruct_err_field_int(node, path, typ)),
        _ => Err(gostruct_err_field(node, path, typ)),
    }
}

fn decode_string_field(node: &Node, path: &str) -> Result<String, String> {
    match node.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(node.str_val.clone()),
        _ => Err(gostruct_err_field(node, path, "string")),
    }
}

/// UnmarshalTypeError 的 value 部分：数字带原始字面量（int 转换失败路径）。
fn type_value_lit(node: &Node) -> String {
    match node.kind {
        Kind::Number => format!("number {}", node.lit),
        _ => node.kind.name().to_string(),
    }
}

/// 字段类型错误：`json: cannot unmarshal X into Go struct field <path> of type <typ>`。
/// 数字错型（string/[]byte/切片/结构体目标）不带字面量（Go 实测）。
fn gostruct_err_field(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go struct field {path} of type {typ}",
        node.kind.name()
    )
}

/// int 字段转换失败的错误：数字带原始字面量。
fn gostruct_err_field_int(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go struct field {path} of type {typ}",
        type_value_lit(node)
    )
}

/// 元素类型错误：无 "Go struct field" 前缀；数字不带字面量（Go 实测）。
fn gostruct_err_elem(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into {path} of type {typ}",
        node.kind.name()
    )
}

// strings.EqualFold 用共享 crate portapi-go-std（dongpiandi 同款语义）。

/// Media 字段名表（Go 字段名，无 JSON tag）。
const MEDIA_FIELDS: [&str; 8] = [
    "URL", "Referer", "Duration", "Playlist", "HLSKey", "CENCKey", "Quality", "Variants",
];

/// Go: provider.Media 的 json.Unmarshal（save-and-continue：首错保存继续解码）。
/// path 为已累计的字段路径（根为 "Media"）。
fn decode_media(node: &Node, path: &str) -> Result<Media, String> {
    let mut media = Media::default();
    let mut first_err: Option<String> = None;
    match node.kind {
        Kind::Null => Ok(media),
        Kind::Object => {
            for (key, value) in &node.obj {
                // 键匹配大小写折叠（Go 字段名无 tag，按字段名 EqualFold 匹配）。
                let Some(field) = MEDIA_FIELDS.iter().position(|f| go_equal_fold(f, key)) else {
                    continue;
                };
                let field_path = format!("{path}.{key}");
                let result = match field {
                    0 => decode_string_field(value, &field_path).map(|v| media.url = v),
                    1 => decode_string_field(value, &field_path).map(|v| media.referer = v),
                    2 => decode_int_field(value, &field_path, "time.Duration")
                        .map(|v| media.duration = v),
                    3 => decode_string_field(value, &field_path).map(|v| media.playlist = v),
                    4 => decode_byte_slice(value, &field_path).map(|v| media.hls_key = v),
                    5 => decode_byte_slice(value, &field_path).map(|v| media.cenc_key = v),
                    6 => decode_int_field(value, &field_path, "int").map(|v| media.quality = v),
                    7 => decode_variants(value, &field_path).map(|v| media.variants = v),
                    _ => unreachable!(),
                };
                if let Err(err) = result {
                    // Go：首错保存继续解码后续键。
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
            match first_err {
                Some(err) => Err(err),
                None => Ok(media),
            }
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go value of type provider.Media",
            node.kind.name()
        )),
    }
}

/// []Media 解码：null → None（nil）、空数组同样保持 nil（Go 1.27 解码器实测
/// `"Variants":[]` 输出 null）、数组逐元素解码（元素非对象报元素错误）、
/// 其他 → 字段错误（类型 []provider.Media）。
fn decode_variants(node: &Node, path: &str) -> Result<Option<Vec<Media>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Array => {
            if node.arr.is_empty() {
                return Ok(None);
            }
            let mut items = Vec::with_capacity(node.arr.len());
            for (i, elem) in node.arr.iter().enumerate() {
                match elem.kind {
                    Kind::Object | Kind::Null => {
                        items.push(decode_media(elem, &format!("{path}.{i}"))?);
                    }
                    _ => {
                        return Err(gostruct_err_elem(
                            elem,
                            &format!("{path}.{i}"),
                            "provider.Media",
                        ));
                    }
                }
            }
            Ok(Some(items))
        }
        _ => Err(gostruct_err_field(node, path, "[]provider.Media")),
    }
}

/// Go json.Marshal(providerMedia)：字段声明序（credentials 未导出不序列化），
/// HTML 转义，[]byte base64（nil → null、空 → ""），Variants nil → null。
fn marshal_media(m: &Media) -> String {
    let hls = match &m.hls_key {
        Some(data) => format!("\"{}\"", base64_std(data)),
        None => "null".to_string(),
    };
    let cenc = match &m.cenc_key {
        Some(data) => format!("\"{}\"", base64_std(data)),
        None => "null".to_string(),
    };
    let variants = match &m.variants {
        Some(items) => {
            let inner: Vec<String> = items.iter().map(marshal_media).collect();
            format!("[{}]", inner.join(","))
        }
        None => "null".to_string(),
    };
    format!(
        "{{\"URL\":{},\"Label\":\"\",\"Referer\":{},\"Duration\":{},\"Playlist\":{},\"HLSKey\":{},\"CENCKey\":{},\"Quality\":{},\"Variants\":{},\"Official\":false}}",
        go_quote(&m.url),
        go_quote(&m.referer),
        m.duration,
        go_quote(&m.playlist),
        hls,
        cenc,
        m.quality,
        variants,
    )
}

/// Go: providerMediaFromResolved —— 独立包 Media 映射回 core 内部结构
/// （Label/Official 恒零值，Variants 递归）。包装层把解码错误统一转
/// "ERR:"+err 普通返回（非 panic，第 36/37 单元同款）。
pub fn port_provider_media_from_resolved(media_json: String) -> Result<String, String> {
    let parsed = match parse(media_json.as_bytes()) {
        Ok(node) => node,
        Err(err) => return Ok(format!("ERR:{err}")),
    };
    let media = match decode_media(&parsed, "Media") {
        Ok(media) => media,
        Err(err) => return Ok(format!("ERR:{err}")),
    };
    Ok(marshal_media(&media))
}

// ---------- 能力查询 ----------

/// Go: duanjuSupportsSearch —— SpecOf 命中且 spec.Searcher。
pub fn port_duanju_supports_search(source: String) -> Result<bool, String> {
    Ok(spec_of(&source).is_some_and(|s| s.searcher))
}

/// Go: duanjuSupportsPaging —— SpecOf 命中且 spec.Paged。
pub fn port_duanju_supports_paging(source: String) -> Result<bool, String> {
    Ok(spec_of(&source).is_some_and(|s| s.paged))
}

// ---------- base64：Go StdEncoding 严格语义见共享 crate portapi-go-std ----------
