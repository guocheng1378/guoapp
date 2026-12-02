//! Go net/http / net/textproto 头部语义的最小对齐层。
//!
//! 覆盖迁移单元用到的三块方言行为（Go 1.27 实测口径）：
//! - `json.Unmarshal` 到 `http.Header`（map[string][]string）的错误文案与
//!   null 值仍建条目的语义；
//! - `textproto.CanonicalMIMEHeaderKey` 的 tchar 校验与连字符分词大小写；
//! - `http.Header.Get` 的规范化键精确查找。

use crate::json::{Kind, Node};

/// http.Header 的 Rust 视图：文档序键值对，值 None 表示 nil 切片（JSON 输出 null）。
pub type HeaderMap = Vec<(String, Option<Vec<String>>)>;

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

/// map 赋值语义：同键覆盖，保持首次插入位置。
pub fn set_entry(map: &mut HeaderMap, key: String, value: Option<Vec<String>>) {
    if let Some(entry) = map.iter_mut().find(|(k, _)| *k == key) {
        entry.1 = value;
    } else {
        map.push((key, value));
    }
}

/// json.Unmarshal 到 http.Header 的语义（Go 1.27 实测）：
/// null → nil map；顶层非对象报 "…into Go value of type http.Header"；
/// 值非数组报 "…into Go struct field Header.<key> of type []string"；
/// 数组元素非字符串报 "…into Header.<key>.<i> of type string"；首错返回。
pub fn decode_http_header(node: &Node) -> Result<HeaderMap, String> {
    match &node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Object => {
            let mut out: HeaderMap = Vec::new();
            let mut first_err: Option<String> = None;
            for (key, value) in &node.obj {
                match &value.kind {
                    Kind::Null => {
                        // map 条目仍会创建，值为 nil 切片。
                        set_entry(&mut out, key.clone(), None);
                    }
                    Kind::Array => {
                        let mut vals: Vec<String> = Vec::new();
                        for (i, item) in value.arr.iter().enumerate() {
                            match &item.kind {
                                Kind::Null => vals.push(String::new()),
                                Kind::String => vals.push(item.str_val.clone()),
                                other => {
                                    if first_err.is_none() {
                                        first_err = Some(format!(
                                            "json: cannot unmarshal {} into Header.{}.{} of type string",
                                            kind_name(other),
                                            key,
                                            i
                                        ));
                                    }
                                    break;
                                }
                            }
                        }
                        set_entry(&mut out, key.clone(), Some(vals));
                    }
                    other => {
                        if first_err.is_none() {
                            first_err = Some(format!(
                                "json: cannot unmarshal {} into Go struct field Header.{} of type []string",
                                kind_name(other),
                                key
                            ));
                        }
                        set_entry(&mut out, key.clone(), None);
                    }
                }
            }
            if let Some(e) = first_err {
                return Err(e);
            }
            Ok(out)
        }
        other => Err(format!(
            "json: cannot unmarshal {} into Go value of type http.Header",
            kind_name(other)
        )),
    }
}

/// textproto 合法 header 键字节（RFC 7230 tchar 子集，Go 同名函数口径）。
fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_'
                | b'`' | b'|' | b'~'
        )
}

/// textproto.CanonicalMIMEHeaderKey：合法 tchar 字节才规范化
/// （连字符分词首字母大写、其余小写）；含非法字节原样返回。
pub fn canonical_mime_header_key(s: &str) -> String {
    let bytes = s.as_bytes();
    for &b in bytes {
        if !is_tchar(b) {
            return s.to_string();
        }
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut upper = true;
    for &b in bytes {
        let c = if upper {
            b.to_ascii_uppercase()
        } else {
            b.to_ascii_lowercase()
        };
        out.push(c);
        upper = c == b'-';
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// http.Header.Get：规范化键查找，取首值；缺失/nil/空 → ""。
pub fn header_get(map: &HeaderMap, key: &str) -> String {
    let canon = canonical_mime_header_key(key);
    for (k, v) in map.iter().rev() {
        if *k == canon {
            return v
                .as_ref()
                .and_then(|vals| vals.first().cloned())
                .unwrap_or_default();
        }
    }
    String::new()
}
