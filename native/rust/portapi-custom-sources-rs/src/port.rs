//! The Rust port of core 自定义站源校验集群（custom_sources.go）。
//!
//! 不迁：provider 注册副作用（差量以 unregister 列表交回调用方）、
//! goja.Compile 脚本语法校验（桥接层注入 scriptValid 结果）。

#![forbid(unsafe_code)]

use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{equal_fold, url_parse};
use portapi_xbpq_rs::port::port_parse_xbpq_rule;

use std::collections::BTreeMap;

/// customSourceLimit：自定义源总数上限。
const CUSTOM_SOURCE_LIMIT: usize = 16;

/// customSourceMaxBytes：XBPQ 规则/脚本大小上限（256KB，按字节）。
const CUSTOM_SOURCE_MAX_BYTES: usize = 256 * 1024;

/// 校验后的单条自定义源。
struct CustomSpec {
    id: String,
    name: String,
    base: String,
    category: String,
    type_id: String,
    headers: Option<Vec<(String, String)>>,
    rule: String,
    script: String,
}

/// 对象字段查找：缺失返回 None；JSON null 返回 Some(Null 节点)。
fn obj_get<'a>(node: &'a Node, key: &str) -> Option<&'a Node> {
    node.obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Go strings.TrimSpace 对齐（Unicode 空白）。
fn trim_space(s: &str) -> &str {
    s.trim()
}

/// sanitizeCustomSourceName：剔除控制字符（<0x20 与 0x7f）后 TrimSpace。
fn sanitize_custom_source_name(text: &str) -> String {
    let mut out = String::new();
    for r in text.chars() {
        if r < '\u{20}' || r == '\u{7f}' {
            continue;
        }
        out.push(r);
    }
    out.trim().to_string()
}

/// validSourceBaseURL：TrimSpace 后解析，http/https scheme + 非空 host。
fn valid_source_base_url(text: &str) -> bool {
    match url_parse(text.trim()) {
        Ok(p) => (p.scheme == "http" || p.scheme == "https") && !p.host.is_empty(),
        Err(()) => false,
    }
}

/// normalizeCustomSourceBase：把完整 CMS 接口地址归一化为站点根地址
/// （保留子目录前缀，切掉 api.php 及其后的接口段）。
fn normalize_custom_source_base(raw: &str) -> String {
    let text = trim_space(raw);
    let parsed = match url_parse(text) {
        Ok(p) => p,
        Err(()) => return text.to_string(),
    };
    if (parsed.scheme != "http" && parsed.scheme != "https") || parsed.host.is_empty() {
        return text.to_string();
    }
    // Go strings.Split(strings.Trim(u.Path, "/"), "/")：空串切出 [""]。
    let path = String::from_utf8_lossy(&parsed.path).to_string();
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let mut cut: isize = -1;
    for (i, part) in parts.iter().enumerate() {
        if equal_fold(part, "api.php") {
            cut = i as isize;
            break;
        }
    }
    if cut < 0 {
        for i in 0..parts.len().saturating_sub(1) {
            if equal_fold(parts[i], "provide") && equal_fold(parts[i + 1], "vod") {
                cut = i as isize;
                break;
            }
        }
    }
    let kept: Vec<&str> = if cut >= 0 {
        parts[..cut as usize].to_vec()
    } else {
        parts
    };
    let joined = if !kept.is_empty() && !kept[0].is_empty() {
        format!("/{}", kept.join("/"))
    } else {
        String::new()
    };
    format!(
        "{}://{}{}",
        parsed.scheme,
        String::from_utf8_lossy(&parsed.host),
        joined
    )
}

/// parseCustomSourceHeaders：最多 8 条、键只含字母数字与短横线、值不含
/// CRLF、禁止覆盖 Host/Content-Length。桥接口径：按键排序遍历，归一化
/// 同键冲突时排序末位胜出。返回 None 表示 nil map（输出 null）。
fn parse_custom_source_headers(raw: Option<&Node>) -> Result<Option<Vec<(String, String)>>, ()> {
    let node = match raw {
        None => return Ok(None),
        Some(n) => n,
    };
    // JSON null 与字段缺失在 Go 里同为 nil interface → (nil, true)。
    if node.kind == Kind::Null {
        return Ok(None);
    }
    if node.kind != Kind::Object || node.obj.len() > 8 {
        return Err(());
    }
    let mut entries: Vec<(&String, &Node)> = node.obj.iter().map(|(k, v)| (k, v)).collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in entries {
        let name = key.trim();
        let text = match &value.kind {
            Kind::String => value.str_val.trim().to_string(),
            _ => return Err(()),
        };
        if name.is_empty()
            || text.is_empty()
            || name.len() > 64
            || text.len() > 512
            || name.contains('\r')
            || name.contains('\n')
            || text.contains('\r')
            || text.contains('\n')
        {
            return Err(());
        }
        for r in name.chars() {
            let valid =
                r.is_ascii_uppercase() || r.is_ascii_lowercase() || r.is_ascii_digit() || r == '-';
            if !valid {
                return Err(());
            }
        }
        let lower = name.to_lowercase();
        if lower == "host" || lower == "content-length" {
            return Err(());
        }
        if let Some(slot) = out.iter_mut().find(|(k, _)| k == name) {
            slot.1 = text;
        } else {
            out.push((name.to_string(), text));
        }
    }
    if out.is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

/// headers 的 JSON 输出：None → null；Some → 键排序对象。
fn headers_json(headers: &Option<Vec<(String, String)>>) -> String {
    match headers {
        None => "null".to_string(),
        Some(entries) => {
            let sorted: BTreeMap<&String, &String> = entries.iter().map(|(k, v)| (k, v)).collect();
            let parts: Vec<String> = sorted
                .iter()
                .map(|(k, v)| format!("{}:{}", go_quote(k), go_quote(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

/// parseCustomSourceSpec：校验单条自定义源。builtins 替代 SpecOf 注册表
/// 查询（内置源 ID 命中即拒绝）；script_syntax_ok 承载 goja.Compile 结果。
fn parse_custom_source_spec(
    raw: &Node,
    builtins: &[String],
    script_syntax_ok: bool,
) -> Option<CustomSpec> {
    if raw.kind != Kind::Object {
        return None;
    }
    let id_node = obj_get(raw, "id")?;
    let id = match &id_node.kind {
        Kind::String => trim_space(&id_node.str_val).to_lowercase(),
        _ => return None,
    };
    if !regex::Regex::new(r"^custom-[a-z0-9]{4,40}$")
        .unwrap()
        .is_match(&id)
    {
        return None;
    }
    // 防御性复检（SpecOf 口径）：内置源 ID 不可被自定义源覆盖。
    if builtins.contains(&id) {
        return None;
    }
    let name_node = obj_get(raw, "name")?;
    let name = match &name_node.kind {
        Kind::String => sanitize_custom_source_name(&name_node.str_val),
        _ => return None,
    };
    if name.is_empty() || name.chars().count() > 32 {
        return None;
    }
    let url_node = obj_get(raw, "url")?;
    let base = match &url_node.kind {
        Kind::String => normalize_custom_source_base(&url_node.str_val),
        _ => return None,
    };
    if !valid_source_base_url(&base) {
        return None;
    }
    let mut category = "shortDrama".to_string();
    if let Some(raw_category) = obj_get(raw, "category")
        && raw_category.kind != Kind::Null
    {
        let text = match &raw_category.kind {
            Kind::String => trim_space(&raw_category.str_val).to_string(),
            _ => return None,
        };
        match text.as_str() {
            "shortDrama" | "video" | "adult" => category = text,
            _ => return None,
        }
    }
    let mut type_id = String::new();
    if let Some(raw_type) = obj_get(raw, "typeId")
        && raw_type.kind != Kind::Null
    {
        let text = match &raw_type.kind {
            Kind::String => trim_space(&raw_type.str_val).to_string(),
            _ => return None,
        };
        if !regex::Regex::new(r"^[0-9A-Za-z_-]{0,32}$")
            .unwrap()
            .is_match(&text)
        {
            return None;
        }
        type_id = text;
    }
    let headers = parse_custom_source_headers(obj_get(raw, "headers")).ok()?;
    let mut rule = String::new();
    if let Some(raw_rule) = obj_get(raw, "rule")
        && raw_rule.kind != Kind::Null
    {
        let text = match &raw_rule.kind {
            Kind::String => trim_space(&raw_rule.str_val).to_string(),
            _ => return None,
        };
        if !text.is_empty() {
            if text.len() > CUSTOM_SOURCE_MAX_BYTES {
                return None;
            }
            // parseXBPQRule 复用第 16 单元移植（信封 {"ok":...}，只取 ok 位）。
            let ok = port_parse_xbpq_rule(text.clone())
                .ok()
                .and_then(|out| parse(out.as_bytes()).ok())
                .map(|n| {
                    obj_get(&n, "ok")
                        .map(|v| v.kind == Kind::Bool && v.bool_val)
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if !ok {
                return None;
            }
            rule = text;
        }
    }
    let mut script = String::new();
    if let Some(raw_script) = obj_get(raw, "script")
        && raw_script.kind != Kind::Null
    {
        let text = match &raw_script.kind {
            Kind::String => trim_space(&raw_script.str_val).to_string(),
            _ => return None,
        };
        if !text.is_empty() {
            if text.len() > CUSTOM_SOURCE_MAX_BYTES {
                return None;
            }
            // goja.Compile 语法校验由桥接层完成，此处只消费注入结果。
            if !script_syntax_ok {
                return None;
            }
            script = text;
        }
    }
    if !rule.is_empty() && !script.is_empty() {
        return None;
    }
    Some(CustomSpec {
        id,
        name,
        base,
        category,
        type_id,
        headers,
        rule,
        script,
    })
}

/// spec 的 JSON 信封输出。
fn spec_envelope(spec: Option<CustomSpec>) -> String {
    let spec = match spec {
        Some(s) => s,
        None => return "{\"ok\":false}".to_string(),
    };
    format!(
        "{{\"ok\":true,\"id\":{},\"name\":{},\"base\":{},\"category\":{},\"typeId\":{},\"headers\":{},\"rule\":{},\"script\":{}}}",
        go_quote(&spec.id),
        go_quote(&spec.name),
        go_quote(&spec.base),
        go_quote(&spec.category),
        go_quote(&spec.type_id),
        headers_json(&spec.headers),
        go_quote(&spec.rule),
        go_quote(&spec.script)
    )
}

/// 整体成败口径的字符串数组解码：任一元素非字符串即整体为空（丢弃部分结果）。
fn decode_strings(raw: &str) -> Vec<String> {
    match parse(raw.as_bytes()) {
        Ok(n) if n.kind == Kind::Array && n.arr.iter().all(|i| i.kind == Kind::String) => {
            n.arr.iter().map(|i| i.str_val.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// 整体成败口径的布尔数组解码：失败返回空表。
fn decode_bools(raw: &str) -> Vec<bool> {
    parse(raw.as_bytes())
        .ok()
        .filter(|n| n.kind == Kind::Array && n.arr.iter().all(|i| i.kind == Kind::Bool))
        .map(|n| n.arr.iter().map(|i| i.bool_val).collect::<Vec<bool>>())
        .unwrap_or_default()
}

/// 字符串数组的 JSON 输出（非 nil 语义，空表 → []）。
fn string_array_json(values: &[String]) -> String {
    let parts: Vec<String> = values.iter().map(|s| go_quote(s)).collect();
    format!("[{}]", parts.join(","))
}

// ---------- 导出实现 ----------

/// Port of `PortSanitizeCustomSourceName` (`core/portapi_custom_sources.go:176`).
pub fn port_sanitize_custom_source_name(text: String) -> Result<String, String> {
    Ok(sanitize_custom_source_name(&text))
}

/// Port of `PortNormalizeCustomSourceBase` (`core/portapi_custom_sources.go:180`).
pub fn port_normalize_custom_source_base(raw: String) -> Result<String, String> {
    Ok(normalize_custom_source_base(&raw))
}

/// Port of `PortParseCustomSourceHeaders` (`core/portapi_custom_sources.go:184`).
pub fn port_parse_custom_source_headers(raw: String) -> Result<String, String> {
    let decoded = match parse(raw.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("{\"ok\":false,\"headers\":null}".to_string()),
    };
    match parse_custom_source_headers(Some(&decoded)) {
        Ok(headers) => Ok(format!(
            "{{\"ok\":true,\"headers\":{}}}",
            headers_json(&headers)
        )),
        Err(()) => Ok("{\"ok\":false,\"headers\":null}".to_string()),
    }
}

/// Port of `PortParseCustomSourceSpec` (`core/portapi_custom_sources.go:194`).
pub fn port_parse_custom_source_spec(
    raw: String,
    builtin_ids: String,
    script_valid: String,
) -> Result<String, String> {
    let decoded = match parse(raw.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("{\"ok\":false}".to_string()),
    };
    let builtins = decode_strings(&builtin_ids);
    let spec = parse_custom_source_spec(&decoded, &builtins, script_valid == "true");
    Ok(spec_envelope(spec))
}

/// Port of `PortApplyCustomSources` (`core/portapi_custom_sources.go:203`).
pub fn port_apply_custom_sources(
    list: String,
    registered_ids: String,
    builtin_ids: String,
    script_valid: String,
) -> Result<String, String> {
    let decoded = match parse(list.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("ERR:自定义源列表解码失败".to_string()),
    };
    if decoded.kind != Kind::Array {
        return Ok("ERR:自定义源列表解码失败".to_string());
    }
    let registered = decode_strings(&registered_ids);
    let builtins = decode_strings(&builtin_ids);
    let script_ok = decode_bools(&script_valid);
    if decoded.arr.len() > CUSTOM_SOURCE_LIMIT {
        return Ok("ERR:自定义源超过上限 16".to_string());
    }
    let mut specs: Vec<CustomSpec> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (i, raw) in decoded.arr.iter().enumerate() {
        let script_syntax_ok = script_ok.get(i).copied().unwrap_or(false);
        let spec = match parse_custom_source_spec(raw, &builtins, script_syntax_ok) {
            Some(s) => s,
            None => return Ok("ERR:自定义源条目非法".to_string()),
        };
        if seen.contains(&spec.id) {
            return Ok(format!("ERR:自定义源 ID 重复: {}", spec.id));
        }
        seen.push(spec.id.clone());
        specs.push(spec);
    }
    let unregister: Vec<String> = registered
        .iter()
        .filter(|id| !seen.contains(id))
        .cloned()
        .collect();
    let ids: Vec<String> = specs.iter().map(|s| s.id.clone()).collect();
    Ok(format!(
        "{{\"ids\":{},\"unregister\":{}}}",
        string_array_json(&ids),
        // nil 切片语义：无注销项输出 null。
        if unregister.is_empty() {
            "null".to_string()
        } else {
            string_array_json(&unregister)
        }
    ))
}
