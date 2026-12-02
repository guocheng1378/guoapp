//! Go map[string]any 访问对齐层：UseNumber 解码出的 any 世界里，
//! map 取值 / mapString / mapStringSlice 的方言（去空白、json.Number 字面量、
//! fmt.Sprint 元素渲染）。

use crate::gofmt::sprint_any;
use crate::json::{Kind, Node};

/// 对象取键（重复键 Go 后者覆盖前者 → 从后往前找）。
pub fn obj_get<'a>(node: &'a Node, key: &str) -> Option<&'a Node> {
    node.obj
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// Go: nestedMap —— 沿键链下钻对象；起点或任一层缺失 / 非对象返回 None。
pub fn nested_map<'a>(start: Option<&'a Node>, keys: &[&str]) -> Option<&'a Node> {
    let mut cur = start?;
    if cur.kind != Kind::Object {
        return None;
    }
    for key in keys {
        let next = obj_get(cur, key)?;
        if next.kind != Kind::Object {
            return None;
        }
        cur = next;
    }
    Some(cur)
}

/// Go: mapString —— 依次找第一个非空值：string 去空白非空返回；bool 转
/// "true"/"false"；数字（UseNumber → json.Number）返回字面量；其余跳过。
pub fn map_string(m: Option<&Node>, keys: &[&str]) -> String {
    let Some(node) = m else {
        return String::new();
    };
    if node.kind != Kind::Object {
        return String::new();
    }
    for key in keys {
        let Some(v) = obj_get(node, key) else {
            continue;
        };
        match v.kind {
            Kind::String => {
                let text = v.str_val.trim();
                if !text.is_empty() {
                    return text.to_string();
                }
            }
            Kind::Bool => {
                return if v.bool_val { "true" } else { "false" }.to_string();
            }
            Kind::Number => return v.lit.clone(),
            _ => {}
        }
    }
    String::new()
}

/// Go: mapStringSlice —— string 按逗号/斜杠/全角逗号/顿号拆分，[]any 逐元素
/// fmt.Sprint；去空白、去重、跳过空串。
pub fn map_string_slice(m: Option<&Node>, keys: &[&str]) -> Vec<String> {
    let Some(node) = m else {
        return Vec::new();
    };
    if node.kind != Kind::Object {
        return Vec::new();
    }
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let s = s.trim();
        if !s.is_empty() && !seen.iter().any(|x| x == s) {
            seen.push(s.to_string());
            out.push(s.to_string());
        }
    };
    for key in keys {
        let Some(v) = obj_get(node, key) else {
            continue;
        };
        match v.kind {
            Kind::String => {
                for part in v
                    .str_val
                    .split(|c: char| c == ',' || c == '/' || c == '，' || c == '、')
                {
                    add(part);
                }
            }
            Kind::Array => {
                for item in &v.arr {
                    add(&sprint_any(item));
                }
            }
            _ => {}
        }
    }
    out
}
