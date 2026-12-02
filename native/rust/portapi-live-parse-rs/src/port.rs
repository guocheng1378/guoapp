//! Rust port of `core/app_live.go` 直播播放列表解析纯函数集群：
//! parseLiveExtinf / parseLivePlaylist / parseLiveJSON / parseLiveM3U /
//! parseLiveTXT / liveNameFromURL / filterLiveChannels / mergeLiveChannels。
//!
//! 桥接口径：频道列表以 JSON 串入参出参（liveChannel 导出字段，Go 侧
//! encoding/json 编解码）；出参 marshal 与 Go json.Marshal 一致（字段声明序、
//! omitempty、HTML 转义、nil 切片 → null、空非 nil 切片 → []）；入参解码按
//! Go Unmarshal 语义（首错返回、切片元素字段路径 ".i.field"、重复键后者
//! 覆盖、null 无操作）。词表（广告/点播/回放）自 Go 源复制。

#![forbid(unsafe_code)]

use go_compat::json::{Kind, Node, go_quote, parse};
use regex::Regex;
use std::collections::{HashMap, HashSet};

const LIVE_MAX_CHANNELS: usize = 3000;
const LIVE_MAX_URLS: usize = 8;

// ---------- 词表（自 core/app_live.go 复制） ----------

const LIVE_AD_WORDS: &[&str] = &[
    "广告",
    "购物",
    "推广",
    "促销",
    "推销",
    "招商",
    "网购",
    "电商",
    "团购",
    "代购",
    "导购",
    "商城",
    "带货",
    "秒杀",
    "支持作者",
    "淘剧场",
    "淘娱乐",
    "淘电影",
];

const LIVE_VOD_HOST_WORDS: &[&str] = &[
    "kwimgs.com",
    "kuaishou",
    "yximgs.com",
    "douyinvod.com",
    "douyinpic.com",
    "amemv.com",
    "bilivideo.com",
    "hdslb.com",
    "ixigua.com",
    "toutiaovod.com",
    "bytecdn.cn",
    "metshop.top",
];

const LIVE_REPLAY_KEYWORDS: &[&str] = &["春晚", "回放", "戏曲", "纪录片", "剧场"];

// ---------- 频道结构与 marshal ----------

/// liveChannel：urls 为 None 表示 Go nil 切片（marshal 为 null），
/// Some(vec) 表示非 nil 切片（空也输出 []）。
#[derive(Clone, Debug, Default)]
pub struct LiveChannel {
    pub name: String,
    pub group: String,
    pub logo: String,
    pub tvg_id: String,
    pub urls: Option<Vec<String>>,
}

/// Go json.Marshal([]liveChannel)：字段声明序 + omitempty + HTML 转义；
/// 顶层 nil → "null"，空非 nil → "[]"。
pub fn marshal_channels(channels: Option<&Vec<LiveChannel>>) -> String {
    let Some(channels) = channels else {
        return "null".to_string();
    };
    let mut out = String::from("[");
    for (idx, ch) in channels.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        out.push_str(&go_quote(&ch.name));
        if !ch.group.is_empty() {
            out.push_str(",\"group\":");
            out.push_str(&go_quote(&ch.group));
        }
        if !ch.logo.is_empty() {
            out.push_str(",\"logo\":");
            out.push_str(&go_quote(&ch.logo));
        }
        if !ch.tvg_id.is_empty() {
            out.push_str(",\"tvgId\":");
            out.push_str(&go_quote(&ch.tvg_id));
        }
        out.push_str(",\"urls\":");
        match &ch.urls {
            None => out.push_str("null"),
            Some(urls) => {
                out.push('[');
                for (i, u) in urls.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&go_quote(u));
                }
                out.push(']');
            }
        }
        out.push('}');
    }
    out.push(']');
    out
}

// ---------- 入参解码（Go Unmarshal []liveChannel 语义） ----------

pub fn kind_name(node: &Node) -> &'static str {
    node.kind.name()
}

/// 解码单个字符串字段；null 无操作，错型报 Go 字段路径错误。
pub fn decode_str_field(node: &Node, path: &str) -> Result<Option<String>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::String => Ok(Some(node.str_val.clone())),
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field {path} of type string",
            kind_name(node)
        )),
    }
}

/// 解码 []liveChannel；返回 None 表示输入 null（channels 保持 nil）。
fn decode_channels(node: &Node) -> Result<Option<Vec<LiveChannel>>, String> {
    if node.kind == Kind::Null {
        return Ok(None);
    }
    if node.kind != Kind::Array {
        return Err(format!(
            "json: cannot unmarshal {} into Go value of type []core.liveChannel",
            kind_name(node)
        ));
    }
    let mut channels = Vec::new();
    for (i, item) in node.arr.iter().enumerate() {
        let mut ch = LiveChannel::default();
        if item.kind != Kind::Null {
            if item.kind != Kind::Object {
                return Err(format!(
                    "json: cannot unmarshal {} into .{i} of type core.liveChannel",
                    kind_name(item)
                ));
            }
            // 重复键后者覆盖；错误按出现顺序首错保存（Go saveError）。
            let mut first_err: Option<String> = None;
            for (key, value) in &item.obj {
                let res: Result<(), String> = match key.as_str() {
                    "name" => decode_str_field(value, &format!(".{i}.name")).map(|v| {
                        if let Some(v) = v {
                            ch.name = v;
                        }
                    }),
                    "group" => decode_str_field(value, &format!(".{i}.group")).map(|v| {
                        if let Some(v) = v {
                            ch.group = v;
                        }
                    }),
                    "logo" => decode_str_field(value, &format!(".{i}.logo")).map(|v| {
                        if let Some(v) = v {
                            ch.logo = v;
                        }
                    }),
                    "tvgId" => decode_str_field(value, &format!(".{i}.tvgId")).map(|v| {
                        if let Some(v) = v {
                            ch.tvg_id = v;
                        }
                    }),
                    "urls" => decode_urls_field(value, i).map(|v| ch.urls = v),
                    _ => Ok(()),
                };
                if let Err(e) = res
                    && first_err.is_none()
                {
                    first_err = Some(e);
                }
            }
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        channels.push(ch);
    }
    Ok(Some(channels))
}

/// 解码 urls 字段：null → None（nil 切片）；数组逐元素校验 string。
fn decode_urls_field(node: &Node, i: usize) -> Result<Option<Vec<String>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Array => {
            let mut urls = Vec::new();
            for (j, item) in node.arr.iter().enumerate() {
                match item.kind {
                    Kind::Null => urls.push(String::new()),
                    Kind::String => urls.push(item.str_val.clone()),
                    _ => {
                        return Err(format!(
                            "json: cannot unmarshal {} into .{i}.urls.{j} of type string",
                            kind_name(item)
                        ));
                    }
                }
            }
            Ok(Some(urls))
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field .{i}.urls of type []string",
            kind_name(node)
        )),
    }
}

/// Go map 取键：重复键后者覆盖（Unmarshal 进 map 的语义）。
fn obj_get<'a>(obj: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    obj.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
}

// ---------- 基础判定 ----------

/// Go: liveSchemeValid —— 前缀白名单（http/https/rtmp/rtsp/rtp/udp/p3p）。
pub fn live_scheme_valid(raw: &str) -> bool {
    let lower = raw.to_lowercase();
    for scheme in [
        "http://", "https://", "rtmp://", "rtsp://", "rtp://", "udp://", "p3p://",
    ] {
        if lower.starts_with(scheme) {
            return true;
        }
    }
    false
}

/// Go: liveValidURL —— 去空白后非空、≤2048 字节、不含空白、scheme 合法。
pub fn live_valid_url(raw: &str) -> bool {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 2048 || raw.contains([' ', '\t', '\r', '\n']) {
        return false;
    }
    live_scheme_valid(raw)
}

/// Go: liveTextHasAny —— 子串包含任一词。
pub fn live_text_has_any(text: &str, words: &[&str]) -> bool {
    if text.is_empty() {
        return false;
    }
    for word in words {
        if text.contains(word) {
            return true;
        }
    }
    false
}

// ---------- EXTINF 解析 ----------

fn attr_patterns() -> &'static [Regex; 2] {
    static RE: std::sync::OnceLock<[Regex; 2]> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        [
            // Go \s 为 ASCII [\t\n\f\r ]，用 (?-u:) 对齐。
            Regex::new(r#"([a-zA-Z0-9_-]+)(?-u:\s*)=(?-u:\s*)"([^"]*)""#).expect("valid regex"),
            Regex::new(r#"([a-zA-Z0-9_-]+)(?-u:\s*)=(?-u:\s*)'([^']*)'"#).expect("valid regex"),
        ]
    })
}

/// Go: parseLiveExtinf —— 先找最后一个不在引号内的逗号切出标题，
/// 剩余部分按双引号/单引号两套正则提取属性（先到先得）。
pub fn port_parse_live_extinf(rest: String) -> Result<serde_json::Value, String> {
    let rest_bytes = rest.as_bytes();
    let mut in_quote = false;
    let mut last_comma: isize = -1;
    for (i, &b) in rest_bytes.iter().enumerate() {
        match b {
            b'"' => in_quote = !in_quote,
            b',' if !in_quote => {
                last_comma = i as isize;
            }
            _ => {}
        }
    }
    let (attr_part, title): (&str, &str) = if last_comma >= 0 {
        let cut = last_comma as usize;
        (&rest[..cut], rest[cut + 1..].trim())
    } else {
        (&rest[..], "")
    };
    let mut name = String::new();
    let mut logo = String::new();
    let mut group = String::new();
    let mut tvg_id = String::new();
    for pattern in attr_patterns() {
        for caps in pattern.captures_iter(attr_part) {
            let key = caps.get(1).map(|m| m.as_str()).unwrap_or("").to_lowercase();
            let value = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            match key.as_str() {
                "tvg-logo" => {
                    if logo.is_empty() {
                        logo = value.to_string();
                    }
                }
                "group-title" => {
                    if group.is_empty() {
                        group = value.to_string();
                    }
                }
                "tvg-name" => {
                    if name.is_empty() {
                        name = value.to_string();
                    }
                }
                "tvg-id" if tvg_id.is_empty() => {
                    tvg_id = value.to_string();
                }
                _ => {}
            }
        }
    }
    if !title.is_empty() {
        name = title.to_string();
    }
    Ok(serde_json::json!([name, logo, group, tvg_id]))
}

// ---------- URL 推频道名 ----------

/// Go: liveNameFromURL —— 去尾部斜杠、取最后一段、去 .m3u8/.m3u 后缀。
pub fn port_live_name_from_url(raw: String) -> Result<serde_json::Value, String> {
    let mut raw = raw.trim_end_matches('/').to_string();
    if let Some(idx) = raw.rfind('/') {
        raw = raw[idx + 1..].to_string();
    }
    let raw = raw.strip_suffix(".m3u8").unwrap_or(&raw);
    let raw = raw.strip_suffix(".m3u").unwrap_or(raw);
    if raw.is_empty() {
        return Ok(serde_json::json!("未命名频道"));
    }
    Ok(serde_json::json!(raw))
}

// ---------- JSON 订阅解析 ----------

/// Go: firstLiveString —— 依次取键，首个非空（trim 后）字符串。
fn first_live_string(entry: &[(String, Node)], keys: &[&str]) -> String {
    for key in keys {
        if let Some(node) = obj_get(entry, key)
            && node.kind == Kind::String
        {
            let trimmed = node.str_val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

/// Go: liveJSONURLs —— 字符串按 # 拆、数组逐项取字符串，过滤合法 URL，
/// 封顶 8 条。
fn live_json_urls(raw: Option<&Node>) -> Vec<String> {
    let mut values: Vec<String> = Vec::new();
    if let Some(node) = raw {
        match node.kind {
            Kind::String => {
                for part in node.str_val.split('#') {
                    values.push(part.trim().to_string());
                }
            }
            Kind::Array => {
                for item in &node.arr {
                    if item.kind == Kind::String {
                        values.push(item.str_val.trim().to_string());
                    }
                }
            }
            _ => {}
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(values.len());
    for value in values {
        if live_valid_url(&value) {
            out.push(value);
        }
        if out.len() >= LIVE_MAX_URLS {
            break;
        }
    }
    out
}

/// Go: parseLiveJSON —— 顶层数组或含 channels/lives/list/data 的对象；
/// lives[] 里只有 url 而无播放线路的条目跳过。
pub fn port_parse_live_json(body: String) -> Result<serde_json::Value, String> {
    let root = match parse(body.as_bytes()) {
        Ok(node) => node,
        Err(_) => return Ok(serde_json::json!("null")),
    };
    let mut channels: Vec<LiveChannel> = Vec::new();
    match root.kind {
        Kind::Array => walk_live_json(&root, "", false, &mut channels),
        Kind::Object => {
            for key in ["channels", "lives", "list", "data"] {
                if let Some(value) = obj_get(&root.obj, key) {
                    walk_live_json(value, "", key == "lives", &mut channels);
                }
            }
        }
        _ => {}
    }
    Ok(serde_json::json!(marshal_channels(Some(&channels))))
}

/// Go: parseLiveJSON 的 walk 闭包。
fn walk_live_json(list: &Node, group: &str, lives_context: bool, channels: &mut Vec<LiveChannel>) {
    if list.kind != Kind::Array {
        return;
    }
    for item in &list.arr {
        if channels.len() >= LIVE_MAX_CHANNELS {
            return;
        }
        if item.kind != Kind::Object {
            continue;
        }
        let entry = &item.obj;
        if let Some(nested) = obj_get(entry, "channels") {
            let mut nested_group = group.to_string();
            for key in ["group", "groupName", "name"] {
                let text = first_live_string(entry, &[key]);
                if !text.is_empty() {
                    nested_group = text;
                    break;
                }
            }
            walk_live_json(nested, &nested_group, false, channels);
            continue;
        }
        // lives 上下文里 urls/lines 均缺失（或为 null）的条目是订阅链接，跳过。
        if lives_context
            && obj_get(entry, "urls").is_none_or(|n| n.kind == Kind::Null)
            && obj_get(entry, "lines").is_none_or(|n| n.kind == Kind::Null)
        {
            continue;
        }
        let name = first_live_string(entry, &["name", "title"]);
        if name.is_empty() {
            continue;
        }
        let mut urls = live_json_urls(obj_get(entry, "urls"));
        if urls.is_empty() {
            urls = live_json_urls(obj_get(entry, "lines"));
        }
        if urls.is_empty() {
            urls = live_json_urls(obj_get(entry, "url"));
        }
        if urls.is_empty() {
            continue;
        }
        let mut row_group = group.to_string();
        let text = first_live_string(entry, &["group", "groupName"]);
        if !text.is_empty() {
            row_group = text;
        }
        channels.push(LiveChannel {
            name,
            group: row_group,
            logo: first_live_string(entry, &["logo", "tvg-logo"]),
            tvg_id: first_live_string(entry, &["tvg-id", "tvgid", "tvgId"]),
            urls: Some(urls),
        });
    }
}

// ---------- M3U / TXT 解析 ----------

/// Go: parseLiveM3U —— #EXTINF 行 + URL 行成对。
pub fn port_parse_live_m3u(body: String) -> Result<serde_json::Value, String> {
    let mut channels: Option<Vec<LiveChannel>> = None;
    let (mut name, mut logo, mut group, mut tvg_id, mut pending) = (
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        false,
    );
    for line in body.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(stripped) = line.strip_prefix('#') {
            if let Some(rest) = stripped.strip_prefix("EXTINF:") {
                let parsed = port_parse_live_extinf(rest.to_string())?;
                if let serde_json::Value::Array(arr) = &parsed {
                    name = arr[0].as_str().unwrap_or("").to_string();
                    logo = arr[1].as_str().unwrap_or("").to_string();
                    group = arr[2].as_str().unwrap_or("").to_string();
                    tvg_id = arr[3].as_str().unwrap_or("").to_string();
                }
                pending = true;
            }
            continue;
        }
        if !pending || !live_valid_url(line) {
            continue;
        }
        if name.is_empty() {
            name = match port_live_name_from_url(line.to_string())? {
                serde_json::Value::String(s) => s,
                _ => String::new(),
            };
        }
        let list = channels.get_or_insert_with(Vec::new);
        list.push(LiveChannel {
            name: name.clone(),
            group: group.clone(),
            logo: logo.clone(),
            tvg_id: tvg_id.clone(),
            urls: Some(vec![line.trim().to_string()]),
        });
        (name, logo, group, tvg_id, pending) = (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            false,
        );
        if list.len() >= LIVE_MAX_CHANNELS {
            break;
        }
    }
    Ok(serde_json::json!(marshal_channels(channels.as_ref())))
}

/// Go: parseLiveTXT —— 「分组,#genre#」+「频道名,URL#URL2」。
pub fn port_parse_live_txt(body: String) -> Result<serde_json::Value, String> {
    let mut channels: Option<Vec<LiveChannel>> = None;
    let mut current_group = String::new();
    for line in body.split('\n') {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(comma) = line.as_bytes().iter().position(|&b| b == b',') else {
            continue;
        };
        if comma == 0 {
            continue;
        }
        let label = line[..comma].trim();
        let rest = line[comma + 1..].trim();
        if rest == "#genre#" {
            current_group = label.to_string();
            continue;
        }
        let mut urls: Vec<String> = Vec::new();
        for part in rest.split('#') {
            if live_valid_url(part) {
                urls.push(part.trim().to_string());
            }
        }
        if label.is_empty() || urls.is_empty() {
            continue;
        }
        let list = channels.get_or_insert_with(Vec::new);
        list.push(LiveChannel {
            name: label.to_string(),
            group: current_group.clone(),
            logo: String::new(),
            tvg_id: String::new(),
            urls: Some(urls),
        });
        if list.len() >= LIVE_MAX_CHANNELS {
            break;
        }
    }
    Ok(serde_json::json!(marshal_channels(channels.as_ref())))
}

/// Go: parseLivePlaylist —— m3u（#EXTM3U）、「名称,URL」txt、JSON 自动识别。
pub fn port_parse_live_playlist(body: String) -> Result<serde_json::Value, String> {
    let body = body.strip_prefix('\u{feff}').unwrap_or(&body).trim();
    if body.is_empty() {
        return Ok(serde_json::json!("null"));
    }
    if body.starts_with('{') || body.starts_with('[') {
        let parsed = port_parse_live_json(body.to_string())?;
        // JSON 解出非空频道列表才采用；空列表回落到 m3u/txt。
        if parsed.as_str() != Some("null") && parsed.as_str() != Some("[]") {
            return Ok(parsed);
        }
    }
    if body.contains("#EXTM3U") {
        return port_parse_live_m3u(body.to_string());
    }
    port_parse_live_txt(body.to_string())
}

// ---------- 净化与合并 ----------

/// Go: filterLiveChannels —— 广告词命中整频道剔除；直播型频道剔除点播
/// CDN 线路（剔光整体删除）；回放型频道豁免。
pub fn port_filter_live_channels(channels_json: String) -> Result<serde_json::Value, String> {
    // 解码错误以 "ERR:"+msg 普通返回（非 Rust error），与 Go 包装一致。
    let node = match parse(channels_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(serde_json::json!(format!("ERR:{e}"))),
    };
    let channels = match decode_channels(&node) {
        Ok(c) => c,
        Err(e) => return Ok(serde_json::json!(format!("ERR:{e}"))),
    };
    let mut filtered: Vec<LiveChannel> = Vec::new();
    if let Some(channels) = channels {
        for mut ch in channels {
            if live_text_has_any(&ch.name, LIVE_AD_WORDS)
                || live_text_has_any(&ch.group, LIVE_AD_WORDS)
            {
                continue;
            }
            let replay = live_text_has_any(&ch.name, LIVE_REPLAY_KEYWORDS)
                || live_text_has_any(&ch.group, LIVE_REPLAY_KEYWORDS);
            if !replay {
                let mut urls: Vec<String> = Vec::new();
                if let Some(ch_urls) = &ch.urls {
                    for u in ch_urls {
                        if live_text_has_any(&u.to_lowercase(), LIVE_VOD_HOST_WORDS) {
                            continue;
                        }
                        urls.push(u.clone());
                    }
                }
                if urls.is_empty() {
                    continue;
                }
                ch.urls = Some(urls);
            }
            filtered.push(ch);
        }
    }
    Ok(serde_json::json!(marshal_channels(Some(&filtered))))
}

/// Go: mergeLiveChannels —— 同分组同名频道合并多线路（首见顺序，URL 全局
/// 去重，线路数封顶 8）。
pub fn port_merge_live_channels(channels_json: String) -> Result<serde_json::Value, String> {
    // 解码错误以 "ERR:"+msg 普通返回（非 Rust error），与 Go 包装一致。
    let node = match parse(channels_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(serde_json::json!(format!("ERR:{e}"))),
    };
    let channels = match decode_channels(&node) {
        Ok(c) => c,
        Err(e) => return Ok(serde_json::json!(format!("ERR:{e}"))),
    };
    let mut merged: Vec<LiveChannel> = Vec::new();
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    let mut url_seen: HashSet<String> = HashSet::new();
    if let Some(channels) = channels {
        for ch in channels {
            let key = (ch.group.clone(), ch.name.clone());
            let mut urls: Vec<String> = Vec::new();
            if let Some(ch_urls) = &ch.urls {
                for u in ch_urls {
                    if u.is_empty() || url_seen.contains(u) || urls.len() >= LIVE_MAX_URLS {
                        continue;
                    }
                    url_seen.insert(u.clone());
                    urls.push(u.clone());
                }
            }
            if urls.is_empty() {
                continue;
            }
            if let Some(&idx) = index.get(&key) {
                let slot = &mut merged[idx];
                if slot.tvg_id.is_empty() {
                    slot.tvg_id = ch.tvg_id.clone();
                }
                if let Some(slot_urls) = &mut slot.urls {
                    for u in urls {
                        if slot_urls.len() >= LIVE_MAX_URLS {
                            break;
                        }
                        slot_urls.push(u);
                    }
                }
                continue;
            }
            index.insert(key, merged.len());
            merged.push(LiveChannel {
                name: ch.name.clone(),
                group: ch.group.clone(),
                logo: ch.logo.clone(),
                tvg_id: ch.tvg_id.clone(),
                urls: Some(urls),
            });
        }
    }
    Ok(serde_json::json!(marshal_channels(Some(&merged))))
}
