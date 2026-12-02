//! The Rust port of `core/app_suggestions.go`（nativeParseSuggestions）。
//!
//! 忠实模拟 Go json.Unmarshal 的语义：
//! - 顶层必须是对象，否则报「搜索联想暂不可用」；
//! - suggest_list 缺失/为 null 时尝试 data.suggest_list 回退；
//! - 列表为 null 或缺失返回空列表；元素必须是对象（Go 对不匹配类型报错）；
//! - name 去空格、去重、限 10 条、按字符数 ≤200 过滤。

#![forbid(unsafe_code)]

/// Go: nativeParseSuggestions —— 解析搜索联想响应体。
pub fn port_native_parse_suggestions(body: Vec<i64>) -> Result<Vec<String>, String> {
    let bytes: Vec<u8> = body.iter().map(|&b| b as u8).collect();
    let text = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        Err(_) => return Err("搜索联想暂不可用".to_string()),
    };
    // Go: json.Unmarshal(body, &map[string]json.RawMessage) —— 顶层必须为对象。
    let Ok(result) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text)
    else {
        return Err("搜索联想暂不可用".to_string());
    };
    let mut list: Option<serde_json::Value> = result.get("suggest_list").cloned();
    // Go: len(list)==0 时（RawMessage 缺失或空），尝试 data.suggest_list。
    // 注意：RawMessage 为 "null" 时 len!=0，不会走回退；缺失（键不存在）才回退。
    if list.as_ref().map(|v| v.is_null()).unwrap_or(true)
        && !result.contains_key("suggest_list")
        && let Some(data) = result.get("data")
        && let Ok(data) =
            serde_json::from_value::<serde_json::Map<String, serde_json::Value>>(data.clone())
    {
        list = data.get("suggest_list").cloned();
    }
    // Go: len(list)==0 || string(list)=="null" → 空列表。
    let Some(list) = list else {
        return Ok(Vec::new());
    };
    if list.is_null() {
        return Ok(Vec::new());
    }
    // Go: json.Unmarshal(list, &[]struct{Name string}) —— 必须是对象数组，
    // 元素非对象或 name 非字符串均报错。
    let entries = list
        .as_array()
        .ok_or_else(|| "搜索联想暂不可用".to_string())?;
    let mut names: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for entry in entries {
        let obj = entry
            .as_object()
            .ok_or_else(|| "搜索联想暂不可用".to_string())?;
        let name_value = obj
            .get("name")
            .ok_or_else(|| "搜索联想暂不可用".to_string())?;
        let name = name_value
            .as_str()
            .ok_or_else(|| "搜索联想暂不可用".to_string())?;
        let name = name.trim();
        if !name.is_empty() && !seen.contains(name) && name.chars().count() <= 200 {
            names.push(name.to_string());
            seen.insert(name.to_string());
            if names.len() == 10 {
                break;
            }
        }
    }
    Ok(names)
}
