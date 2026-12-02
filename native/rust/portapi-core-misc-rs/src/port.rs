//! The Rust port of core 小函数合并单元（media_playlist.go / router_data.go /
//! recommendation_query.go / web_media_ua.go）。

#![forbid(unsafe_code)]

use go_compat::gostruct::marshal_any;
use go_compat::json::{Kind, Node, go_quote, parse, parse_first};
use go_compat::stdlib::{go_f64_to_i64, go_parse_f64};

/// Go: userAgent（config_defaults.go）——webMediaUserAgent 的恒定返回值。
const USER_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.6 Mobile/15E148 Safari/604.1";

// ---------- Go 辅助语义 ----------

/// Go map 取键语义：文档序后键覆盖前键（重复键取最后一次出现）。
fn obj_get<'a>(node: &'a Node, key: &str) -> Option<&'a Node> {
    node.obj
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// Go map 的 len：去重后的键数。
fn obj_len(node: &Node) -> usize {
    node.obj
        .iter()
        .enumerate()
        .filter(|(i, (k, _))| {
            !node.obj[..*i]
                .iter()
                .any(|(ek, _): &(String, Node)| ek == k)
        })
        .count()
}

/// Go json 错误文案里的类型名。
fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Null => "null",
        Kind::Bool => "bool",
        Kind::Number => "number",
        Kind::String => "string",
        Kind::Array => "array",
        Kind::Object => "object",
    }
}

/// Go json.Unmarshal 到 []string 的语义（Go 1.27 实测）：null → 空表（nil）；
/// 元素 null → 空串；顶层非数组报 "json: cannot unmarshal X into Go value of type []string"，
/// 元素错型报 "json: cannot unmarshal X into .i of type string"（首错返回）。
fn decode_string_slice(node: &Node) -> Result<Vec<String>, String> {
    match &node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => {
            let mut out = Vec::new();
            for (i, item) in node.arr.iter().enumerate() {
                match &item.kind {
                    Kind::Null => out.push(String::new()),
                    Kind::String => out.push(item.str_val.clone()),
                    other => {
                        return Err(format!(
                            "json: cannot unmarshal {} into .{} of type string",
                            kind_name(other),
                            i
                        ));
                    }
                }
            }
            Ok(out)
        }
        other => Err(format!(
            "json: cannot unmarshal {} into Go value of type []string",
            kind_name(other)
        )),
    }
}

/// Go json.Unmarshal 到 map[string]any 的顶层语义：null → None（nil map，不报错）；
/// 非对象报 "json: cannot unmarshal X into Go value of type map[string]interface {}"。
fn decode_string_map(node: &Node) -> Result<Option<&Node>, String> {
    match &node.kind {
        Kind::Null => Ok(None),
        Kind::Object => Ok(Some(node)),
        other => Err(format!(
            "json: cannot unmarshal {} into Go value of type map[string]interface {{}}",
            kind_name(other)
        )),
    }
}

/// UseNumber 视图的 marshal（json.Number 字面量直出）：对象键按字节序排序 +
/// go_quote HTML 转义，重复键后者覆盖。
fn marshal_lit(node: &Node) -> String {
    match &node.kind {
        Kind::Null => "null".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => node.lit.clone(),
        Kind::String => go_quote(&node.str_val),
        Kind::Array => format!(
            "[{}]",
            node.arr
                .iter()
                .map(marshal_lit)
                .collect::<Vec<_>>()
                .join(",")
        ),
        Kind::Object => {
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = marshal_lit(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let parts: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}:{}", go_quote(k), v))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

// ---------- 导出实现 ----------

/// Go m3u8Duration（media_playlist.go）：累加 #EXTINF 行时长（纳秒）。
pub fn port_m3u8_duration(raw: String) -> Result<i64, String> {
    let mut total: i64 = 0;
    for line in raw.split('\n') {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("#EXTINF:") else {
            continue;
        };
        let mut value = rest.trim();
        if let Some(comma) = value.find(',') {
            value = value[..comma].trim();
        }
        // Go strconv.ParseFloat：ErrRange（溢出/下溢）也返回值但 err != nil → 跳过；
        // NaN/±Inf 显式跳过。
        let Ok(seconds) = go_parse_f64(value) else {
            continue;
        };
        if seconds < 0.0 || seconds.is_nan() || seconds.is_infinite() {
            continue;
        }
        // time.Duration(seconds * float64(time.Second))：float→int64 amd64 截断语义，
        // 溢出得 i64::MIN；累加按 int64 环绕。
        total = total.wrapping_add(go_f64_to_i64(seconds * 1e9));
    }
    Ok(total)
}

/// Go nestedMap（router_data.go）：沿键链逐层取对象；任一层缺失/非对象返回 nil。
pub fn port_nested_map(v: String, keys: String) -> Result<String, String> {
    let node = match parse(v.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let key_node = match parse(keys.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let key_list = match decode_string_slice(&key_node) {
        Ok(k) => k,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    if node.kind != Kind::Object {
        return Ok("null".to_string());
    }
    let mut cur = &node;
    for key in &key_list {
        match obj_get(cur, key).filter(|n| n.kind == Kind::Object) {
            Some(next) => cur = next,
            None => return Ok("null".to_string()),
        }
    }
    Ok(marshal_any(cur))
}

/// Go routerLoaderMap（router_data.go）：先按 names 顺序精确命中 loaderData 下的
/// 非空对象；未命中再按前缀回退。真实实现遍历 map（Go 顺序随机），包装层按
/// 排序键取确定性口径，本实现同序对齐。
pub fn port_router_loader_map(data: String, names: String) -> Result<String, String> {
    let data_node = match parse(data.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    // Go 包装层先解码 data（map[string]any）再解码 names（[]string），错误顺序一致。
    let root = match decode_string_map(&data_node) {
        Ok(Some(n)) => n,
        Ok(None) => return Ok("null".to_string()),
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let name_node = match parse(names.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let name_list = match decode_string_slice(&name_node) {
        Ok(k) => k,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let loader = obj_get(root, "loaderData").filter(|n| n.kind == Kind::Object);

    // 精确命中：按 names 顺序，首个非空 map 胜出。
    for name in &name_list {
        if let Some(page) = loader
            .and_then(|l| obj_get(l, name))
            .filter(|n| n.kind == Kind::Object)
            && obj_len(page) > 0
        {
            return Ok(marshal_any(page));
        }
    }

    // 前缀回退：键按字节序排序（包装层确定性口径），值取最后出现。
    if let Some(loader_node) = loader {
        let mut entries: Vec<(&str, &Node)> = Vec::new();
        for (k, v) in &loader_node.obj {
            if let Some(existing) = entries.iter_mut().find(|(ek, _)| *ek == k) {
                existing.1 = v;
            } else {
                entries.push((k.as_str(), v));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(b.0));
        for (key, value) in &entries {
            for name in &name_list {
                let trimmed = name.strip_suffix('$').unwrap_or(name);
                if !trimmed.is_empty()
                    && key.starts_with(trimmed)
                    && value.kind == Kind::Object
                    && obj_len(value) > 0
                {
                    return Ok(marshal_any(value));
                }
            }
        }
    }
    Ok("null".to_string())
}

/// Go parseRouterData（router_data.go）：定位 `(?s)(?:window\.)?_ROUTER_DATA\s*=\s*`
/// （\s 为 ASCII [\t\n\f\r ]），其后按 Decoder.Decode + UseNumber 读首个值；
/// 顶层须为对象（null/其他类型/解析失败 → nil）。
pub fn port_parse_router_data(raw: String) -> Result<String, String> {
    let re = regex::Regex::new(r"(?:window\.)?_ROUTER_DATA[\t\n\x0c\r ]*=[\t\n\x0c\r ]*").unwrap();
    let Some(m) = re.find(&raw) else {
        return Ok("null".to_string());
    };
    let node = match parse_first(&raw.as_bytes()[m.end()..]) {
        Ok(n) => n,
        Err(_) => return Ok("null".to_string()),
    };
    match &node.kind {
        Kind::Object => Ok(marshal_lit(&node)),
        _ => Ok("null".to_string()),
    }
}

/// Go anyList（router_data.go）：数组直取；对象按 list/items/data 顺序递归，
/// 首个非空数组胜出。
fn any_list(node: &Node) -> Option<&Node> {
    match &node.kind {
        Kind::Array => Some(node),
        Kind::Object => {
            for key in ["list", "items", "data"] {
                if let Some(child) = obj_get(node, key)
                    && let Some(out) = any_list(child)
                    && !out.arr.is_empty()
                {
                    return Some(out);
                }
            }
            None
        }
        _ => None,
    }
}

/// Go anyList 包装：顶层空数组也是非 nil 切片 → "[]"；未命中 → "null"。
pub fn port_any_list(v: String) -> Result<String, String> {
    let node = match parse(v.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    match any_list(&node) {
        Some(out) => Ok(marshal_any(out)),
        None => Ok("null".to_string()),
    }
}

/// Go recommendationQuery.validate（recommendation_query.go）。
pub fn port_recommendation_validate(genre: String) -> Result<String, String> {
    if genre.trim().is_empty() {
        return Ok("ERR:推荐分类无效，请重新获取".to_string());
    }
    Ok("OK".to_string())
}

/// Go webMediaUserAgent（web_media_ua.go）：解析成功与否均返回核心层默认 UA 兜底
/// （原实现解析后弃用结果）。
pub fn port_web_media_user_agent(address: String) -> Result<String, String> {
    let _ = address;
    Ok(USER_AGENT.to_string())
}
