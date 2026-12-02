//! Rust port of `core/app_live.go` 直播清单辅助纯函数集群：
//! liveTextHasAny / findLiveListDef / sanitizeLiveHeaders /
//! liveSchemeValid / liveValidURL / firstLiveString / liveJSONURLs / liveGroupsFromLists。
//!
//! 桥接口径：JSON 串入参出参，解码按 Go Unmarshal 语义（首错返回、切片元素
//! 路径 ".i.field"、map 值路径 "Go struct field .key"、重复键后者覆盖、null
//! 无操作）；出参 marshal 与 Go json.Marshal 一致（map 键排序、nil 切片 →
//! null、空非 nil 切片 → []）。findLiveListDef 出参为桥接自定义布局
//! （liveListDef.Candidates 带 json:"-"，改用自定义结构透出候选）。
//! liveGroupsFromLists 出参打包为 {"groups":[...],"total":N}。

#![forbid(unsafe_code)]

use go_compat::json::{Kind, Node, go_quote, parse};
use portapi_live_parse_rs::port::{
    LiveChannel, decode_str_field, kind_name, live_text_has_any, live_valid_url, marshal_channels,
};
use std::collections::HashMap;

const LIVE_MAX_CHANNELS: usize = 3000;
const LIVE_MAX_GROUPS: usize = 300;
const LIVE_MAX_URLS: usize = 8;

// ---------- 词表（自 core/app_live.go 复制） ----------

// ---------- 内置列表定义（自 core/app_live.go 复制） ----------

const LIVE_BUILTIN_LISTS: &[(&str, &str, &[&str])] = &[
    (
        "xingwei",
        "星微精选",
        &[
            "https://cdn.jsdelivr.net/gh/guocheng1378/guoapp@main/lives/xingwei.m3u",
            "https://gh-proxy.com/https://raw.githubusercontent.com/guocheng1378/guoapp/main/lives/xingwei.m3u",
        ],
    ),
    (
        "guovin",
        "精选列表",
        &[
            "https://cdn.jsdelivr.net/gh/Guovin/iptv-api@gd/output/result.m3u",
            "https://gh-proxy.com/https://raw.githubusercontent.com/Guovin/iptv-api/gd/output/result.m3u",
        ],
    ),
    (
        "vbskycn",
        "央视卫视",
        &[
            "https://cdn.jsdelivr.net/gh/vbskycn/iptv@master/tv/iptv4.m3u",
            "https://gh-proxy.com/https://raw.githubusercontent.com/vbskycn/iptv/master/tv/iptv4.m3u",
        ],
    ),
    (
        "iptvorg",
        "国际中文",
        &[
            "https://cdn.jsdelivr.net/gh/iptv-org/iptv@master/streams/cn.m3u",
            "https://gh-proxy.com/https://raw.githubusercontent.com/iptv-org/iptv/master/streams/cn.m3u",
        ],
    ),
    (
        "yang1989",
        "咪咕聚合",
        &[
            "https://cdn.jsdelivr.net/gh/YanG-1989/m3u@main/Gather.m3u",
            "https://gh-proxy.com/https://raw.githubusercontent.com/YanG-1989/m3u/main/Gather.m3u",
        ],
    ),
    (
        "fanmingming",
        "IPv6 备用",
        &[
            "https://cdn.jsdelivr.net/gh/fanmingming/live@main/tv/m3u/ipv6.m3u",
            "https://gh-proxy.com/https://raw.githubusercontent.com/fanmingming/live/main/tv/m3u/ipv6.m3u",
        ],
    ),
];

// ---------- 通用解码辅助（Go Unmarshal 语义） ----------

/// 解码错误转 "ERR:..." 字符串出参（桥接约定：Err 会变成 panic 而非错误文案）。
macro_rules! try_err_ok {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(msg) => return Ok(serde_json::Value::String(format!("ERR:{msg}"))),
        }
    };
}

/// 解码 []string：null → None（nil）；元素错型报 ".i of type string"。
fn decode_string_slice(node: &Node) -> Result<Option<Vec<String>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Array => {
            let mut out = Vec::new();
            for (i, item) in node.arr.iter().enumerate() {
                match item.kind {
                    Kind::Null => out.push(String::new()),
                    Kind::String => out.push(item.str_val.clone()),
                    _ => {
                        return Err(format!(
                            "json: cannot unmarshal {} into .{i} of type string",
                            kind_name(item)
                        ));
                    }
                }
            }
            Ok(Some(out))
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go value of type []string",
            kind_name(node)
        )),
    }
}

/// 解码 map[string]string：null → None（nil）；值错型报 "Go struct field .key"。
/// 重复键后者覆盖（Unmarshal 进 map 语义）。
fn decode_string_map(node: &Node) -> Result<Option<Vec<(String, String)>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Object => {
            let mut seen: HashMap<&str, String> = HashMap::new();
            let mut order: Vec<String> = Vec::new();
            for (key, value) in &node.obj {
                let text = match value.kind {
                    Kind::Null => String::new(),
                    Kind::String => value.str_val.clone(),
                    _ => {
                        return Err(format!(
                            "json: cannot unmarshal {} into Go struct field .{key} of type string",
                            kind_name(value)
                        ));
                    }
                };
                if !seen.contains_key(key.as_str()) {
                    order.push(key.clone());
                }
                seen.insert(key.as_str(), text);
            }
            Ok(Some(
                order
                    .into_iter()
                    .map(|k| (k.clone(), seen[k.as_str()].clone()))
                    .collect(),
            ))
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go value of type map[string]string",
            kind_name(node)
        )),
    }
}

/// Go json.Marshal(map[string]string)：键按字节序排序；None → "null"。
fn marshal_string_map(map: &Option<Vec<(String, String)>>) -> String {
    let Some(entries) = map else {
        return "null".to_string();
    };
    let mut sorted = entries.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::from("{");
    for (i, (k, v)) in sorted.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&go_quote(k));
        out.push(':');
        out.push_str(&go_quote(v));
    }
    out.push('}');
    out
}

// ---------- 导出实现 ----------

/// Port of `PortLiveTextHasAny` (`core/portapi_live_aux.go:14`).
pub fn port_live_text_has_any(text: String, words_json: String) -> Result<serde_json::Value, String> {
    let node = try_err_ok!(parse(words_json.as_bytes()));
    let words = try_err_ok!(decode_string_slice(&node));
    let hit = match words {
        Some(w) => live_text_has_any(&text, &w.iter().map(String::as_str).collect::<Vec<_>>()),
        None => live_text_has_any(&text, &[]),
    };
    Ok(serde_json::Value::String(
        if hit { "true" } else { "false" }.to_string(),
    ))
}

/// Port of `PortFindLiveListDef` (`core/portapi_live_aux.go:22`).
pub fn port_find_live_list_def(id: String) -> Result<serde_json::Value, String> {
    for (def_id, name, candidates) in LIVE_BUILTIN_LISTS {
        if *def_id == id {
            // Go 结构体 marshal 按字段声明序（id/name/candidates）。
            let mut out = String::from("{\"id\":");
            out.push_str(&go_quote(&id));
            out.push_str(",\"name\":");
            out.push_str(&go_quote(name));
            out.push_str(",\"candidates\":[");
            for (i, c) in candidates.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&go_quote(c));
            }
            out.push_str("]}");
            return Ok(serde_json::Value::String(out));
        }
    }
    Ok(serde_json::Value::String("null".to_string()))
}

/// Port of `PortSanitizeLiveHeaders` (`core/portapi_live_aux.go:36`).
pub fn port_sanitize_live_headers(headers_json: String) -> Result<serde_json::Value, String> {
    let node = try_err_ok!(parse(headers_json.as_bytes()));
    let raw = try_err_ok!(decode_string_map(&node));
    let Some(entries) = raw else {
        return Ok(serde_json::Value::String("null".to_string()));
    };
    if entries.is_empty() {
        return Ok(serde_json::Value::String("null".to_string()));
    }
    let mut keys: Vec<&(String, String)> = entries.iter().collect();
    keys.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in keys {
        let name = key.trim();
        let text = value.trim();
        let name_bytes = name.len();
        let text_bytes = text.len();
        if name.is_empty()
            || name_bytes > 64
            || text_bytes > 512
            || name.contains(['\r', '\n'])
            || text.contains(['\r', '\n'])
        {
            continue;
        }
        let lower = go_compat::stdlib::go_to_lower(name);
        if lower == "host" || lower == "content-length" {
            continue;
        }
        // 同名键（trim 后碰撞）按排序序后者覆盖；容量 8 截断。
        if let Some(slot) = out.iter_mut().find(|(k, _)| k == name) {
            slot.1 = text.to_string();
        } else {
            out.push((name.to_string(), text.to_string()));
        }
        if out.len() >= 8 {
            break;
        }
    }
    if out.is_empty() {
        return Ok(serde_json::Value::String("null".to_string()));
    }
    Ok(serde_json::Value::String(marshal_string_map(&Some(out))))
}

/// Port of `PortLiveSchemeValid` (`core/portapi_live_aux.go:50`).
pub fn port_live_scheme_valid(raw: String) -> Result<bool, String> {
    let lower = go_compat::stdlib::go_to_lower(&raw);
    for scheme in [
        "http://", "https://", "rtmp://", "rtsp://", "rtp://", "udp://", "p3p://",
    ] {
        if lower.starts_with(scheme) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Port of `PortLiveValidURL` (`core/portapi_live_aux.go:54`).
pub fn port_live_valid_url(raw: String) -> Result<bool, String> {
    Ok(live_valid_url(&raw))
}

/// Port of `PortFirstLiveString` (`core/portapi_live_aux.go:58`).
pub fn port_first_live_string(entry_json: String, keys_json: String) -> Result<serde_json::Value, String> {
    let entry_node = try_err_ok!(parse(entry_json.as_bytes()));
    if entry_node.kind != Kind::Null && entry_node.kind != Kind::Object {
        return Err(format!(
            "json: cannot unmarshal {} into Go value of type map[string]interface {{}}",
            kind_name(&entry_node)
        ));
    }
    let keys_node = try_err_ok!(parse(keys_json.as_bytes()));
    let keys = try_err_ok!(decode_string_slice(&keys_node));
    let Some(keys) = keys else {
        return Ok(serde_json::Value::String(String::new()));
    };
    for key in &keys {
        if let Some((_, node)) = entry_node.obj.iter().rev().find(|(k, _)| k == key)
            && node.kind == Kind::String
            && !node.str_val.trim().is_empty()
        {
            return Ok(serde_json::Value::String(node.str_val.trim().to_string()));
        }
    }
    Ok(serde_json::Value::String(String::new()))
}

/// Port of `PortLiveJSONURLs` (`core/portapi_live_aux.go:70`).
pub fn port_live_json_urls(raw_json: String) -> Result<serde_json::Value, String> {
    let node = try_err_ok!(parse(raw_json.as_bytes()));
    let mut values: Vec<String> = Vec::new();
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
    let mut out: Vec<String> = Vec::new();
    for value in values {
        if live_valid_url(&value) {
            out.push(value);
        }
        if out.len() >= LIVE_MAX_URLS {
            break;
        }
    }
    Ok(serde_json::Value::String(marshal_string_slice(&out)))
}

/// Go json.Marshal([]string)：out 恒 make 非 nil → 空表输出 "[]"。
fn marshal_string_slice(values: &[String]) -> String {
    let mut out = String::from("[");
    for (i, v) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&go_quote(v));
    }
    out.push(']');
    out
}

// ---------- liveGroupsFromLists ----------

struct LiveGroup {
    name: String,
    channels: Vec<LiveChannel>,
}

/// 解码 [][]liveChannel：外层元素错型 ".i of type []core.liveChannel"，
/// 内层元素错型 ".i.j of type core.liveChannel"，字段路径 ".i.j.field"。
fn decode_channel_lists(node: &Node) -> Result<Option<Vec<Vec<LiveChannel>>>, String> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Array => {
            let mut lists = Vec::new();
            for (i, item) in node.arr.iter().enumerate() {
                match item.kind {
                    Kind::Null => lists.push(Vec::new()),
                    Kind::Array => {
                        let mut channels = Vec::new();
                        for (j, elem) in item.arr.iter().enumerate() {
                            channels.push(decode_channel_elem(elem, i, j)?);
                        }
                        lists.push(channels);
                    }
                    _ => {
                        return Err(format!(
                            "json: cannot unmarshal {} into .{i} of type []core.liveChannel",
                            kind_name(item)
                        ));
                    }
                }
            }
            Ok(Some(lists))
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go value of type [][]core.liveChannel",
            kind_name(node)
        )),
    }
}

/// 解码单个 liveChannel（路径前缀 ".{i}.{j}"）；null → 零值频道。
fn decode_channel_elem(elem: &Node, i: usize, j: usize) -> Result<LiveChannel, String> {
    let mut ch = LiveChannel::default();
    if elem.kind == Kind::Null {
        return Ok(ch);
    }
    if elem.kind != Kind::Object {
        return Err(format!(
            "json: cannot unmarshal {} into .{i}.{j} of type core.liveChannel",
            kind_name(elem)
        ));
    }
    let mut first_err: Option<String> = None;
    for (key, value) in &elem.obj {
        let path = format!(".{i}.{j}.{key}");
        let res: Result<(), String> = match key.as_str() {
            "name" => decode_str_field(value, &path).map(|v| {
                if let Some(v) = v {
                    ch.name = v
                }
            }),
            "group" => decode_str_field(value, &path).map(|v| {
                if let Some(v) = v {
                    ch.group = v
                }
            }),
            "logo" => decode_str_field(value, &path).map(|v| {
                if let Some(v) = v {
                    ch.logo = v
                }
            }),
            "tvgId" => decode_str_field(value, &path).map(|v| {
                if let Some(v) = v {
                    ch.tvg_id = v
                }
            }),
            "urls" => decode_urls_field(value, &path).map(|v| ch.urls = v),
            _ => Ok(()),
        };
        if let Err(e) = res
            && first_err.is_none()
        {
            first_err = Some(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(ch),
    }
}

/// 解码 urls 字段：null → None（nil 切片）；元素错型报 "{path}.{j} of type string"。
fn decode_urls_field(node: &Node, path: &str) -> Result<Option<Vec<String>>, String> {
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
                            "json: cannot unmarshal {} into {path}.{j} of type string",
                            kind_name(item)
                        ));
                    }
                }
            }
            Ok(Some(urls))
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field {path} of type []string",
            kind_name(node)
        )),
    }
}

/// Go json.Marshal([]liveGroup)：{"name":...,"channels":[...]}，channels 无
/// omitempty（nil → null）；groups 恒 make 非 nil → 顶层恒数组。
fn marshal_groups(groups: &[LiveGroup]) -> String {
    let mut out = String::from("[");
    for (idx, group) in groups.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        out.push_str(&go_quote(&group.name));
        out.push_str(",\"channels\":");
        out.push_str(&marshal_channels(Some(&group.channels)));
        out.push('}');
    }
    out.push(']');
    out
}

/// Port of `PortLiveGroupsFromLists` (`core/portapi_live_aux.go:86`).
pub fn port_live_groups_from_lists(lists_json: String) -> Result<serde_json::Value, String> {
    let node = try_err_ok!(parse(lists_json.as_bytes()));
    let lists = try_err_ok!(decode_channel_lists(&node));
    let mut group_index: HashMap<String, usize> = HashMap::new();
    let mut url_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut groups: Vec<LiveGroup> = Vec::with_capacity(32);
    let mut total = 0usize;
    let append_channel = |ch: &mut LiveChannel,
                          group_index: &mut HashMap<String, usize>,
                          url_seen: &mut std::collections::HashSet<String>,
                          groups: &mut Vec<LiveGroup>,
                          total: &mut usize| {
        if *total >= LIVE_MAX_CHANNELS {
            return;
        }
        if ch.group.is_empty() {
            ch.group = "其他频道".to_string();
        }
        let idx = match group_index.get(&ch.group) {
            Some(&idx) => idx,
            None => {
                let mut idx = None;
                if groups.len() >= LIVE_MAX_GROUPS {
                    ch.group = "其他频道".to_string();
                    idx = group_index.get(&ch.group).copied();
                }
                match idx {
                    Some(idx) => idx,
                    None => {
                        let new_idx = groups.len();
                        group_index.insert(ch.group.clone(), new_idx);
                        groups.push(LiveGroup {
                            name: ch.group.clone(),
                            channels: Vec::with_capacity(8),
                        });
                        new_idx
                    }
                }
            }
        };
        let slot = &mut groups[idx];
        for existing in slot.channels.iter_mut() {
            if existing.name != ch.name {
                continue;
            }
            if existing.tvg_id.is_empty() {
                existing.tvg_id = ch.tvg_id.clone();
            }
            let mut appended = false;
            if let Some(urls) = &ch.urls {
                for u in urls {
                    if url_seen.contains(u) || existing.urls.as_ref().is_some_and(|v| v.len() >= LIVE_MAX_URLS) {
                        continue;
                    }
                    url_seen.insert(u.clone());
                    existing.urls.get_or_insert_with(Vec::new).push(u.clone());
                    appended = true;
                }
            }
            if appended {
                *total += 1;
            }
            return;
        }
        if slot.channels.len() >= LIVE_MAX_CHANNELS {
            return;
        }
        let mut urls: Vec<String> = Vec::new();
        if let Some(ch_urls) = &ch.urls {
            for u in ch_urls {
                if url_seen.contains(u) {
                    continue;
                }
                url_seen.insert(u.clone());
                urls.push(u.clone());
            }
        }
        if urls.is_empty() {
            return;
        }
        slot.channels.push(LiveChannel {
            name: ch.name.clone(),
            group: ch.group.clone(),
            logo: ch.logo.clone(),
            tvg_id: ch.tvg_id.clone(),
            urls: Some(urls),
        });
        *total += 1;
    };
    if let Some(lists) = &lists {
        for list in lists {
            for ch in list {
                let mut ch = ch.clone();
                append_channel(&mut ch, &mut group_index, &mut url_seen, &mut groups, &mut total);
            }
        }
    }
    let out = format!("{{\"groups\":{},\"total\":{}}}", marshal_groups(&groups), total);
    Ok(serde_json::Value::String(out))
}
