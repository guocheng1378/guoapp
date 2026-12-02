//! Port of `core/app_playback_routes.go` 线路选择纯函数集群：
//! 线路去重排序与清晰度过滤（PortNativePlaybackChoices）、线路显示名
//! （PortNativeRouteLabels）、官方线标记（PortNativeRouteOfficial）。
//!
//! 桥接口径：媒体以 JSON 串入参出参，按 Go 1.27 encoding/json 结构体解码
//! 语义移植（save-and-continue 首错短路、字段路径用原始 JSON 键、int 字段
//! 只收整数字面量、[]byte 走 base64.StdEncoding 严格解码）；解码错误以
//! "ERR:"+msg 普通返回。choice 的 danmaku/skip/task/index 等字段由调用方
//! 持有，不进对拍面。

#![forbid(unsafe_code)]

use go_compat::gostruct::{err_field, err_top};
use go_compat::json::{Kind, Node, go_quote, parse};
use portapi_go_std::{b64_decode_strict, base64_std, go_equal_fold};

// ---------- 复制自 portapi-normalize-rs 的 URL 判定（私有副本先例） ----------

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go validOptionalPort：":" + 纯数字（空数字段也算合法）。
fn valid_optional_port(port: &str) -> bool {
    if port.is_empty() || !port.starts_with(':') {
        return false;
    }
    port[1..].bytes().all(|b| b.is_ascii_digit())
}

/// Go url.Hostname()：剥最后一个合法可选端口与 IPv6 方括号。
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

/// Go provider.HTTPMediaURL：url.Parse(TrimSpace) 成功且 scheme 为
/// http/https 且 Hostname() 非空且 User 为 nil（URL 带 user:pass@ 则 false）。
fn is_provider_http_media_url(raw: &str) -> bool {
    match go_compat::stdlib::url_parse(go_trim(raw)) {
        Ok(u) => {
            (u.scheme == "http" || u.scheme == "https")
                && !url_hostname(&u.host).is_empty()
                && u.user.is_none()
        }
        Err(()) => false,
    }
}

// ---------- core.providerMedia 解码/序列化（Go json.Unmarshal 语义） ----------

/// core.providerMedia 的解码视图（credentials 未导出，JSON 不可设，恒 None）。
#[derive(Clone, Default)]
struct ProviderMedia {
    url: String,
    label: String,
    referer: String,
    duration: i64,
    playlist: String,
    hls_key: Option<Vec<u8>>,
    cenc_key: Option<Vec<u8>>,
    quality: i64,
    variants: Option<Vec<ProviderMedia>>,
    official: bool,
}

/// string 字段解码：null → 零值；string → 原值；其他 → 类型错误（无字面量）。
fn decode_string_field(node: &Node, path: &str) -> Result<String, String> {
    match node.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(node.str_val.clone()),
        _ => Err(err_field(node, path, "string")),
    }
}

/// []byte 字段解码：null → None（nil）、字符串 → base64 StdEncoding 严格解码、
/// 其他 → 类型错误（类型名 []uint8，base64 错误追加 `: illegal base64 data ...`；
/// 数字错型不带字面量——Go 实测 `number` 而非 `number 5`）。
fn decode_byte_slice(node: &Node, path: &str) -> Result<Option<Vec<u8>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::String => {
            let raw = node.str_val.as_bytes();
            match b64_decode_strict(raw) {
                Ok(data) => Ok(Some(data)),
                Err(offset) => Err(format!(
                    "json: cannot unmarshal string into Go struct field {path} of type []uint8: illegal base64 data at input byte {offset}"
                )),
            }
        }
        _ => Err(err_field(node, path, "[]uint8")),
    }
}

/// UnmarshalTypeError 的 value 部分：数字带原始字面量（int 转换失败路径）。
fn type_value_lit(node: &Node) -> String {
    match node.kind {
        Kind::Number => format!("number {}", node.lit),
        _ => node.kind.name().to_string(),
    }
}

/// int 字段转换失败的错误：数字带原始字面量。
fn err_field_int(node: &Node, path: &str, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go struct field {path} of type {typ}",
        type_value_lit(node)
    )
}

/// int/int64 字段解码：Go 只接受整数字面量（1.0 / 1e2 均报错，实测）。
fn decode_int_field(node: &Node, path: &str, typ: &str) -> Result<i64, String> {
    match node.kind {
        Kind::Null => Ok(0),
        Kind::Number => node
            .lit
            .parse::<i64>()
            .map_err(|_| err_field_int(node, path, typ)),
        _ => Err(err_field(node, path, typ)),
    }
}

/// bool 字段解码：null → false；bool → 原值；其他 → 类型错误（无字面量）。
fn decode_bool_field(node: &Node, path: &str) -> Result<bool, String> {
    match node.kind {
        Kind::Null => Ok(false),
        Kind::Bool => Ok(node.bool_val),
        _ => Err(err_field(node, path, "bool")),
    }
}

/// 字段名表（Go 字段名，无 JSON tag；credentials 未导出不参与匹配）。
const MEDIA_FIELDS: [&str; 10] = [
    "URL", "Label", "Referer", "Duration", "Playlist", "HLSKey", "CENCKey", "Quality", "Variants",
    "Official",
];

/// Go: core.providerMedia 的 json.Unmarshal（save-and-continue：首错保存继续
/// 解码）。path 为已累计的字段路径（根为 "providerMedia"）。
fn decode_media(node: &Node, path: &str) -> Result<ProviderMedia, String> {
    let mut media = ProviderMedia::default();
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
                    1 => decode_string_field(value, &field_path).map(|v| media.label = v),
                    2 => decode_string_field(value, &field_path).map(|v| media.referer = v),
                    3 => decode_int_field(value, &field_path, "time.Duration")
                        .map(|v| media.duration = v),
                    4 => decode_string_field(value, &field_path).map(|v| media.playlist = v),
                    5 => decode_byte_slice(value, &field_path).map(|v| media.hls_key = v),
                    6 => decode_byte_slice(value, &field_path).map(|v| media.cenc_key = v),
                    7 => decode_int_field(value, &field_path, "int").map(|v| media.quality = v),
                    8 => decode_variants(value, &field_path).map(|v| media.variants = v),
                    9 => decode_bool_field(value, &field_path).map(|v| media.official = v),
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
        _ => Err(err_top(node, "core.providerMedia")),
    }
}

/// []providerMedia 解码：null → None（nil）、空数组同样保持 nil（Go 1.27
/// 解码器实测 `"Variants":[]` 输出 null）、数组逐元素解码（元素非对象报元素
/// 错误）、其他 → 字段错误（类型 []core.providerMedia）。
fn decode_variants(node: &Node, path: &str) -> Result<Option<Vec<ProviderMedia>>, String> {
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
                        return Err(format!(
                            "json: cannot unmarshal {} into {path}.{i} of type core.providerMedia",
                            elem.kind.name()
                        ));
                    }
                }
            }
            Ok(Some(items))
        }
        _ => Err(err_field(node, path, "[]core.providerMedia")),
    }
}

/// Go json.Marshal(core.providerMedia)：字段声明序（credentials 未导出不出
/// 现在 JSON），HTML 转义，[]byte base64（nil → null、空 → ""），Variants
/// nil → null。
fn marshal_media(m: &ProviderMedia) -> String {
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
        "{{\"URL\":{},\"Label\":{},\"Referer\":{},\"Duration\":{},\"Playlist\":{},\"HLSKey\":{},\"CENCKey\":{},\"Quality\":{},\"Variants\":{},\"Official\":{}}}",
        go_quote(&m.url),
        go_quote(&m.label),
        go_quote(&m.referer),
        m.duration,
        go_quote(&m.playlist),
        hls,
        cenc,
        m.quality,
        variants,
        m.official,
    )
}

// ---------- 端口函数 ----------

/// PortNativePlaybackChoices：nativePlaybackChoices 的线路去重排序与清晰度
/// 过滤。返回 {"media":[...],"qualities":[...]}；解码错误以 "ERR:"+msg 普通返回
/// （生成 lib.rs 对 Err 会 panic）。
pub fn port_native_playback_choices(media_json: String, quality: i64) -> Result<String, String> {
    match port_native_playback_choices_inner(media_json, quality) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_native_playback_choices_inner(media_json: String, quality: i64) -> Result<String, String> {
    let node = parse(media_json.as_bytes())?;
    let media = decode_media(&node, "providerMedia")?;
    // Go: append([]providerMedia{media}, media.Variants...)——首元素为自身副本。
    let mut options = vec![media.clone()];
    if let Some(variants) = &media.variants {
        options.extend(variants.iter().cloned());
    }
    let mut seen: Vec<String> = Vec::new();
    let mut quality_set: Vec<i64> = Vec::new();
    let mut out: Vec<ProviderMedia> = Vec::new();
    for mut option in options {
        if !is_provider_http_media_url(&option.url) {
            continue;
        }
        let identity = format!(
            "{}\u{0}{}\u{0}{}\u{0}{}",
            option.url,
            option.referer,
            option
                .cenc_key
                .as_ref()
                .map(|d| base64_hex(d))
                .unwrap_or_default(),
            option
                .hls_key
                .as_ref()
                .map(|d| base64_hex(d))
                .unwrap_or_default(),
        );
        if seen.contains(&identity) {
            continue;
        }
        seen.push(identity);
        option.variants = None;
        if option.quality > 0 && !quality_set.contains(&option.quality) {
            quality_set.push(option.quality);
        }
        out.push(option);
    }
    // 官方线恒排前面，同组内按清晰度降序（SliceStable → sort_by 稳定）。
    out.sort_by(|a, b| match (a.official, b.official) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => b.quality.cmp(&a.quality),
    });
    // Go sort.Sort(sort.Reverse(sort.IntSlice(...)))：清晰度降序。
    quality_set.sort_unstable_by(|a, b| b.cmp(a));
    // quality > 0 且命中清晰度集合时只保留该档位。
    if quality > 0 && quality_set.contains(&quality) {
        out.retain(|option| option.quality == quality);
    }
    let media_json_items: Vec<String> = out.iter().map(marshal_media).collect();
    let qualities: Vec<String> = quality_set.iter().map(|q| q.to_string()).collect();
    // Go 的 choice.media 是 nil 切片：无入选项时 marshal 为 "null"（qualities
    // 预置 []int{} 恒非 nil，输出 []）。
    let media_body = if media_json_items.is_empty() {
        "null".to_string()
    } else {
        format!("[{}]", media_json_items.join(","))
    };
    Ok(format!(
        "{{\"media\":{},\"qualities\":[{}]}}",
        media_body,
        qualities.join(",")
    ))
}

/// Go hex.EncodeToString（小写）。
fn base64_hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// PortNativeRouteLabels：nativeRouteLabels 的显示名提取。少于 2 条返回
/// "null"；解码错误以 "ERR:"+msg 普通返回。
pub fn port_native_route_labels(media_json: String) -> Result<String, String> {
    match port_native_route_labels_inner(media_json) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_native_route_labels_inner(media_json: String) -> Result<String, String> {
    let media = decode_media_slice(&media_json)?;
    if media.len() < 2 {
        return Ok("null".to_string());
    }
    let labels: Vec<String> = media
        .iter()
        .map(|option| go_quote(option.label.trim()))
        .collect();
    Ok(format!("[{}]", labels.join(",")))
}

/// PortNativeRouteOfficial：nativeRouteOfficial 的官方线标记。少于 2 条或
/// 无任何官方票据返回 "null"；解码错误以 "ERR:"+msg 普通返回。
pub fn port_native_route_official(media_json: String) -> Result<String, String> {
    match port_native_route_official_inner(media_json) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

fn port_native_route_official_inner(media_json: String) -> Result<String, String> {
    let media = decode_media_slice(&media_json)?;
    if media.len() < 2 {
        return Ok("null".to_string());
    }
    let mut flags: Vec<bool> = Vec::with_capacity(media.len());
    let mut any = false;
    for option in &media {
        if option.official {
            flags.push(true);
            any = true;
        } else {
            flags.push(false);
        }
    }
    if !any {
        return Ok("null".to_string());
    }
    let items: Vec<String> = flags.iter().map(|f| f.to_string()).collect();
    Ok(format!("[{}]", items.join(",")))
}

/// []core.providerMedia 顶层解码：null → nil（空表）、数组逐元素、其他报
/// 顶层错误（类型 []core.providerMedia）。
fn decode_media_slice(media_json: &str) -> Result<Vec<ProviderMedia>, String> {
    let node = parse(media_json.as_bytes())?;
    match node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => {
            let mut items = Vec::with_capacity(node.arr.len());
            for (i, elem) in node.arr.iter().enumerate() {
                match elem.kind {
                    Kind::Object | Kind::Null => {
                        items.push(decode_media(elem, &format!(".{i}"))?);
                    }
                    _ => {
                        return Err(format!(
                            "json: cannot unmarshal {} into .{i} of type core.providerMedia",
                            elem.kind.name()
                        ));
                    }
                }
            }
            Ok(items)
        }
        _ => Err(err_top(&node, "[]core.providerMedia")),
    }
}
