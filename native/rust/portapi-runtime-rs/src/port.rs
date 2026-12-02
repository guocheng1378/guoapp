//! Rust port of `core/app_runtime.go` 纯函数集群：
//! flexDurationSeconds / nativeText / sanitizeSourceMirrorList / validSourceBaseURL。
//!
//! 桥接口径：四个导出均以 JSON 串入参。flexDurationSeconds 侧 Go 包装用
//! UseNumber + Decoder.Decode（数字保持字面量，json.Number.Float64 溢出报错
//! → 落空返回 0；解码失败返回 0，对应 go-compat parse_first）；nativeText
//! 侧 Go 包装用普通 Unmarshal（数字经 float64，溢出报 UnmarshalTypeError
//! 带字面量与路径——顶层 "Go value"、对象字段 "Go struct field .k"、数组
//! 元素 ".i" 无前缀，首错返回；下溢为 0 不报），解码错误以 "ERR:"+msg 普通
//! 返回（非 Rust error）；镜像表侧解码进 []interface {}（顶层错型
//! "Go value of type []interface {}"），出参 marshal 与 Go json.Marshal 一致
//! （HTML 转义、nil → "null"）；根地址校验用 go-compat url_parse（Go
//! net/url.Parse 语义，scheme 小写归一、host 非空判断）。

#![forbid(unsafe_code)]

use go_compat::gostruct::{check_any_number, err_top};
use go_compat::json::{Kind, Node, go_quote, parse, parse_first};
use go_compat::stdlib::{go_f64_to_i64, go_parse_f64, url_parse};
use serde_json::{Value, json};

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

/// float64 出参：JSON 无 NaN/Inf，按 wire 约定以 {"$num": …} 传递。
fn out_f64(x: f64) -> Value {
    if x.is_nan() {
        json!({"$num": "NaN"})
    } else if x.is_infinite() {
        json!({"$num": if x > 0.0 { "Infinity" } else { "-Infinity" }})
    } else if x == 0.0 && x.is_sign_negative() {
        json!({"$num": "-0"})
    } else {
        json!(x)
    }
}

// ---------- PortFlexDurationSeconds ----------

/// flexDurationSeconds：数字=秒；字符串支持 "1:05:30"/"45:12" 冒号分级与
/// 纯数字秒；无效返回 0。Go 侧 UseNumber 解码，数字保持字面量。
pub fn port_flex_duration_seconds(value_json: String) -> Result<Value, String> {
    let node = match parse_first(value_json.as_bytes()) {
        Ok(n) => n,
        // Decoder.Decode 失败（空输入/语法错）→ 包装返回 0
        Err(_) => return Ok(out_f64(0.0)),
    };
    Ok(out_f64(flex_duration_seconds(&node)))
}

/// flexDurationSeconds 本体（JSON 值视图）。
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

// ---------- PortNativeText ----------

/// nativeText（委托 provider.NativeText）：string → TrimSpace；map 按
/// url/src/cover/image/pic 键递归；数组递归；数字经 float64 截断为 int
/// （Go int(f) 溢出回绕，go_f64_to_i64）；其余 → ""。
pub fn port_native_text(value_json: String) -> Result<Value, String> {
    let node = match parse(value_json.as_bytes()) {
        Ok(n) => n,
        // 解码错误以 "ERR:"+msg 普通返回（与 Go 包装一致）
        Err(e) => return Ok(json!(format!("ERR:{e}"))),
    };
    // 顶层数字溢出：Go 报 "into Go value of type float64"（非字段路径）
    if node.kind == Kind::Number && node.num.is_infinite() {
        return Ok(json!(format!(
            "ERR:json: cannot unmarshal number {} into Go value of type float64",
            node.lit
        )));
    }
    // 嵌套数字溢出：对象字段 "Go struct field .k"、数组元素 ".i"（首错返回）
    if let Err(e) = check_any_number(&node, "", false) {
        return Ok(json!(format!("ERR:{e}")));
    }
    Ok(json!(native_text(&node)))
}

/// NativeText 本体（go-compat Node 视图）。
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

// ---------- PortSanitizeSourceMirrorList ----------

/// sanitizeSourceMirrorList：字符串、http/https 根地址、去重、上限 8；
/// 任一项非法即整体失败。出参 (marshal, ok)：失败时 marshal 为 "null"。
pub fn port_sanitize_source_mirror_list(list_json: String) -> Result<Value, String> {
    let node = match parse(list_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(json!([format!("ERR:{e}"), false])),
    };
    if node.kind != Kind::Array {
        // Go: null 解码进切片是 no-op（保持 nil，不报错）；其他顶层错型：
        // json: cannot unmarshal X into Go value of type []interface {}
        if node.kind != Kind::Null {
            return Ok(json!([
                format!("ERR:{}", err_top(&node, "[]interface {}")),
                false
            ]));
        }
    }
    // 元素解码进 interface{}：数字溢出报错（首错返回，路径 ".i" 无前缀）
    for (i, elem) in node.arr.iter().enumerate() {
        if let Err(e) = check_any_number(elem, &format!(".{i}"), true) {
            return Ok(json!([format!("ERR:{e}"), false]));
        }
    }
    let (out, ok) = sanitize_source_mirror_list(&node);
    Ok(json!([marshal_string_list(out.as_deref()), ok]))
}

/// sanitizeSourceMirrorList 本体：先规范化（去空白+去尾斜杠）再校验/判重。
fn sanitize_source_mirror_list(node: &Node) -> (Option<Vec<String>>, bool) {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for elem in &node.arr {
        if elem.kind != Kind::String {
            return (None, false);
        }
        let mut text = go_trim(&elem.str_val).to_string();
        // Go strings.TrimSuffix(text, "/")：只去一个尾斜杠
        if text.ends_with('/') {
            text.truncate(text.len() - 1);
        }
        if !valid_source_base_url(&text) {
            return (None, false);
        }
        if !seen.insert(text.clone()) {
            continue;
        }
        out.push(text);
    }
    if out.is_empty() || out.len() > 8 {
        return (None, false);
    }
    (Some(out), true)
}

/// Go json.Marshal([]string)：HTML 转义（go_quote），nil → "null"。
fn marshal_string_list(out: Option<&[String]>) -> String {
    let Some(list) = out else {
        return "null".to_string();
    };
    let mut s = String::from("[");
    for (i, v) in list.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&go_quote(v));
    }
    s.push(']');
    s
}

// ---------- PortValidSourceBaseURL ----------

/// validSourceBaseURL：url.Parse(TrimSpace(text)) 成功且 scheme 为
/// http/https 且 host 非空（Go net/url.Parse 语义，scheme 小写归一）。
pub fn port_valid_source_base_url(text: String) -> Result<Value, String> {
    Ok(json!(valid_source_base_url(&text)))
}

/// validSourceBaseURL 本体。
fn valid_source_base_url(text: &str) -> bool {
    match url_parse(go_trim(text)) {
        Ok(u) => (u.scheme == "http" || u.scheme == "https") && !u.host.is_empty(),
        Err(()) => false,
    }
}
