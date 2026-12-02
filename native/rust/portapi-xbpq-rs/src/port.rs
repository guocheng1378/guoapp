//! The Rust port of `core/portapi_xbpq.go`（XBPQ 规则引擎纯函数集群）。
//!
//! 移植范围：provider_xbpq.go 的规则解析、请求头、截取引擎、URL 组装，
//! provider_xbpq_json.go 的 JSON 路径取值，provider_xbpq_template.go 的模板家族，
//! 以及 provider_xbpq_maccms.go 的 maccmsSourceIDFromURL / maccmsNormalizePlaybackURL /
//! maccmsDecodeUnicode。p:/jsoup: 选择器（DOM）不迁，包装层返回空串。
//!
//! 桥接确定序：Go map 遍历无序，凡桥接口径注明「按键排序」的位置
//! （collect / HeaderValue / JSONField / LookupFold / RenderURL values）
//! Rust 侧统一按字节序排序遍历。

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::OnceLock;

use go_compat::gocover::{query_get, query_unescape};
use go_compat::gostruct::marshal_any;
use go_compat::json::{Kind, Node, go_quote, parse as go_parse};
use go_compat::stdlib::{GoUrl, Mode, url_parse};
use go_compat::stdlib::{escape, resolve_reference};
use regex::Regex;

/// Go provider.UserAgent（duanjuUserAgent 的取值）。
const DUANJU_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Go customSourceMaxBytes。
const CUSTOM_SOURCE_MAX_BYTES: usize = 256 * 1024;

// ---------- 固定正则（与 Go 侧逐条对齐；\s → Go 的 ASCII [\t\n\f\r ]） ----------

fn long_text_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?s)@long-text:[\t\n\f\r ]*"((?:[^"\\]|\\.)*)"[\t\n\f\r ]*;?[\t\n\f\r ]*$"#)
            .unwrap()
    })
}

fn trailing_comma_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r",[\t\n\f\r ]*([}\]])").unwrap())
}

fn modifier_keyword_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(包含|不包含|替换|序号|含序号|截右|右截|排序)$").unwrap())
}

fn tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<[^>]*>").unwrap())
}

fn category_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_/-]{0,79}$").unwrap())
}

fn empty_path_segment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"/[a-zA-Z][a-zA-Z0-9_]*//").unwrap())
}

fn empty_tail_segment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"/[a-zA-Z][a-zA-Z0-9_]*/(\.[a-zA-Z]{2,5}(?:\?|$))").unwrap())
}

fn numeric_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[1-9][0-9]{0,17}$").unwrap())
}

fn maccms_detail_path_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)/(?:voddetail|detail|show|vod|drama|movie|tv)/([0-9]+)(?:[-./]|$)")
            .unwrap()
    })
}

fn maccms_detail_glued_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)/(?:voddetail|detail|show|vod|drama|movie|tv|xs|vs)([1-9][0-9]{0,17})(?:[-./]|$)",
        )
        .unwrap()
    })
}

fn unicode_escape_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\\?u([0-9a-fA-F]{4})").unwrap())
}

// ---------- 基础兼容函数 ----------

/// Go strconv.Atoi：严格十进制整数，可带 +/-，溢出报错。
fn go_atoi(s: &str) -> Result<i64, ()> {
    let b = s.as_bytes();
    if b.is_empty() {
        return Err(());
    }
    let mut i = 0usize;
    let neg = b[0] == b'-';
    if b[0] == b'+' || b[0] == b'-' {
        i = 1;
    }
    if i >= b.len() {
        return Err(());
    }
    let mut acc: i128 = 0;
    for &c in &b[i..] {
        if !c.is_ascii_digit() {
            return Err(());
        }
        acc = acc * 10 + (c - b'0') as i128;
        if acc > (i64::MAX as i128) + 1 {
            return Err(());
        }
    }
    if neg {
        if acc > (i64::MAX as i128) + 1 {
            return Err(());
        }
        Ok((-acc) as i64)
    } else {
        if acc > i64::MAX as i128 {
            return Err(());
        }
        Ok(acc as i64)
    }
}

/// Go strconv.FormatFloat(f, 'f', -1, 64)：最短往返定点表示。
fn format_float_f(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f == f64::INFINITY {
        return "+Inf".to_string();
    }
    if f == f64::NEG_INFINITY {
        return "-Inf".to_string();
    }
    format!("{f}")
}

/// Go url.QueryEscape：空格→+，unreserved 保留，其余 %XX 大写。
fn query_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Go strings.EqualFold 的近似实现（ASCII 精确；非 ASCII 用简单大小写映射）。
fn equal_fold(a: &str, b: &str) -> bool {
    let mut ai = a.chars();
    let mut bi = b.chars();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                if x == y {
                    continue;
                }
                if x.is_ascii() && y.is_ascii() {
                    if x.eq_ignore_ascii_case(&y) {
                        continue;
                    }
                    return false;
                }
                let xl: Vec<char> = x.to_lowercase().collect();
                let yl: Vec<char> = y.to_lowercase().collect();
                if xl.len() == 1 && yl.len() == 1 && xl[0] == yl[0] {
                    continue;
                }
                let xu: Vec<char> = x.to_uppercase().collect();
                let yu: Vec<char> = y.to_uppercase().collect();
                if xu.len() == 1 && yu.len() == 1 && xu[0] == yu[0] {
                    continue;
                }
                return false;
            }
            _ => return false,
        }
    }
}

/// 逐非法字节替换 U+FFFD（对齐 Go json.Marshal / regexp 的边界行为）。
fn lossy_bytes(bytes: &[u8]) -> String {
    lossy_with_map(bytes).0
}

/// 逐字节解码并返回每个输出字符对应的原始字节偏移。
fn lossy_with_map(bytes: &[u8]) -> (String, Vec<usize>) {
    let mut out = String::new();
    let mut map = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        map.push(i);
        let b = bytes[i];
        if b < 0x80 {
            out.push(b as char);
            i += 1;
            continue;
        }
        let seq = match b {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 0,
        };
        if seq > 0
            && i + seq <= bytes.len()
            && let Ok(s) = std::str::from_utf8(&bytes[i..i + seq])
        {
            out.push_str(s);
            i += seq;
        } else {
            out.push('\u{FFFD}');
            i += 1;
        }
    }
    (out, map)
}

/// 把子串坐标里的字节偏移映射回原始字节偏移。
fn map_back(sub: &str, orig: &[usize], b: usize, total: usize) -> usize {
    if b == sub.len() {
        return total;
    }
    for (ci, (ob, _)) in sub.char_indices().enumerate() {
        if ob == b {
            return orig[ci];
        }
    }
    total
}

/// Go 风格按字节区间切片：非法边界逐字节替换 U+FFFD。
fn slice_bytes(s: &str, start: usize, end: usize) -> String {
    let bytes = s.as_bytes();
    let end = end.min(bytes.len());
    let start = start.min(end);
    lossy_bytes(&bytes[start..end])
}

/// 字节序列里的子串查找（Go strings.Index 的字节语义）。
fn byte_find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Go strings.NewReplacer：单趟扫描，每个位置按参数序取首个命中的模式。
fn replacer(pairs: &[(&str, &str)], s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = false;
        for (pat, rep) in pairs {
            if bytes[i..].starts_with(pat.as_bytes()) {
                out.push_str(rep);
                i += pat.len();
                matched = true;
                break;
            }
        }
        if !matched {
            let ch_len = utf8_char_len(bytes[i]);
            let end = (i + ch_len).min(bytes.len());
            out.push_str(&s[i..end]);
            i = end;
        }
    }
    out
}

fn utf8_char_len(b: u8) -> usize {
    match b {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// Go strings.Fields：按 Unicode 空白切分。
fn go_fields(s: &str) -> Vec<String> {
    s.split_whitespace().map(|s| s.to_string()).collect()
}

/// Go strings.FieldsFunc(s, r=='\n'||r=='\t')。
fn fields_func_nt(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch == '\n' || ch == '\t' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Go strings.TrimLeft(value, cutset)。
fn trim_left_cutset(s: &str, cutset: &str) -> String {
    s.trim_start_matches(|c| cutset.contains(c)).to_string()
}

/// Go strings.Trim(s, cutset)。
fn trim_cutset(s: &str, cutset: &str) -> String {
    s.trim_matches(|c| cutset.contains(c)).to_string()
}

/// Go http.CanonicalHeaderKey（textproto.CanonicalMIMEHeaderKey）。
fn canonical_header_key(name: &str) -> String {
    for &b in name.as_bytes() {
        if !is_token_byte(b) {
            return name.to_string();
        }
    }
    let mut out = String::with_capacity(name.len());
    let mut upper = true;
    for &b in name.as_bytes() {
        if upper && b.is_ascii_alphabetic() {
            out.push((b as char).to_ascii_uppercase());
        } else {
            out.push((b as char).to_ascii_lowercase());
        }
        upper = b == b'-';
    }
    out
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

/// Go strings.ToLower 的简单逐 rune 小写映射。
fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

// ---------- JSON 解码辅助（Go encoding/json 语义） ----------

/// 对象键去重（后者覆盖，Go map 语义）。
fn dedup_obj(node: &Node) -> Vec<(String, Node)> {
    let mut entries: Vec<(String, Node)> = Vec::new();
    for (k, v) in &node.obj {
        if let Some(e) = entries.iter_mut().find(|(ek, _)| ek == k) {
            e.1 = v.clone();
        } else {
            entries.push((k.clone(), v.clone()));
        }
    }
    entries
}

/// map[string]string 严格解码：非法值整体报错。
fn decode_string_map_strict(node: &Node) -> Result<BTreeMap<String, String>, ()> {
    let mut out = BTreeMap::new();
    match node.kind {
        Kind::Null => Ok(out),
        Kind::Object => {
            for (k, v) in &node.obj {
                match v.kind {
                    Kind::String => {
                        out.insert(k.clone(), v.str_val.clone());
                    }
                    Kind::Null => {
                        out.insert(k.clone(), String::new());
                    }
                    _ => return Err(()),
                }
            }
            Ok(out)
        }
        _ => Err(()),
    }
}

/// map[string]string 宽松解码（Go Unmarshal 出错时保留已解出的键）。
fn decode_string_map_lenient(node: &Node) -> BTreeMap<String, String> {
    decode_string_map_strict(node).unwrap_or_default()
}

/// []string 严格解码：null → None；非法元素整体报错。
fn decode_string_vec_strict(node: &Node) -> Result<Option<Vec<String>>, ()> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::Array => {
            let mut out = Vec::new();
            for v in &node.arr {
                match v.kind {
                    Kind::String => out.push(v.str_val.clone()),
                    Kind::Null => {}
                    _ => return Err(()),
                }
            }
            Ok(Some(out))
        }
        _ => Err(()),
    }
}

/// []string 宽松解码（Go Unmarshal 出错时保留已解出的元素）。
fn decode_string_vec_lenient(node: &Node) -> Vec<String> {
    match node.kind {
        Kind::Array => {
            let mut out = Vec::new();
            for v in &node.arr {
                if v.kind == Kind::String {
                    out.push(v.str_val.clone());
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// 从规则 JSON 解出 fields map；解析失败返回 None（Go ok=false）。
fn decode_rule_fields(rule_json: &str) -> Option<BTreeMap<String, String>> {
    let node = go_parse(rule_json.as_bytes()).ok()?;
    match node.kind {
        // 顶层 null：Go Unmarshal 对 null 无操作，Fields 保持 nil 但不报错。
        Kind::Null => Some(BTreeMap::new()),
        Kind::Object => {
            let entries = dedup_obj(&node);
            // Go 结构体字段匹配：先精确后大小写折叠。
            let field_node = entries
                .iter()
                .find(|(k, _)| k == "fields")
                .or_else(|| entries.iter().find(|(k, _)| equal_fold(k, "fields")))
                .map(|(_, v)| v)?;
            match field_node.kind {
                Kind::Null => Some(BTreeMap::new()),
                Kind::Object => decode_string_map_strict(field_node).ok(),
                _ => None,
            }
        }
        _ => None,
    }
}

// ---------- 桥接影子结构与序列化 ----------

#[derive(Clone, Debug, Default)]
struct Step {
    start: String,
    end: String,
    contains: Option<Vec<String>>,
    not_contains: Option<Vec<String>>,
    replaces: Option<Vec<(String, String)>>,
    order: Option<Vec<String>>,
    index: i64,
}

fn step_contains(s: &Step) -> &[String] {
    s.contains.as_deref().unwrap_or(&[])
}

fn step_not_contains(s: &Step) -> &[String] {
    s.not_contains.as_deref().unwrap_or(&[])
}

fn step_replaces(s: &Step) -> &[(String, String)] {
    s.replaces.as_deref().unwrap_or(&[])
}

fn step_order(s: &Step) -> &[String] {
    s.order.as_deref().unwrap_or(&[])
}

/// Go append 语义：源为空时目标保持 nil。
fn append_vec(dst: &mut Option<Vec<String>>, src: Option<Vec<String>>) {
    if let Some(items) = src
        && !items.is_empty()
    {
        dst.get_or_insert_with(Vec::new).extend(items);
    }
}

fn append_replaces(dst: &mut Option<Vec<(String, String)>>, src: Option<Vec<(String, String)>>) {
    if let Some(items) = src
        && !items.is_empty()
    {
        dst.get_or_insert_with(Vec::new).extend(items);
    }
}

fn marshal_string_vec(v: Option<&[String]>) -> String {
    match v {
        None => "null".to_string(),
        Some(items) => {
            let parts: Vec<String> = items.iter().map(|s| go_quote(s)).collect();
            format!("[{}]", parts.join(","))
        }
    }
}

fn marshal_string_map(m: &BTreeMap<String, String>) -> String {
    let parts: Vec<String> = m
        .iter()
        .map(|(k, v)| format!("{}:{}", go_quote(k), go_quote(v)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

fn marshal_step(s: &Step) -> String {
    let contains = match &s.contains {
        None => "null".to_string(),
        Some(v) => marshal_string_vec(Some(v)),
    };
    let not_contains = match &s.not_contains {
        None => "null".to_string(),
        Some(v) => marshal_string_vec(Some(v)),
    };
    let replaces = match &s.replaces {
        None => "null".to_string(),
        Some(v) => {
            let parts: Vec<String> = v
                .iter()
                .map(|(a, b)| format!("[{},{}]", go_quote(a), go_quote(b)))
                .collect();
            format!("[{}]", parts.join(","))
        }
    };
    let order = match &s.order {
        None => "null".to_string(),
        Some(v) => marshal_string_vec(Some(v)),
    };
    format!(
        "{{\"start\":{},\"end\":{},\"contains\":{},\"notContains\":{},\"replaces\":{},\"order\":{},\"index\":{}}}",
        go_quote(&s.start),
        go_quote(&s.end),
        contains,
        not_contains,
        replaces,
        order,
        s.index
    )
}

fn marshal_steps(steps: Option<&[Step]>) -> String {
    match steps {
        None => "null".to_string(),
        Some(list) => {
            let parts: Vec<String> = list.iter().map(marshal_step).collect();
            format!("[{}]", parts.join(","))
        }
    }
}

/// portXbpqDecodeSteps：解码失败返回空（Go nil）。
fn decode_steps(node: &Node) -> Vec<Step> {
    let arr = match node.kind {
        Kind::Null => return Vec::new(),
        Kind::Array => &node.arr,
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for elem in arr {
        let step = match decode_step(elem) {
            Some(s) => s,
            None => return Vec::new(),
        };
        out.push(step);
    }
    out
}

/// 解码单个 portXbpqStep（未知字段忽略；字段名大小写折叠匹配）。
fn decode_step(node: &Node) -> Option<Step> {
    let mut step = Step::default();
    match node.kind {
        Kind::Null => return Some(step),
        Kind::Object => {}
        _ => return None,
    }
    let entries = dedup_obj(node);
    // 先精确匹配，再大小写折叠（Go json 结构体字段匹配语义）。
    let find_field = |name: &str| -> Option<&Node> {
        entries
            .iter()
            .find(|(k, _)| k == name)
            .or_else(|| entries.iter().find(|(k, _)| equal_fold(k, name)))
            .map(|(_, v)| v)
    };
    if let Some(v) = find_field("start") {
        step.start = decode_json_string(v)?;
    }
    if let Some(v) = find_field("end") {
        step.end = decode_json_string(v)?;
    }
    if let Some(v) = find_field("contains") {
        step.contains = decode_string_vec_strict(v).ok()?;
    }
    if let Some(v) = find_field("notContains") {
        step.not_contains = decode_string_vec_strict(v).ok()?;
    }
    if let Some(v) = find_field("replaces") {
        step.replaces = decode_replaces(v)?;
    }
    if let Some(v) = find_field("order") {
        step.order = decode_string_vec_strict(v).ok()?;
    }
    if let Some(v) = find_field("index") {
        step.index = decode_json_int(v)?;
    }
    Some(step)
}

fn decode_json_string(node: &Node) -> Option<String> {
    match node.kind {
        Kind::Null => Some(String::new()),
        Kind::String => Some(node.str_val.clone()),
        _ => None,
    }
}

/// Go int 解码：JSON 数字字面量必须是整数（1.5 / 1e2 均报错）。
fn decode_json_int(node: &Node) -> Option<i64> {
    match node.kind {
        Kind::Null => Some(0),
        Kind::Number => go_atoi(&node.lit).ok(),
        _ => None,
    }
}

fn decode_replaces(node: &Node) -> Option<Option<Vec<(String, String)>>> {
    match node.kind {
        Kind::Null => Some(None),
        Kind::Array => {
            let mut out = Vec::new();
            for elem in &node.arr {
                match elem.kind {
                    Kind::Array => {
                        let mut pair = [String::new(), String::new()];
                        for (i, item) in elem.arr.iter().take(2).enumerate() {
                            pair[i] = decode_json_string(item)?;
                        }
                        out.push((pair[0].clone(), pair[1].clone()));
                    }
                    Kind::Null => {}
                    _ => return None,
                }
            }
            Some(Some(out))
        }
        _ => None,
    }
}

// ---------- 截取锚点 ----------

enum Anchor {
    Literal(String),
    Re(Regex),
}

/// Go regexp.QuoteMeta：转义 \.+*?()|[]{}^$ 共 13 字符。
fn quote_meta_char(c: char) -> String {
    match c {
        '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' => {
            format!("\\{c}")
        }
        _ => c.to_string(),
    }
}

/// xbpqBuildAnchor：* 通配 → 惰性 .*?，\ 转义下一字符，其余 QuoteMeta。
fn compile_anchor(pattern: &str) -> Anchor {
    if !pattern.contains('*') && !pattern.contains('\\') {
        return Anchor::Literal(pattern.to_string());
    }
    let mut b = String::from("(?s)");
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            b.push_str(&quote_meta_char(chars[i + 1]));
            i += 2;
            continue;
        }
        if c == '*' {
            b.push_str(".*?");
            i += 1;
            continue;
        }
        b.push_str(&quote_meta_char(c));
        i += 1;
    }
    match Regex::new(&b) {
        Ok(re) => Anchor::Re(re),
        // 编译失败回退纯字面量（Go 同）。
        Err(_) => Anchor::Literal(xbpq_unescape(pattern)),
    }
}

/// xbpqMatchStartFrom：返回 (匹配起点, 匹配终点)；找不到 (-1, -1)。
fn match_start_from(anchor: &Anchor, source: &str, offset: usize) -> (i64, i64) {
    let src = source.as_bytes();
    if offset > src.len() {
        return (-1, -1);
    }
    match anchor {
        Anchor::Literal(lit) if !lit.is_empty() => {
            match byte_find(&src[offset..], lit.as_bytes()) {
                Some(idx) => ((offset + idx) as i64, (offset + idx + lit.len()) as i64),
                None => (-1, -1),
            }
        }
        // 空 literal 且无正则：Go 侧生产不可达（包装层已防），防御性返回 -1。
        Anchor::Literal(_) => (-1, -1),
        Anchor::Re(re) => {
            let sub = &src[offset..];
            let (sub_str, orig_map) = lossy_with_map(sub);
            match re.find(&sub_str) {
                Some(m) => {
                    let s = map_back(&sub_str, &orig_map, m.start(), sub.len());
                    let e = map_back(&sub_str, &orig_map, m.end(), sub.len());
                    ((offset + s) as i64, (offset + e) as i64)
                }
                None => (-1, -1),
            }
        }
    }
}

/// xbpqMatchStart：锚点匹配「结束处」偏移（内容起点）。
fn match_start(anchor: &Anchor, source: &str) -> i64 {
    match_start_from(anchor, source, 0).1
}

/// xbpqMatchEnd：锚点匹配「起点」偏移。
fn match_end(anchor: &Anchor, source: &str) -> i64 {
    match anchor {
        Anchor::Literal(lit) if !lit.is_empty() => byte_find(source.as_bytes(), lit.as_bytes())
            .map(|i| i as i64)
            .unwrap_or(-1),
        Anchor::Literal(_) => -1,
        Anchor::Re(re) => re.find(source).map(|m| m.start() as i64).unwrap_or(-1),
    }
}

// ---------- 规则字段 ----------

/// xbpqNormalizeKey：全角方括号转半角、去空白。
fn xbpq_normalize_key(key: &str) -> String {
    let k = key.trim().replace('〔', "[").replace('〕', "]");
    replacer(&[(" ", ""), ("\t", ""), ("\n", ""), ("\r", "")], &k)
}

/// xbpqNormalizeValue：全角方括号转半角 + TrimSpace。
fn xbpq_normalize_value(value: &str) -> String {
    let v = value.replace('〔', "[").replace('〕', "]");
    v.trim().to_string()
}

/// xbpqStringValue：string 原样、数字 FormatFloat('f',-1)、null 空串、其余 json.Marshal。
fn xbpq_string_value(node: &Node) -> String {
    match node.kind {
        Kind::String => node.str_val.clone(),
        Kind::Number => format_float_f(node.num),
        Kind::Null => String::new(),
        _ => marshal_any(node),
    }
}

/// xbpqRule.field：依次尝试多个字段名（归一化键，值非空才命中）。
fn field_lookup(fields: &BTreeMap<String, String>, names: &[&str]) -> String {
    for name in names {
        let nk = xbpq_normalize_key(name);
        if let Some(v) = fields.get(&nk)
            && !v.is_empty()
        {
            return v.clone();
        }
    }
    String::new()
}

/// xbpqExtractLongText。
fn xbpq_extract_long_text(tail: &str) -> String {
    let trimmed = tail.trim();
    let caps = match long_text_re().captures(trimmed) {
        Some(c) => c,
        None => return String::new(),
    };
    let group = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let wrapped = format!("\"{group}\"");
    match go_parse(wrapped.as_bytes()) {
        Ok(n) if n.kind == Kind::String => n.str_val,
        _ => String::new(),
    }
}

/// xbpqTrimTrailingComma：循环去掉 JSON 尾部多余逗号。
fn xbpq_trim_trailing_comma(text: &str) -> String {
    let mut text = text.to_string();
    loop {
        let cleaned = trailing_comma_re().replace_all(&text, "${1}").to_string();
        if cleaned == text {
            return text;
        }
        text = cleaned;
    }
}

/// xbpqMergeLongText：把 long-text 附加字段合并进主 JSON（同键主 JSON 优先）。
/// head 为 null 且 embedded 非空时 Go 会 panic（nil map 赋值），Rust 侧返回 Err。
fn xbpq_merge_long_text(head: &str, embedded: &str) -> Result<String, String> {
    // Go 先解 head：解析失败或非对象（null 除外，null 解码成功得 nil map）→ 返回 ""。
    let head_parsed = go_parse(head.as_bytes());
    let head_node = match &head_parsed {
        Ok(n) if n.kind == Kind::Object => Some(dedup_obj(n)),
        Ok(n) if n.kind == Kind::Null => None,
        _ => return Ok(String::new()),
    };
    // 再解 embedded：解析失败或非对象 → 返回 head；null 解码成功得 nil，无操作。
    let embedded_node = match go_parse(embedded.as_bytes()) {
        Ok(n) if n.kind == Kind::Object => dedup_obj(&n),
        Ok(n) if n.kind == Kind::Null => Vec::new(),
        _ => return Ok(head.to_string()),
    };
    let head_node = match head_node {
        None => {
            if !embedded_node.is_empty() {
                return Err("assignment to entry in nil map".to_string());
            }
            // Go：marshal nil map → "null"。
            return Ok("null".to_string());
        }
        Some(n) => n,
    };
    let mut merged = head_node;
    for (k, v) in embedded_node {
        if !merged.iter().any(|(ek, _)| *ek == k) {
            merged.push((k, v));
        }
    }
    Ok(marshal_obj_sorted(&merged))
}

/// 对象序列化：键排序 + go_quote（Go json.Marshal(map[string]any)）。
fn marshal_obj_sorted(entries: &[(String, Node)]) -> String {
    let mut sorted: Vec<&(String, Node)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let parts: Vec<String> = sorted
        .iter()
        .map(|(k, v)| format!("{}:{}", go_quote(k), marshal_any(v)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// collect（按键排序遍历，桥接确定序）。
fn collect_sorted(node: &Node, fields: &mut BTreeMap<String, String>) {
    let mut keys: Vec<(String, Node)> = dedup_obj(node);
    keys.sort_by(|a, b| a.0.cmp(&b.0));
    for (key, value) in keys {
        let nk = xbpq_normalize_key(&key);
        if nk.is_empty() {
            continue;
        }
        fields.insert(nk, xbpq_normalize_value(&xbpq_string_value(&value)));
    }
}

// ---------- 模板家族（provider_xbpq_template.go） ----------

struct Family {
    // Go 侧同样只定义不读取，仅作文档标识。
    #[allow(dead_code)]
    name: &'static str,
    regex: &'static str,
    fields: &'static [(&'static str, &'static str)],
}

const FAMILIES: &[Family] = &[
    Family {
        name: "MacCMS新版mxone",
        regex: r#"(?i)/index-(?:\{cateId\}|[0-9])[^/"?]*\.html"#,
        fields: &[
            (
                "数组",
                r#"<div class="module-item"&&<div class="module-item"||class="module-item"><div class="module-item-cover"&&</div></div>||<div class="module-item"&&</div></div>||<li&&</li>"#,
            ),
            ("标题", r#"title="&&""#),
            ("副标题", r#"class="module-item-text">&&</div>"#),
            ("图片", r#"data-src="&&"||data-original="&&""#),
            ("链接", r#"href="&&""#),
            (
                "播放数组",
                r#"class="module-list module-player-list tab-list sort-list&&</div>"#,
            ),
            (
                "线路数组",
                r#"class="module-list module-player-list tab-list sort-list&&</div>"#,
            ),
            ("播放列表", "</a>"),
            ("播放标题", "<span>&&</span>"),
            ("播放链接", r#"href="&&""#),
            (
                "搜索数组",
                r#"<div class="module-search-item"&&<div class="video-info-main">"#,
            ),
            ("搜索标题", "<h3>&&</h3>"),
            ("搜索链接", r#"video-serial" href="&&""#),
            ("搜索图片", r#"data-src="&&""#),
        ],
    },
    Family {
        name: "MacCMS接口(JSON)",
        regex: r"(?i)api\.php/provide/vod|/provide/vod/?|ac=videolist",
        fields: &[
            ("数组", "j:list"),
            ("标题", "j:vod_name"),
            ("图片", "j:vod_pic"),
            ("副标题", "j:vod_remarks"),
            ("链接", "/index.php/vod/detail/id/+j:vod_id+.html"),
            ("详情url", "/index.php/vod/detail/id/{id}.html"),
            ("搜索url", "{host}/index.php/vod/search.html?wd={wd}"),
            (
                "播放数组",
                r#"<ul class="stui-content__playlist&&</ul>||<ul class="myui-content__list&&</ul>"#,
            ),
            ("播放列表", "<a"),
            ("播放标题", ">&&</a>||>&&<"),
            ("播放链接", r#"href="&&""#),
            ("跳转播放链接", r#"var player_*"url":"&&""#),
        ],
    },
    Family {
        name: "MacCMS",
        regex: r#"(?i)/index\.php/(vod|art)/|/vod(show|type|play|detail)/|/list/(?:\{cateId\}|[0-9])[^/"]*\.html|vod-(?:list|play)-id-"#,
        fields: &[
            (
                "数组",
                r#"<a class="myui-vodlist__thumb&&</a>||class="myui-vodlist__box&&</a>||class="stui-vodlist__thumb&&</a>||stui-vodlist__box">&&</div></div>||hl-item-thumb hl-lazy"&&</a>||<a &&</a>[包含:module-poster-item module-item]||<li class="col-md-6&&</li>||<li&&</li>"#,
            ),
            ("标题", r#"title="&&"||alt="&&""#),
            ("图片", r#"data-original="&&"||data-src="&&"||src="&&""#),
            (
                "副标题",
                r#"pic-text text-right">&&</span>||class="remark">&&<||module-item-text">&&</div>||class="module-item-note">&&</div>"#,
            ),
            ("链接", r#"href="&&""#),
            (
                "简介",
                r#"detail-content" style=*>&&</span>||class="stui-content__detail&&</div>||简介：</em>&&||class="module-info-intro-content&&</div>"#,
            ),
            (
                "播放数组",
                r#"<ul class="stui-content__playlist&&</ul>||<ul class="myui-content__list&&</ul>||id="hl-plays-list"&&</ul>||mod play-list&&</ul||class="play_box&&</div>||class="module-play-list-content&&</div>"#,
            ),
            ("线路数组", r#"class="module-play-list-content&&</div>"#),
            ("播放列表", "<a"),
            ("播放标题", r#">&&</a>||>&&<||<span>&&</span>"#),
            ("播放链接", r#"href="&&""#),
            (
                "线路标题",
                r#"<h3 class="title">&&</h3>||<span class="title">&&</span>||play_tit&&</||data-name="&&""#,
            ),
            (
                "跳转播放链接",
                r#"var player_*"url":"&&"||player_aaaa_*"url":"&&""#,
            ),
            ("搜索url", "{host}/index.php/vod/search.html?wd={wd}"),
            (
                "搜索数组",
                r#"<div class="module-card-item module-item&&<div class="module-card-item module-item||class="stui-vodlist__thumb&&</a>||<li&&</li>"#,
            ),
            ("搜索标题", r#"title="&&"||<strong>&&</strong>||alt="&&""#),
            ("搜索链接", r#"href="&&""#),
            ("搜索图片", r#"data-original="&&"||data-src="&&""#),
        ],
    },
    Family {
        name: "路径式泛型",
        regex: r"(?i)/(show|vs|vshow|screen|list|type|category|fenlei)/(?:\{cateId\}|[0-9a-z])",
        fields: &[
            (
                "数组",
                r#"class="stui-vodlist__thumb&&</a>||module-item&&</a>||<li&&</li>"#,
            ),
            ("标题", r#"title="&&"||alt="&&""#),
            ("图片", r#"data-original="&&"||data-src="&&"||src="&&""#),
            (
                "副标题",
                r#"pic-text text-right">&&</span>||module-item-text">&&</div>"#,
            ),
            ("链接", r#"href="&&""#),
            (
                "简介",
                r#"detail-content" style=*>&&</span>||class="video-info&&</div>"#,
            ),
            (
                "播放数组",
                r#"<ul class="stui-content__playlist&&</ul>||<ul class="myui-content__list&&</ul>||<ul class="content-list&&</ul>||class="module-play-list&&</div>"#,
            ),
            ("播放列表", "<li"),
            ("播放标题", ">&&</a>||>&&<"),
            ("播放链接", r#"href="&&""#),
            ("线路标题", r#"<h3 class="title">&&</h3>"#),
            ("跳转播放链接", r#"var player_*"url":"&&""#),
        ],
    },
    Family {
        name: "通用高频",
        regex: r"(?i).",
        fields: &[
            ("标题", r#"title="&&"||alt="&&""#),
            ("链接", r#"href="&&""#),
            ("图片", r#"data-original="&&"||data-src="&&"||src="&&""#),
            ("播放标题", ">&&</a>||>&&<"),
            ("播放链接", r#"href="&&""#),
        ],
    },
];

/// xbpqApplyTemplate：按 分类url 形态补齐缺失字段（不覆盖已写字段，幂等）。
fn xbpq_apply_template(fields: &mut BTreeMap<String, String>) {
    if fields.get("模板已套用").is_some_and(|v| !v.is_empty()) {
        return;
    }
    let category = field_lookup(fields, &["分类url", "分类Url"]);
    if category.is_empty() {
        return;
    }
    for fam in FAMILIES {
        let re = match Regex::new(fam.regex) {
            Ok(re) => re,
            Err(_) => continue,
        };
        if !re.is_match(&category) {
            continue;
        }
        let origin = xbpq_host_origin(&category);
        for (key, value) in fam.fields {
            let key = xbpq_normalize_key(key);
            let mut value = value.to_string();
            if value.contains("{host}") {
                if origin.is_empty() {
                    continue;
                }
                value = value.replace("{host}", &origin);
            }
            if fields.get(&key).is_none_or(|v| v.trim().is_empty()) {
                fields.insert(key, value);
            }
        }
        // 不 break：专用→通用依次合并，后面的家族只补缺口。
    }
    fields.insert("模板已套用".to_string(), "1".to_string());
}

/// xbpqHostOrigin：从绝对地址提取 scheme://host。
fn xbpq_host_origin(address: &str) -> String {
    let index = match address.find("://") {
        Some(i) => i,
        None => return String::new(),
    };
    let rest = &address[index + 3..];
    let end = rest
        .split(['/', '?', '#'])
        .next()
        .map(|s| s.len())
        .unwrap_or(rest.len());
    address[..index + 3 + end].to_string()
}

// ---------- 修饰符与步骤链 ----------

/// xbpqMatchBracket：从右往左找与末尾 ] 配对的 [。
fn xbpq_match_bracket(token: &str) -> i64 {
    let bytes = token.as_bytes();
    let mut index = bytes.len() as i64 - 2;
    while index >= 0 {
        match bytes[index as usize] {
            b']' => return -1,
            b'[' => return index,
            _ => {}
        }
        index -= 1;
    }
    -1
}

/// xbpqSplitList：按逗号切分并去空白。
fn xbpq_split_list(payload: &str) -> Vec<String> {
    let mut out = Vec::new();
    for item in payload.split(',') {
        let item = item.trim();
        if !item.is_empty() {
            out.push(item.to_string());
        }
    }
    out
}

/// xbpqTrimModifier：从 token 尾部剥出 [修饰符] 列表。
fn xbpq_trim_modifier(token: &str) -> (String, Vec<Step>) {
    let mut mods: Vec<Step> = Vec::new();
    let mut work = token.to_string();
    loop {
        if !work.ends_with(']') {
            break;
        }
        let open = xbpq_match_bracket(&work);
        if open < 0 {
            break;
        }
        let open = open as usize;
        let body = &work[open + 1..work.len() - 1];
        let colon = body.find([':', '：']);
        let (word_raw, payload) = match colon {
            Some(ci) => (&body[..ci], slice_bytes(body, ci + 1, body.len())),
            None => (body, String::new()),
        };
        let word = word_raw.trim();
        if !modifier_keyword_re().is_match(word) {
            break;
        }
        let mut m = mods.first().cloned().unwrap_or_default();
        let mut keep = open as i64;
        match word {
            "包含" => {
                let items = xbpq_split_list(&payload);
                append_vec(
                    &mut m.contains,
                    if items.is_empty() { None } else { Some(items) },
                );
            }
            "不包含" => {
                let items = xbpq_split_list(&payload);
                append_vec(
                    &mut m.not_contains,
                    if items.is_empty() { None } else { Some(items) },
                );
            }
            "替换" => {
                for pair in payload.split('#') {
                    if let Some(pos) = pair.find(">>") {
                        let before = pair[..pos].to_string();
                        let after = pair[pos + 2..].to_string();
                        m.replaces
                            .get_or_insert_with(Vec::new)
                            .push((before, after));
                    }
                }
            }
            "序号" | "含序号" => {
                if let Ok(n) = go_atoi(payload.trim())
                    && n >= 1
                {
                    m.index = n;
                }
            }
            "排序" => {
                for item in xbpq_split_unescaped(&payload, ">") {
                    let item = item.trim().to_string();
                    if !item.is_empty() {
                        m.order.get_or_insert_with(Vec::new).push(item);
                    }
                }
            }
            // [右截] 等未支持项：保留字面，不再剥。
            _ => {
                m.index = -1;
                keep = -1;
            }
        }
        if keep < 0 {
            break;
        }
        work = work[..open].trim().to_string();
        mods.insert(0, m);
    }
    (work, mods)
}

/// xbpqSplitUnescaped：按分隔符切分，跳过被 \ 转义的分隔符。
fn xbpq_split_unescaped(s: &str, sep: &str) -> Vec<String> {
    if sep.is_empty() {
        return vec![s.to_string()];
    }
    let bytes = s.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            cur.push(bytes[i]);
            cur.push(bytes[i + 1]);
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(sep.as_bytes()) {
            out.push(lossy_bytes(&cur));
            cur.clear();
            i += sep.len();
            continue;
        }
        cur.push(bytes[i]);
        i += 1;
    }
    out.push(lossy_bytes(&cur));
    out
}

/// xbpqUnescape：\$ \# \& \* \[ \] \\ → 原字符。
fn xbpq_unescape(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut b: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'$' | b'#' | b'&' | b'*' | b'[' | b']' | b'\\' => {
                    b.push(bytes[i + 1]);
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        b.push(bytes[i]);
        i += 1;
    }
    lossy_bytes(&b)
}

/// xbpqParseSteps：把「数组/列表」形态的 pattern 拆成截取步骤链。
fn xbpq_parse_steps(pattern: &str) -> Vec<Step> {
    let parts = xbpq_split_unescaped(pattern, "&&");
    if parts.len() == 1 {
        return Vec::new();
    }
    let mut steps: Vec<Step> = Vec::new();
    let mut i = 0usize;
    while i < parts.len() {
        let (start_token, start_mods) = xbpq_trim_modifier(parts[i].trim());
        let mut end = String::new();
        let mut end_mods: Vec<Step> = Vec::new();
        if i + 1 < parts.len() {
            let (e, em) = xbpq_trim_modifier(parts[i + 1].trim());
            end = e;
            end_mods = em;
        }
        let mut step = Step {
            start: xbpq_unescape(&start_token),
            end: xbpq_unescape(&end),
            ..Default::default()
        };
        if !start_mods.is_empty() {
            step = start_mods[0].clone();
            step.start = xbpq_unescape(&start_token);
            step.end = xbpq_unescape(&end);
            if !end_mods.is_empty() {
                append_vec(&mut step.contains, end_mods[0].contains.clone());
                append_vec(&mut step.not_contains, end_mods[0].not_contains.clone());
                append_replaces(&mut step.replaces, end_mods[0].replaces.clone());
                append_vec(&mut step.order, end_mods[0].order.clone());
                if end_mods[0].index != 0 && step.index == 0 {
                    step.index = end_mods[0].index;
                }
            }
        } else if !end_mods.is_empty() {
            step = end_mods[0].clone();
            step.start = xbpq_unescape(&start_token);
            step.end = xbpq_unescape(&end);
        }
        steps.push(step);
        i += 2;
    }
    steps
}

/// xbpqSplitTopLevelPlus：按 + 切分，跳过 [修饰符] 内部与被转义的 +。
fn xbpq_split_top_level_plus(pattern: &str) -> Option<Vec<String>> {
    let bytes = pattern.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut depth: i64 = 0;
    let mut has_plus = false;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            cur.push(bytes[i]);
            cur.push(bytes[i + 1]);
            i += 2;
            continue;
        }
        match bytes[i] {
            b'[' => depth += 1,
            b']' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            b'+' if depth == 0 => {
                out.push(lossy_bytes(&cur));
                cur.clear();
                has_plus = true;
                i += 1;
                continue;
            }
            _ => {}
        }
        cur.push(bytes[i]);
        i += 1;
    }
    if !has_plus {
        return None;
    }
    out.push(lossy_bytes(&cur));
    Some(out)
}

/// xbpqConcatCut：+ 拼接（含 && 的段截取，字面量段原样）。
fn xbpq_concat_cut(source: &str, pattern: &str) -> Option<String> {
    if !pattern.contains('+') {
        return None;
    }
    let segments = xbpq_split_top_level_plus(pattern)?;
    if segments.len() < 2 {
        return None;
    }
    let from_json = xbpq_json_likely(source);
    let mut has_cut = false;
    for s in &segments {
        if s.contains("&&") || (from_json && xbpq_is_json_pattern(s.trim())) {
            has_cut = true;
        }
    }
    if !has_cut {
        return None;
    }
    let mut b = String::new();
    for s in &segments {
        let s = s.trim();
        if s.is_empty() {
            continue;
        }
        // 单引号包裹的是字面量段（json 模式拼接约定）。
        if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
            b.push_str(&s[1..s.len() - 1]);
            continue;
        }
        if s.contains("&&") {
            b.push_str(&xbpq_cut_once(source, s));
        } else if from_json && xbpq_is_json_pattern(s) {
            b.push_str(&xbpq_json_string_value(source, s));
        } else {
            b.push_str(&xbpq_unescape(s));
        }
    }
    Some(b)
}

/// xbpqCutOnce：按 pattern 在 source 上截取第一段（|| 多组备选依次尝试）。
fn xbpq_cut_once(source: &str, pattern: &str) -> String {
    if source.is_empty() || pattern.is_empty() {
        return String::new();
    }
    // p:/jsoup: 选择器依赖 DOM，本单元不迁，返回空串。
    if pattern.starts_with("p:") || pattern.starts_with("jsoup:") {
        return String::new();
    }
    // 二次截取填 "Base64"：整段只解码。
    if equal_fold(pattern.trim(), "Base64") {
        return xbpq_decode_base64_segment(source);
    }
    // Base64(a&&b)：截取结果再 Base64 解码。
    if let Some(inner) = xbpq_base64_wrapper(pattern) {
        return xbpq_decode_base64_segment(&xbpq_cut_once(source, &inner));
    }
    if let Some(value) = xbpq_concat_cut(source, pattern)
        && !value.trim().is_empty()
    {
        return value;
    }
    if xbpq_is_json_pattern(pattern) && xbpq_json_likely(source) {
        return xbpq_json_string_value(source, pattern);
    }
    // 不使用 && 的字段值是「指定字符串」。
    if !xbpq_is_json_pattern(pattern)
        && xbpq_split_unescaped(pattern, "&&").len() == 1
        && replacer(&[("\\||", "")], pattern).matches("||").count() == 0
    {
        return xbpq_unescape(pattern.trim());
    }
    for part in xbpq_split_unescaped(pattern, "||") {
        let steps = xbpq_parse_steps(&part);
        if steps.is_empty() {
            continue;
        }
        let mut segment = source.to_string();
        let mut ok = true;
        for step in &steps {
            let (s2, ok2) = xbpq_apply_step_once(&segment, step);
            segment = s2;
            if !ok2 {
                ok = false;
                break;
            }
        }
        if ok && !segment.trim().is_empty() {
            return segment;
        }
    }
    String::new()
}

/// xbpqApplyStepOnce。
fn xbpq_apply_step_once(source: &str, step: &Step) -> (String, bool) {
    if step.start.is_empty() && step.end.is_empty() {
        return (source.to_string(), true);
    }
    let mut rest = source.to_string();
    if !step.start.is_empty() {
        let anchor = compile_anchor(&step.start);
        let pos = match_start(&anchor, &rest);
        if pos < 0 {
            return (String::new(), false);
        }
        rest = slice_bytes(&rest, pos as usize, rest.len());
    }
    if !step.end.is_empty() {
        let anchor = compile_anchor(&step.end);
        let index = match_end(&anchor, &rest);
        if index < 0 {
            return (String::new(), false);
        }
        rest = slice_bytes(&rest, 0, index as usize);
    }
    (xbpq_finish_segment(&rest, step), true)
}

/// xbpqFinishSegment：序号筛选 + 包含/不包含 + 替换 + TrimSpace。
fn xbpq_finish_segment(segment: &str, step: &Step) -> String {
    let mut segment = segment.to_string();
    if step.index > 0 {
        let matches = fields_func_nt(&segment);
        if step.index as usize <= matches.len() {
            segment = matches[step.index as usize - 1].clone();
        }
    }
    for word in step_contains(step) {
        if !segment.contains(word.as_str()) {
            return String::new();
        }
    }
    for word in step_not_contains(step) {
        if segment.contains(word.as_str()) {
            return String::new();
        }
    }
    for (before, after) in step_replaces(step) {
        segment = segment.replace(before.as_str(), after.as_str());
    }
    segment.trim().to_string()
}

/// xbpqSplitNumbered：按换行或制表符切分（[含序号:n] 语义，Go 侧经 fieldsFunc 等价实现）。
#[allow(dead_code)]
fn xbpq_split_numbered(segment: &str) -> Vec<String> {
    fields_func_nt(segment)
}
/// xbpqApplyStepScan：找第一个 start&&end 段，返回段内容与消费到的绝对偏移。
fn xbpq_apply_step_scan(source: &str, step: &Step) -> (String, usize, bool) {
    if step.start.is_empty() {
        return (String::new(), 0, false);
    }
    let start_anchor = compile_anchor(&step.start);
    let end_anchor = compile_anchor(&step.end);
    let src_len = source.len();
    let mut offset: usize = 0;
    while offset <= src_len {
        let (content_start, match_end_offset) = match_start_from(&start_anchor, source, offset);
        if match_end_offset < 0 {
            return (String::new(), 0, false);
        }
        let content_start = content_start as usize;
        let match_end_offset = match_end_offset as usize;
        let body_full = slice_bytes(source, match_end_offset, src_len);
        let mut stop = src_len;
        let body;
        if !step.end.is_empty() {
            let end_index = match_end(&end_anchor, &body_full);
            if end_index < 0 {
                offset = content_start + 1;
                continue;
            }
            body = slice_bytes(&body_full, 0, end_index as usize);
            stop = match_end_offset + end_index as usize;
        } else {
            body = body_full;
        }
        let segment = xbpq_finish_segment(&body, step);
        if segment.is_empty() {
            offset = content_start + 1;
            continue;
        }
        return (segment, stop, true);
    }
    (String::new(), 0, false)
}

/// xbpqList：按数组 pattern 迭代抽取全部条目（列表层）。
fn xbpq_list(source: &str, pattern: &str) -> Vec<String> {
    if source.is_empty() || pattern.is_empty() {
        return Vec::new();
    }
    if pattern.starts_with("j:") && xbpq_json_likely(source) {
        return xbpq_json_array_items(source, pattern);
    }
    let mut items: Vec<String> = Vec::new();
    for part in xbpq_split_unescaped(pattern, "||") {
        let steps = xbpq_parse_steps(&part);
        if steps.is_empty() {
            continue;
        }
        let first = steps[0].clone();
        let mut rest = source.to_string();
        loop {
            let (segment, consumed, ok) = xbpq_apply_step_scan(&rest, &first);
            if !ok {
                break;
            }
            let mut segment = segment;
            if steps.len() > 1 {
                for step in &steps[1..] {
                    let (s2, ok2) = xbpq_apply_step_once(&segment, step);
                    segment = s2;
                    if !ok2 {
                        segment = String::new();
                        break;
                    }
                }
            }
            if !segment.is_empty() {
                items.push(segment);
            }
            if consumed >= rest.len() {
                break;
            }
            rest = slice_bytes(&rest, consumed, rest.len());
        }
        if !items.is_empty() {
            if !step_order(&first).is_empty() {
                items = xbpq_order_items(&items, step_order(&first));
            }
            break;
        }
    }
    items
}

/// xbpqOrderItems：按 [排序:a>b>c] 的关键词优先级重排（稳定排序）。
fn xbpq_order_items(items: &[String], order: &[String]) -> Vec<String> {
    let rank = |item: &str| -> usize {
        for (index, keyword) in order.iter().enumerate() {
            if item.contains(keyword.as_str()) {
                return index;
            }
        }
        order.len()
    };
    let mut out = items.to_vec();
    out.sort_by_key(|s| rank(s));
    out
}

// ---------- URL 组装 ----------

/// xbpqRenderURL：填充占位符并把相对路径转绝对（host 以站源地址为准重写）。
fn xbpq_render_url(template: &str, base: &str, values: &BTreeMap<String, String>) -> String {
    let mut template = template.trim().to_string();
    if let Some(index) = template.find(";;") {
        template = template[..index].to_string();
    }
    for (key, value) in values {
        template = template.replace(&format!("{{{key}}}"), value);
    }
    let mut template = replacer(&[("\t", ""), ("\r", ""), ("\n", "")], template.trim());
    if template.is_empty() {
        return String::new();
    }
    if !template.starts_with("http") && !template.starts_with("//") {
        if !template.starts_with('/') {
            template = format!("/{template}");
        }
        template = format!("{base}{template}");
    }
    if template.starts_with("//") {
        template = format!("https:{template}");
    }
    let parsed = match url_parse(&template) {
        Ok(u) => u,
        Err(_) => return String::new(),
    };
    if parsed.host.is_empty() {
        return String::new();
    }
    if let Ok(base_parsed) = url_parse(base)
        && !base_parsed.host.is_empty()
        && parsed.host != base_parsed.host
    {
        let mut p = parsed;
        p.scheme = base_parsed.scheme;
        p.host = base_parsed.host;
        return p.to_url_string();
    }
    template
}

/// Go provider.Absolute：相对链接补全为绝对地址。
fn duanju_absolute(base: &str, reference: &str) -> String {
    let reference = reference.trim();
    if reference.is_empty() {
        return String::new();
    }
    if reference.starts_with("//") {
        return format!("https:{reference}");
    }
    let address = match url_parse(reference) {
        Ok(u) => u,
        Err(_) => return String::new(),
    };
    if address.is_abs() {
        return address.to_url_string();
    }
    let origin = match url_parse(&format!("{}/", base.trim_end_matches('/'))) {
        Ok(u) => u,
        Err(_) => return String::new(),
    };
    resolve_reference(&origin, &address).to_url_string()
}

/// xbpqJoinLink：处理「多线链接」风格的 + 拼接。
fn xbpq_join_link(page_url: &str, raw: &str) -> String {
    let mut raw = raw.trim().to_string();
    if raw.is_empty() || raw.starts_with('$') {
        return String::new();
    }
    // href="xxx 形态：开头片段
    if raw.to_lowercase().starts_with("href=") {
        raw = raw["href=".len()..].to_string();
    }
    if raw.contains('+') {
        let mut builder = String::new();
        for segment in raw.split('+') {
            if segment.len() >= 2 && segment.starts_with('"') && segment.ends_with('"') {
                builder.push_str(&segment[1..segment.len() - 1]);
            }
        }
        raw = builder;
    }
    if raw.is_empty() {
        return String::new();
    }
    duanju_absolute(page_url, &raw)
}

/// xbpqIDFromLink：详情链接提取稳定 ID。
fn xbpq_id_from_link(link: &str, numeric: bool) -> String {
    if numeric {
        let id = maccms_source_id_from_url(link);
        if !id.is_empty() {
            return id;
        }
    }
    format!("u{}", query_escape(link))
}

/// xbpqLinkFromID：还原 SourceID 对应的详情页 URL。
fn xbpq_link_from_id(base: &str, id: &str) -> String {
    let _ = base;
    if let Some(rest) = id.strip_prefix('u')
        && let Ok(decoded) = query_unescape(rest)
        && decoded.starts_with("http")
    {
        return decoded;
    }
    String::new()
}

/// xbpqCleanText：去除标签实体噪音。
fn xbpq_clean_text(value: &str) -> String {
    let v = tag_re().replace_all(value, "").to_string();
    let v = replacer(
        &[
            ("&nbsp;", " "),
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&#13;", ""),
            ("\t", " "),
        ],
        &v,
    );
    let joined = v.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.trim().to_string()
}

/// xbpqRuleCategories：分类串 name$id#name$id（含 `1--子分类$5#...` 变体）。
fn xbpq_rule_categories(fields: &BTreeMap<String, String>) -> Option<Vec<(String, String)>> {
    let raw = field_lookup(fields, &["分类"]);
    if raw.is_empty() {
        return None;
    }
    let mut categories: Vec<(String, String)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    // (main, id, name)
    let mut subs: Vec<(String, String, String)> = Vec::new();
    for line in raw.split("||") {
        let line = line.trim();
        if line.is_empty() || line == "空" {
            continue;
        }
        for entry in line.split('#') {
            let pos = match entry.find('$') {
                Some(p) => p,
                None => continue,
            };
            let name = xbpq_clean_text(&entry[..pos]);
            let id = entry[pos + 1..].trim();
            // 主分类行形如 `电视剧$2`，子分类行形如 `1--动作片$5#喜剧片$6`。
            if let Some(dash) = name.find("--") {
                let main = &name[..dash];
                let sub_name = &name[dash + 2..];
                if category_id_re().is_match(main) {
                    if !sub_name.is_empty() {
                        subs.push((main.to_string(), id.to_string(), sub_name.to_string()));
                    }
                    continue;
                }
            }
            if category_id_re().is_match(id)
                && !name.is_empty()
                && !id.is_empty()
                && !seen.contains(id)
            {
                seen.insert(id.to_string());
                categories.push((id.to_string(), name.clone()));
            }
        }
    }
    // 子分类挂到主分类 ID 之后。
    for (_main, id, name) in subs {
        if seen.contains(&id) {
            continue;
        }
        seen.insert(id.clone());
        categories.push((id, name));
    }
    if categories.is_empty() {
        return None;
    }
    Some(categories)
}

/// xbpqCategoryURL：渲染分类页地址（含翻页）。
fn xbpq_category_url(
    fields: &BTreeMap<String, String>,
    base: &str,
    category_id: &str,
    page: i64,
) -> String {
    let mut template = field_lookup(fields, &["分类url", "分类Url"]);
    if template.is_empty() {
        return String::new();
    }
    let mut values = BTreeMap::new();
    values.insert("cateId".to_string(), category_id.to_string());
    values.insert("catePg".to_string(), page.to_string());
    values.insert("handurl".to_string(), format!("{base}/"));
    values.insert("limit".to_string(), "20".to_string());
    for key in ["area", "class", "lang", "year", "letter", "by"] {
        values.insert(key.to_string(), String::new());
    }
    if let Some(pos) = template.find('#')
        && template.contains("二级")
    {
        template = template[..pos].to_string();
    }
    xbpq_clean_empty_segments(&xbpq_render_url(&template, base, &values))
}

/// xbpqArrayMismatchHint：「条数为 0」时的定位提示。
fn xbpq_array_mismatch_hint(fields: &BTreeMap<String, String>, prefix: &str) -> String {
    let pattern = field_lookup(fields, &[&format!("{prefix}数组"), "数组"]);
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return format!("规则没有「{prefix}数组」字段");
    }
    let mut pattern = xbpq_clean_text(pattern);
    let runes: Vec<char> = pattern.chars().collect();
    if runes.len() > 80 {
        pattern = runes[..80].iter().collect::<String>() + "…";
    }
    format!("数组「{pattern}」没有匹配到站点结构")
}

/// xbpqComposeSpec。
fn xbpq_compose_spec(address: &str, method: &str, body: &str) -> String {
    if method.is_empty() {
        return address.to_string();
    }
    format!("{address};{method};{body}")
}

/// xbpqJumpValue。
fn xbpq_jump_value(body: &str, jump: &str) -> String {
    let value = xbpq_cut_once(body, jump);
    if value.is_empty() {
        return String::new();
    }
    let mut value = value;
    if let Some(index) = value.find(['\r', '\n']) {
        value = value[..index].to_string();
    }
    value.trim().to_string()
}

/// xbpqJumpCandidates。
fn xbpq_jump_candidates(body: &str, jump: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let value = xbpq_jump_value(body, jump);
    if !value.is_empty() {
        out.push(value);
    }
    for part in jump.split("||") {
        let steps = xbpq_parse_steps(part);
        if steps.is_empty() {
            continue;
        }
        let (segment, _, ok) = xbpq_apply_step_scan(body, &steps[0]);
        if ok && !segment.contains('\n') && !segment.contains(' ') {
            out.push(segment);
        }
    }
    dedupe_strings(&out)
}

/// dedupeStrings：去空去重，保持原序。
fn dedupe_strings(values: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for value in values {
        if value.is_empty() || !seen.insert(value.clone()) {
            continue;
        }
        out.push(value.clone());
    }
    out
}

/// xbpqAgent。
fn xbpq_agent(agent: &str) -> String {
    if !agent.trim().is_empty() {
        return agent.to_string();
    }
    DUANJU_USER_AGENT.to_string()
}

/// xbpqMergeHeaders：合并多组请求头，后面的覆盖前面的；全空返回 None。
fn xbpq_merge_headers(groups: &[BTreeMap<String, String>]) -> Option<BTreeMap<String, String>> {
    let mut merged: BTreeMap<String, String> = BTreeMap::new();
    let mut any = false;
    for group in groups {
        for (name, value) in group {
            merged.insert(name.clone(), value.clone());
            any = true;
        }
    }
    if any { Some(merged) } else { None }
}

/// xbpqSplitSpec：解析 `url;post;body` / `url;get` 形态。
fn xbpq_split_spec(raw: &str) -> (String, String, String) {
    let raw = raw.trim();
    if raw.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let parts: Vec<&str> = raw.split(';').collect();
    let address = parts[0].trim().to_string();
    let mut method = String::new();
    let mut body = String::new();
    if parts.len() > 1 && parts[1].trim().to_lowercase() == "post" {
        method = "POST".to_string();
        if parts.len() > 2 {
            body = parts[2..].join(";");
        }
    }
    (address, method, body)
}

/// xbpqCleanEmptySegments：清洗渲染后的空筛选段（含 query 空参数）。
fn xbpq_clean_empty_segments(address: &str) -> String {
    let mut address = address.to_string();
    while empty_path_segment_re().is_match(&address) {
        address = empty_path_segment_re()
            .replace_all(&address, "/")
            .to_string();
    }
    while empty_tail_segment_re().is_match(&address) {
        address = empty_tail_segment_re()
            .replace_all(&address, "${1}")
            .to_string();
    }
    if let Some(qi) = address.find('?') {
        let head = &address[..qi];
        let query = &address[qi + 1..];
        let mut kept: Vec<&str> = Vec::new();
        let mut dropped = false;
        for pair in query.split('&') {
            if let Some(eq) = pair.find('=') {
                let key = &pair[..eq];
                let value = &pair[eq + 1..];
                if value.is_empty() && !key.contains('{') {
                    dropped = true;
                    continue;
                }
            }
            if !pair.is_empty() {
                kept.push(pair);
            }
        }
        if dropped {
            if kept.is_empty() {
                return head.to_string();
            }
            return format!("{head}?{}", kept.join("&"));
        }
    }
    address
}

// ---------- 分集解析 ----------

#[derive(Clone)]
struct Episode {
    title: String,
    url: String,
}

/// xbpqEpisodes：播放数组→$$$ 线路→# 分集→标题$链接，返回集数最多的线路。
fn xbpq_episodes(body: &str, page_url: &str, fields: &BTreeMap<String, String>) -> Vec<Episode> {
    let array_pattern = field_lookup(fields, &["播放数组"]);
    if array_pattern.is_empty() {
        return Vec::new();
    }
    let mut raw = String::new();
    let route_array = field_lookup(fields, &["线路数组"]);
    if !route_array.is_empty() {
        let segments = xbpq_list(body, &route_array);
        if !segments.is_empty() {
            raw = segments.join("$$$");
        }
    }
    if raw.is_empty() {
        raw = xbpq_cut_once(body, &array_pattern);
    }
    if raw.is_empty() {
        return Vec::new();
    }
    raw = raw.replace("\r\n", "#");
    if raw.contains("\\/") {
        raw = raw.replace("\\/", "/");
    }
    let mut list_split = field_lookup(fields, &["播放列表"]);
    if list_split.is_empty() || list_split == "&&" {
        list_split = "#".to_string();
    }
    let title_pattern = field_lookup(fields, &["播放标题"]);
    let link_pattern = field_lookup(fields, &["播放链接"]);
    let mut best: Vec<Episode> = Vec::new();
    for group in raw.split("$$$") {
        let group = group.trim();
        if group.is_empty() {
            continue;
        }
        let parse_items = |separator: &str| -> Vec<Episode> {
            let mut entries: Vec<Episode> = Vec::new();
            for item in group.split(separator) {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let mut name = item.to_string();
                let mut address = String::new();
                if let Some(pos) = item.find('$') {
                    name = item[..pos].to_string();
                    address = item[pos + 1..].to_string();
                }
                if !title_pattern.is_empty() {
                    let cut = xbpq_cut_once(item, &title_pattern);
                    if !cut.is_empty() {
                        name = cut;
                    }
                }
                if !link_pattern.is_empty() {
                    let cut = xbpq_cut_once(item, &link_pattern);
                    if !cut.is_empty() {
                        address = cut;
                    }
                }
                if address.starts_with('$') {
                    continue;
                }
                address = maccms_normalize_playback_url(address.trim());
                name = xbpq_clean_text(&name);
                if name.is_empty() && address.contains("://") {
                    name = format!("第{}集", entries.len() + 1);
                }
                if name.is_empty() || address.is_empty() {
                    continue;
                }
                entries.push(Episode {
                    title: name,
                    url: address,
                });
            }
            entries
        };
        let mut entries = parse_items(&list_split);
        // 分隔符自适应：只切出 ≤1 段且段里含 ≥2 个 href 时改用 <a 切分。
        if entries.len() <= 1 && group.matches("href=").count() >= 2 {
            let alternate = parse_items("<a");
            if alternate.len() > entries.len() {
                entries = alternate;
            }
        }
        if entries.len() > best.len() {
            best = entries;
        }
    }
    // 相对播放地址用链接补全；纯文字条目丢弃。
    let mut out: Vec<Episode> = Vec::new();
    for entry in best {
        let link = entry.url;
        if !link.contains("://") && !link.starts_with('/') {
            continue;
        }
        let mut link = link;
        if !link.starts_with("http") {
            link = duanju_absolute(page_url, &link);
        }
        out.push(Episode {
            title: entry.title,
            url: link,
        });
    }
    out
}

// ---------- JSON 路径（provider_xbpq_json.go） ----------

/// xbpqJSONPathValue：按 json 路径从 JSON 文本取值。
fn xbpq_json_path_value(source: &str, path: &str) -> Option<Node> {
    let mut path = path.trim();
    path = path.strip_prefix('$').unwrap_or(path);
    path = path.strip_prefix("j:").unwrap_or(path);
    if source.is_empty() || path.is_empty() {
        return None;
    }
    let root = go_parse(source.as_bytes()).ok()?;
    let mut cur = root;
    for raw_seg in path.split('.') {
        let (key, idx_text, has_index) = xbpq_json_cut_segment(raw_seg);
        if !key.is_empty() {
            if cur.kind == Kind::Object {
                let v = xbpq_json_lookup_fold(&cur, &key)?;
                cur = v;
            } else if cur.kind == Kind::Array {
                // 数组上直接取键：对每个元素取键；全取不到则视为对数组本身继续。
                let mut picked: Vec<Node> = Vec::new();
                for one in &cur.arr {
                    if one.kind == Kind::Object
                        && let Some(v) = xbpq_json_lookup_fold(one, &key)
                    {
                        picked.push(v);
                    }
                }
                if picked.is_empty() {
                    continue;
                }
                cur = array_node(picked);
                continue;
            } else {
                return None;
            }
        }
        if has_index {
            cur = xbpq_json_apply_index(cur, &idx_text);
        }
    }
    Some(cur)
}

fn array_node(arr: Vec<Node>) -> Node {
    Node {
        kind: Kind::Array,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: String::new(),
        arr,
        obj: Vec::new(),
    }
}

fn null_node() -> Node {
    Node {
        kind: Kind::Null,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

/// xbpqJSONLookupFold：精确键优先，再按键排序的大小写折叠扫描（桥接确定序）。
fn xbpq_json_lookup_fold(obj: &Node, key: &str) -> Option<Node> {
    let entries = dedup_obj(obj);
    for (k, v) in &entries {
        if k == key {
            return Some(v.clone());
        }
    }
    let mut sorted = entries;
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (k, v) in sorted {
        if equal_fold(&k, key) {
            return Some(v);
        }
    }
    None
}

/// xbpqJSONCutSegment：拆 "list[0]" → key="list", index="0"。
fn xbpq_json_cut_segment(seg: &str) -> (String, String, bool) {
    let open = match seg.find('[') {
        Some(o) => o,
        None => return (seg.to_string(), String::new(), false),
    };
    let key = &seg[..open];
    let close = seg.rfind(']');
    match close {
        Some(c) if c > open => (key.to_string(), seg[open + 1..c].to_string(), true),
        _ => (seg.to_string(), String::new(), false),
    }
}

/// xbpqJSONApplyIndex：对数组应用下标/切片（0-based）。
fn xbpq_json_apply_index(value: Node, expr: &str) -> Node {
    if value.kind != Kind::Array {
        return value;
    }
    let arr = value.arr;
    let expr = expr.trim();
    if expr.is_empty() || expr == "*" {
        return array_node(arr);
    }
    // 负数单下标（-1=倒数第一个）先于切片判断处理。
    if let Ok(mut n) = go_atoi(expr) {
        if n < 0 {
            n += arr.len() as i64;
        }
        if n < 0 || n >= arr.len() as i64 {
            return null_node();
        }
        return arr[n as usize].clone();
    }
    if let Some(i) = expr.find(['-', ':', ',']) {
        let left = expr[..i].trim();
        let right = expr[i + 1..].trim();
        let mut start = 0usize;
        let mut end = arr.len();
        if !left.is_empty()
            && let Ok(n) = go_atoi(left)
        {
            start = xbpq_json_clamp(n, arr.len());
        }
        if !right.is_empty()
            && let Ok(n) = go_atoi(right)
        {
            end = xbpq_json_clamp(n, arr.len());
        }
        if start >= end {
            return array_node(Vec::new());
        }
        return array_node(arr[start..end].to_vec());
    }
    array_node(arr)
}

fn xbpq_json_clamp(n: i64, len: usize) -> usize {
    let len = len as i64;
    if n < 0 {
        0
    } else if n > len {
        len as usize
    } else {
        n as usize
    }
}

/// xbpqJSONStringValue。
fn xbpq_json_string_value(source: &str, path: &str) -> String {
    match xbpq_json_path_value(source, path) {
        Some(v) => xbpq_string_value(&v),
        None => String::new(),
    }
}

/// xbpqJSONPathRaw：路径取到的对象/数组序列化回 JSON 文本。
fn xbpq_json_path_raw(source: &str, path: &str) -> String {
    match xbpq_json_path_value(source, path) {
        None => String::new(),
        Some(v) => match v.kind {
            Kind::Null => String::new(),
            Kind::String => v.str_val.clone(),
            Kind::Object | Kind::Array => marshal_any(&v),
            _ => xbpq_string_value(&v),
        },
    }
}

/// xbpqJSONArrayItems：数组逐元素序列化；对象返回单条。
fn xbpq_json_array_items(source: &str, path: &str) -> Vec<String> {
    match xbpq_json_path_value(source, path) {
        None => Vec::new(),
        Some(v) => {
            if v.kind == Kind::Array {
                v.arr.iter().map(marshal_any).collect()
            } else {
                vec![marshal_any(&v)]
            }
        }
    }
}

/// xbpqJSONLikely：source 是否 JSON 文档。
fn xbpq_json_likely(source: &str) -> bool {
    for r in source.chars() {
        if r == ' ' || r == '\n' || r == '\r' || r == '\t' {
            continue;
        }
        return r == '{' || r == '[';
    }
    false
}

/// xbpqIsJSONPattern：pattern 是否 json 模式（j: 前缀或纯点路径）。
fn xbpq_is_json_pattern(pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    if pattern.starts_with("j:") || pattern.starts_with('$') {
        return true;
    }
    if pattern.contains(['&', '"', '\'', ' ']) || pattern.contains("://") {
        return false;
    }
    if !pattern.as_bytes().contains(&b'.') {
        return false;
    }
    for r in pattern.chars() {
        if r == '[' || r == ']' {
            continue;
        }
        if !(r == '_'
            || r == '.'
            || r.is_ascii_lowercase()
            || r.is_ascii_uppercase()
            || r.is_ascii_digit())
        {
            return false;
        }
    }
    true
}

/// Base64 解码（Std / RawStd；忽略 \r\n；失败返回 Err）。
fn b64_decode(s: &str, raw: bool) -> Result<Vec<u8>, ()> {
    let filtered: Vec<u8> = s.bytes().filter(|&b| b != b'\r' && b != b'\n').collect();
    let (data, pad) = match filtered.iter().position(|&b| b == b'=') {
        Some(p) => {
            if filtered[p..].iter().any(|&b| b != b'=') {
                return Err(());
            }
            (&filtered[..p], filtered.len() - p)
        }
        None => (&filtered[..], 0usize),
    };
    if raw {
        if pad > 0 || data.len() % 4 == 1 {
            return Err(());
        }
    } else {
        if pad > 2 || (data.len() + pad) % 4 != 0 {
            return Err(());
        }
    }
    let mut out = Vec::with_capacity(data.len() / 4 * 3 + 2);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &b in data {
        let v = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(()),
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

/// xbpqDecodeBase64Segment：Base64 解码（失败返回原串）。
fn xbpq_decode_base64_segment(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return s.to_string();
    }
    for raw in [false, true] {
        if let Ok(decoded) = b64_decode(s, raw)
            && !decoded.contains(&0u8)
        {
            return lossy_bytes(&decoded);
        }
    }
    s.to_string()
}

/// xbpqBase64Wrapper：识别 "Base64(inner)" 形态。
fn xbpq_base64_wrapper(pattern: &str) -> Option<String> {
    let p = pattern.trim();
    if !p.to_lowercase().starts_with("base64(") || !p.ends_with(')') {
        return None;
    }
    Some(p["Base64(".len()..p.len() - 1].to_string())
}

// ---------- MacCMS 兜底（provider_xbpq_maccms.go 纯函数） ----------

/// maccmsSourceIDFromURL：从详情链接提取稳定数字 ID。
fn maccms_source_id_from_url(link: &str) -> String {
    let parsed: GoUrl = match url_parse(link) {
        Ok(u) => u,
        Err(_) => return String::new(),
    };
    let mut path = parsed.path.clone();
    if path.ends_with(b".html") {
        path.truncate(path.len() - 5);
    }
    let path_lossy = lossy_bytes(&path);
    let with_slash = format!("{path_lossy}/");
    if let Some(caps) = maccms_detail_path_re().captures(&with_slash) {
        return caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
    }
    if let Some(caps) = maccms_detail_glued_re().captures(&with_slash) {
        return caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
    }
    let cleaned = trim_cutset(&path_lossy, "/");
    for part in cleaned.split('/').rev() {
        let candidate = part.strip_suffix(".html").unwrap_or(part);
        if numeric_id_re().is_match(candidate) {
            return candidate.to_string();
        }
        if let Some(pos) = candidate.find('-') {
            let tail = &candidate[pos + 1..];
            if numeric_id_re().is_match(tail) {
                return tail.to_string();
            }
        }
    }
    if let Some(id) = query_get(&parsed.raw_query, "id")
        && numeric_id_re().is_match(&id)
    {
        return id;
    }
    String::new()
}

/// maccmsNormalizePlaybackURL：反转义 \/、去尾部标点、解码 Unicode 编码目录。
fn maccms_normalize_playback_url(raw: &str) -> String {
    let mut raw = raw.replace("\\/", "/").trim().to_string();
    raw = trim_cutset(&raw, ",\\。，;；");
    raw = raw.trim().to_string();
    if raw.is_empty() {
        return String::new();
    }
    if raw.contains("p.") || raw.contains("c1.") {
        let parts: Vec<&str> = raw.split('/').collect();
        if parts.len() >= 3 {
            let base = parts[..parts.len() - 2].join("/");
            let folder = parts[parts.len() - 2];
            let decoded = maccms_decode_unicode(folder);
            if decoded != folder {
                return format!(
                    "{}/{}/index.m3u8",
                    base,
                    escape(decoded.as_bytes(), Mode::PathSegment)
                );
            }
        }
    }
    raw
}

/// maccmsDecodeUnicode：把播放地址里的 Unicode 转义还原成中文目录名。
fn maccms_decode_unicode(value: &str) -> String {
    unicode_escape_re()
        .replace_all(value, |caps: &regex::Captures| {
            let hex = caps.get(1).map(|m| m.as_str()).unwrap_or("0");
            let n = u32::from_str_radix(hex, 16).unwrap_or(0);
            // Go string(rune(n))：代理区落成 U+FFFD。
            char::from_u32(n).unwrap_or('\u{FFFD}').to_string()
        })
        .to_string()
}

// ---------- 桥接导出（与 core/portapi_xbpq.go 一一对应） ----------

/// Port of `PortParseXBPQRule` (`core/portapi_xbpq.go:114`).
pub fn port_parse_xbpq_rule(text: String) -> Result<String, String> {
    let text = text.trim();
    let mut ok = false;
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    if !text.is_empty() && text.len() <= CUSTOM_SOURCE_MAX_BYTES {
        let mut work = text.to_string();
        // @long-text:"{...}" 形态：把引用段拼回主 JSON（只做结构合并）。
        if let Some(index) = work.find("@long-text:") {
            let head = xbpq_trim_trailing_comma(&work[..index]);
            let tail = &work[index..];
            if go_parse(head.as_bytes()).is_ok() {
                let embedded = xbpq_extract_long_text(tail);
                if !embedded.is_empty() {
                    let merged = xbpq_merge_long_text(&head, &embedded)?;
                    if !merged.is_empty() {
                        work = merged;
                    }
                }
            }
        }
        let decoded = match go_parse(work.as_bytes()) {
            Ok(n) => Some(n),
            Err(_) => {
                let repaired = xbpq_trim_trailing_comma(&work);
                go_parse(repaired.as_bytes()).ok()
            }
        };
        if let Some(node) = decoded {
            match node.kind {
                Kind::Object => collect_sorted(&node, &mut fields),
                Kind::Array => {
                    for entry in &node.arr {
                        if entry.kind == Kind::Object {
                            collect_sorted(entry, &mut fields);
                        }
                    }
                }
                _ => {}
            }
        }
        if fields.get("主页url").is_some_and(|v| !v.is_empty())
            || fields.get("首页url").is_some_and(|v| !v.is_empty())
            || fields.get("请求").is_some_and(|v| !v.is_empty())
            || fields.get("分类url").is_some_and(|v| !v.is_empty())
            || fields.get("分类Url").is_some_and(|v| !v.is_empty())
        {
            ok = true;
        }
    }
    if ok {
        xbpq_apply_template(&mut fields);
    }
    if !ok {
        return Ok("{\"ok\":false,\"fields\":null}".to_string());
    }
    let entries: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{}:{}", go_quote(k), go_quote(v)))
        .collect();
    Ok(format!(
        "{{\"ok\":true,\"fields\":{{{}}}}}",
        entries.join(",")
    ))
}

/// Port of `PortXbpqNormalizeKey` (`core/portapi_xbpq.go:170`).
pub fn port_xbpq_normalize_key(key: String) -> Result<String, String> {
    Ok(xbpq_normalize_key(&key))
}

/// Port of `PortXbpqNormalizeValue` (`core/portapi_xbpq.go:173`).
pub fn port_xbpq_normalize_value(value: String) -> Result<String, String> {
    Ok(xbpq_normalize_value(&value))
}

/// Port of `PortXbpqStringValue` (`core/portapi_xbpq.go:176`).
pub fn port_xbpq_string_value(value_json: String) -> Result<String, String> {
    match go_parse(value_json.as_bytes()) {
        Ok(node) => Ok(xbpq_string_value(&node)),
        Err(_) => Ok(String::new()),
    }
}

/// Port of `PortXbpqExtractLongText` (`core/portapi_xbpq.go:185`).
pub fn port_xbpq_extract_long_text(tail: String) -> Result<String, String> {
    Ok(xbpq_extract_long_text(&tail))
}

/// Port of `PortXbpqTrimTrailingComma` (`core/portapi_xbpq.go:188`).
pub fn port_xbpq_trim_trailing_comma(text: String) -> Result<String, String> {
    Ok(xbpq_trim_trailing_comma(&text))
}

/// Port of `PortXbpqMergeLongText` (`core/portapi_xbpq.go:191`).
pub fn port_xbpq_merge_long_text(head: String, embedded: String) -> Result<String, String> {
    xbpq_merge_long_text(&head, &embedded)
}

/// Port of `PortXbpqField` (`core/portapi_xbpq.go:194`).
pub fn port_xbpq_field(rule_json: String, names_json: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    let names = match go_parse(names_json.as_bytes()) {
        Ok(n) => match decode_string_vec_strict(&n) {
            Ok(Some(v)) => v,
            Ok(None) => Vec::new(),
            Err(()) => return Ok(String::new()),
        },
        Err(_) => return Ok(String::new()),
    };
    let name_refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    Ok(field_lookup(&fields, &name_refs))
}

/// Port of `PortXbpqHomeURL` (`core/portapi_xbpq.go:207`).
pub fn port_xbpq_home_url(rule_json: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    let mut value = field_lookup(&fields, &["主页url", "首页url", "请求"]);
    if value.is_empty() {
        // 简写规则：主页从 分类url/搜索url 的站点根推导。
        for alt in ["分类url", "分类Url", "搜索url"] {
            let category = field_lookup(&fields, &[alt]);
            if category.starts_with("http") {
                value = xbpq_host_origin(&category);
                break;
            }
        }
    }
    if value.is_empty() {
        return Ok(String::new());
    }
    if !value.contains("://") {
        value = format!("https://{value}");
    }
    let mut parsed = match url_parse(&value) {
        Ok(u) => u,
        Err(_) => return Ok(String::new()),
    };
    if parsed.host.is_empty() {
        return Ok(String::new());
    }
    while parsed.path.last() == Some(&b'/') {
        parsed.path.pop();
    }
    parsed.raw_query = String::new();
    parsed.force_query = false;
    parsed.fragment.clear();
    parsed.raw_fragment.clear();
    Ok(parsed.to_url_string())
}

/// Port of `PortXbpqUserAgent` (`core/portapi_xbpq.go:216`).
pub fn port_xbpq_user_agent(rule_json: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    let mut value = field_lookup(&fields, &["请求头", "User-Agent", "UA"]);
    if value.is_empty() {
        return Ok(String::new());
    }
    let lower = go_to_lower(&value);
    if let Some(index) = lower.find("user-agent") {
        value = value[index + "user-agent".len()..].trim().to_string();
        value = trim_left_cutset(&value, "$:：= \t");
        let first = go_fields(&value);
        if first.len() == 1 {
            value = first[0].clone();
        }
    }
    if value.is_empty() || value.len() > 240 || value.contains(['\r', '\n', '\0']) {
        return Ok(String::new());
    }
    Ok(value)
}

/// Port of `PortXbpqValidHeaderName` (`core/portapi_xbpq.go:225`).
pub fn port_xbpq_valid_header_name(name: String) -> Result<bool, String> {
    if name.is_empty() || name.len() > 64 {
        return Ok(false);
    }
    for &b in name.as_bytes() {
        if !(b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Port of `PortXbpqParseHeaderSet` (`core/portapi_xbpq.go:228`).
pub fn port_xbpq_parse_header_set(raw: String) -> Result<String, String> {
    match xbpq_parse_header_set(&raw) {
        None => Ok("null".to_string()),
        Some(headers) => Ok(marshal_string_map(&headers)),
    }
}

/// xbpqParseHeaderSet：# 或换行或 || 分隔，$ : = 三种键值写法。
fn xbpq_parse_header_set(raw: &str) -> Option<BTreeMap<String, String>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    let replaced = replacer(&[("\r\n", "#"), ("\n", "#"), ("||", "#")], raw);
    for entry in replaced.split('#') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let mut found: Option<(String, String)> = None;
        for sep in ["$", "：", ":", "="] {
            if let Some(pos) = entry.find(sep) {
                let head = &entry[..pos];
                let tail = &entry[pos + sep.len()..];
                if xbpq_valid_header_name(head.trim()) {
                    found = Some((head.to_string(), tail.to_string()));
                    break;
                }
            }
        }
        let Some((name, value)) = found else {
            continue;
        };
        let name = name.trim().to_string();
        let value = value.trim().to_string();
        if value.is_empty() || value.len() > 2048 {
            continue;
        }
        if value.contains(['\r', '\n', '\0']) {
            continue;
        }
        headers.insert(canonical_header_key(&name), value);
    }
    if headers.is_empty() {
        None
    } else {
        Some(headers)
    }
}

fn xbpq_valid_header_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    for &b in name.as_bytes() {
        if !(b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return false;
        }
    }
    true
}

/// Port of `PortXbpqHeaderValue` (`core/portapi_xbpq.go:242`).
pub fn port_xbpq_header_value(headers_json: String, name: String) -> Result<String, String> {
    let headers = match go_parse(headers_json.as_bytes()) {
        Ok(n) => match decode_string_map_strict(&n) {
            Ok(m) => m,
            Err(()) => return Ok(String::new()),
        },
        Err(_) => return Ok(String::new()),
    };
    for (key, value) in &headers {
        if equal_fold(key, &name) {
            return Ok(value.clone());
        }
    }
    Ok(String::new())
}

/// Port of `PortXbpqPlayReferer` (`core/portapi_xbpq.go:261`).
pub fn port_xbpq_play_referer(rule_json: String, fallback: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(fallback),
    };
    // playHeaderSet：头部集合 + 播放请求头合并，后者优先。
    let site = xbpq_parse_header_set(&field_lookup(
        &fields,
        &["头部集合", "请求头集合", "Headers"],
    ));
    let play = xbpq_parse_header_set(&field_lookup(&fields, &["播放请求头", "播放头部集合"]));
    let mut merged = site.unwrap_or_default();
    if let Some(play) = play {
        for (k, v) in play {
            merged.insert(k, v);
        }
    }
    for (key, value) in &merged {
        if equal_fold(key, "Referer") {
            if !value.is_empty() {
                return Ok(value.clone());
            }
            break;
        }
    }
    Ok(fallback)
}

/// Port of `PortXbpqSplitUnescaped` (`core/portapi_xbpq.go:270`).
pub fn port_xbpq_split_unescaped(s: String, sep: String) -> Result<String, String> {
    Ok(marshal_string_vec(Some(&xbpq_split_unescaped(&s, &sep))))
}

/// Port of `PortXbpqUnescape` (`core/portapi_xbpq.go:279`).
pub fn port_xbpq_unescape(s: String) -> Result<String, String> {
    Ok(xbpq_unescape(&s))
}

/// Port of `PortXbpqMatchStart` (`core/portapi_xbpq.go:283`).
pub fn port_xbpq_match_start(pattern: String, source: String) -> Result<i64, String> {
    if pattern.is_empty() {
        return Ok(-1);
    }
    let anchor = compile_anchor(&pattern);
    Ok(match_start(&anchor, &source))
}

/// Port of `PortXbpqMatchEnd` (`core/portapi_xbpq.go:291`).
pub fn port_xbpq_match_end(pattern: String, source: String) -> Result<i64, String> {
    if pattern.is_empty() {
        return Ok(-1);
    }
    let anchor = compile_anchor(&pattern);
    Ok(match_end(&anchor, &source))
}

/// Port of `PortXbpqTrimModifier` (`core/portapi_xbpq.go:299`).
pub fn port_xbpq_trim_modifier(token: String) -> Result<String, String> {
    let (rest, mods) = xbpq_trim_modifier(&token);
    let mods_out = if mods.is_empty() { None } else { Some(mods) };
    Ok(format!(
        "{{\"rest\":{},\"mods\":{}}}",
        go_quote(&rest),
        marshal_steps(mods_out.as_deref())
    ))
}

/// Port of `PortXbpqSplitList` (`core/portapi_xbpq.go:323`).
pub fn port_xbpq_split_list(payload: String) -> Result<String, String> {
    let out = xbpq_split_list(&payload);
    Ok(marshal_string_vec(if out.is_empty() {
        None
    } else {
        Some(&out)
    }))
}

/// Port of `PortXbpqParseSteps` (`core/portapi_xbpq.go:332`).
pub fn port_xbpq_parse_steps(pattern: String) -> Result<String, String> {
    let steps = xbpq_parse_steps(&pattern);
    Ok(marshal_steps(if steps.is_empty() {
        None
    } else {
        Some(&steps)
    }))
}

/// Port of `PortXbpqSplitTopLevelPlus` (`core/portapi_xbpq.go:337`).
pub fn port_xbpq_split_top_level_plus(pattern: String) -> Result<String, String> {
    Ok(match xbpq_split_top_level_plus(&pattern) {
        None => "null".to_string(),
        Some(v) => marshal_string_vec(Some(&v)),
    })
}

/// Port of `PortXbpqConcatCut` (`core/portapi_xbpq.go:346`).
pub fn port_xbpq_concat_cut(source: String, pattern: String) -> Result<String, String> {
    let (ok, value) = match xbpq_concat_cut(&source, &pattern) {
        Some(v) => (true, v),
        None => (false, String::new()),
    };
    Ok(format!("{{\"ok\":{},\"value\":{}}}", ok, go_quote(&value)))
}

/// Port of `PortXbpqCutOnce` (`core/portapi_xbpq.go:359`).
pub fn port_xbpq_cut_once(source: String, pattern: String) -> Result<String, String> {
    Ok(xbpq_cut_once(&source, &pattern))
}

/// Port of `PortXbpqFinishSegment` (`core/portapi_xbpq.go:367`).
pub fn port_xbpq_finish_segment(segment: String, step_json: String) -> Result<String, String> {
    let steps = match go_parse(step_json.as_bytes()) {
        Ok(n) => decode_steps(&n),
        Err(_) => Vec::new(),
    };
    if steps.len() != 1 {
        return Ok(String::new());
    }
    Ok(xbpq_finish_segment(&segment, &steps[0]))
}

/// Port of `PortXbpqApplyStepOnce` (`core/portapi_xbpq.go:376`).
pub fn port_xbpq_apply_step_once(source: String, step_json: String) -> Result<String, String> {
    let steps = match go_parse(step_json.as_bytes()) {
        Ok(n) => decode_steps(&n),
        Err(_) => Vec::new(),
    };
    let (ok, value) = if steps.len() == 1 {
        let (v, o) = xbpq_apply_step_once(&source, &steps[0]);
        (o, v)
    } else {
        (false, String::new())
    };
    Ok(format!("{{\"ok\":{},\"value\":{}}}", ok, go_quote(&value)))
}

/// Port of `PortXbpqApplyStepScan` (`core/portapi_xbpq.go:394`).
pub fn port_xbpq_apply_step_scan(source: String, step_json: String) -> Result<String, String> {
    let steps = match go_parse(step_json.as_bytes()) {
        Ok(n) => decode_steps(&n),
        Err(_) => Vec::new(),
    };
    let (ok, segment, consumed) = if steps.len() == 1 {
        let (s, c, o) = xbpq_apply_step_scan(&source, &steps[0]);
        (o, s, c)
    } else {
        (false, String::new(), 0)
    };
    Ok(format!(
        "{{\"ok\":{},\"segment\":{},\"consumed\":{}}}",
        ok,
        go_quote(&segment),
        consumed
    ))
}

/// Port of `PortXbpqList` (`core/portapi_xbpq.go:412`).
pub fn port_xbpq_list(source: String, pattern: String) -> Result<String, String> {
    let out = xbpq_list(&source, &pattern);
    Ok(marshal_string_vec(if out.is_empty() {
        None
    } else {
        Some(&out)
    }))
}

/// Port of `PortXbpqOrderItems` (`core/portapi_xbpq.go:421`).
pub fn port_xbpq_order_items(items_json: String, order_json: String) -> Result<String, String> {
    let items = match go_parse(items_json.as_bytes()) {
        Ok(n) => decode_string_vec_lenient(&n),
        Err(_) => Vec::new(),
    };
    let order = match go_parse(order_json.as_bytes()) {
        Ok(n) => decode_string_vec_lenient(&n),
        Err(_) => Vec::new(),
    };
    // Go：append([]string{}, items...) 恒非 nil → 空输入输出 []。
    let out = xbpq_order_items(&items, &order);
    Ok(marshal_string_vec(Some(&out)))
}

/// Port of `PortXbpqRenderURL` (`core/portapi_xbpq.go:436`).
pub fn port_xbpq_render_url(
    template: String,
    base: String,
    values_json: String,
) -> Result<String, String> {
    let values = match go_parse(values_json.as_bytes()) {
        Ok(n) => decode_string_map_lenient(&n),
        Err(_) => BTreeMap::new(),
    };
    Ok(xbpq_render_url(&template, &base, &values))
}

/// Port of `PortXbpqJoinLink` (`core/portapi_xbpq.go:443`).
pub fn port_xbpq_join_link(page_url: String, raw: String) -> Result<String, String> {
    Ok(xbpq_join_link(&page_url, &raw))
}

/// Port of `PortXbpqIDFromLink` (`core/portapi_xbpq.go:446`).
pub fn port_xbpq_id_from_link(link: String, numeric: bool) -> Result<String, String> {
    Ok(xbpq_id_from_link(&link, numeric))
}

/// Port of `PortXbpqLinkFromID` (`core/portapi_xbpq.go:451`).
pub fn port_xbpq_link_from_id(base: String, id: String) -> Result<String, String> {
    Ok(xbpq_link_from_id(&base, &id))
}

/// Port of `PortXbpqCleanText` (`core/portapi_xbpq.go:454`).
pub fn port_xbpq_clean_text(value: String) -> Result<String, String> {
    Ok(xbpq_clean_text(&value))
}

/// Port of `PortXbpqRuleCategories` (`core/portapi_xbpq.go:457`).
pub fn port_xbpq_rule_categories(rule_json: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok("null".to_string()),
    };
    match xbpq_rule_categories(&fields) {
        None => Ok("null".to_string()),
        Some(categories) => {
            let parts: Vec<String> = categories
                .iter()
                .map(|(id, name)| {
                    format!("{{\"id\":{},\"name\":{}}}", go_quote(id), go_quote(name))
                })
                .collect();
            Ok(format!("[{}]", parts.join(",")))
        }
    }
}

/// Port of `PortXbpqCategoryURL` (`core/portapi_xbpq.go:474`).
pub fn port_xbpq_category_url(
    rule_json: String,
    base: String,
    category_id: String,
    page: i64,
) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    Ok(xbpq_category_url(&fields, &base, &category_id, page))
}

/// Port of `PortXbpqArrayMismatchHint` (`core/portapi_xbpq.go:483`).
pub fn port_xbpq_array_mismatch_hint(rule_json: String, prefix: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        // 规则解不出时等价于空规则：数组字段缺失走同一提示。
        None => return Ok(format!("规则没有「{prefix}数组」字段")),
    };
    Ok(xbpq_array_mismatch_hint(&fields, &prefix))
}

/// Port of `PortXbpqComposeSpec` (`core/portapi_xbpq.go:493`).
pub fn port_xbpq_compose_spec(
    address: String,
    method: String,
    body: String,
) -> Result<String, String> {
    Ok(xbpq_compose_spec(&address, &method, &body))
}

/// Port of `PortXbpqJumpValue` (`core/portapi_xbpq.go:498`).
pub fn port_xbpq_jump_value(body: String, jump: String) -> Result<String, String> {
    Ok(xbpq_jump_value(&body, &jump))
}

/// Port of `PortXbpqJumpCandidates` (`core/portapi_xbpq.go:501`).
pub fn port_xbpq_jump_candidates(body: String, jump: String) -> Result<String, String> {
    let out = xbpq_jump_candidates(&body, &jump);
    Ok(marshal_string_vec(if out.is_empty() {
        None
    } else {
        Some(&out)
    }))
}

/// Port of `PortDedupeStrings` (`core/portapi_xbpq.go:510`).
pub fn port_dedupe_strings(values_json: String) -> Result<String, String> {
    let values = match go_parse(values_json.as_bytes()) {
        Ok(n) => match decode_string_vec_strict(&n) {
            Ok(Some(v)) => v,
            Ok(None) => Vec::new(),
            Err(()) => return Ok("null".to_string()),
        },
        Err(_) => return Ok("null".to_string()),
    };
    let out = dedupe_strings(&values);
    Ok(marshal_string_vec(if out.is_empty() {
        None
    } else {
        Some(&out)
    }))
}

/// Port of `PortXbpqJSONField` (`core/portapi_xbpq.go:523`).
pub fn port_xbpq_json_field(item_json: String, pattern: String) -> Result<String, String> {
    let node = match go_parse(item_json.as_bytes()) {
        Ok(n) if n.kind == Kind::Object => n,
        Ok(n) if n.kind == Kind::Null => return Ok(String::new()),
        _ => return Ok(String::new()),
    };
    let mut key = xbpq_cut_once(&pattern, "\"&&\"");
    if key.is_empty() {
        key = replacer(&[("\"", ""), (":", ""), ("&&", ""), ("+", "")], &pattern)
            .trim()
            .to_string();
    }
    let mut entries = dedup_obj(&node);
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, value) in entries {
        if equal_fold(name.trim(), &key) {
            return Ok(xbpq_string_value(&value));
        }
    }
    Ok(String::new())
}

/// Port of `PortXbpqAgent` (`core/portapi_xbpq.go:547`).
pub fn port_xbpq_agent(agent: String) -> Result<String, String> {
    Ok(xbpq_agent(&agent))
}

/// Port of `PortXbpqMergeHeaders` (`core/portapi_xbpq.go:550`).
pub fn port_xbpq_merge_headers(groups_json: String) -> Result<String, String> {
    let node = match go_parse(groups_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("null".to_string()),
    };
    let groups: Vec<BTreeMap<String, String>> = match node.kind {
        Kind::Null => Vec::new(),
        Kind::Array => {
            let mut out = Vec::new();
            for elem in &node.arr {
                match elem.kind {
                    Kind::Null => out.push(BTreeMap::new()),
                    Kind::Object => match decode_string_map_strict(elem) {
                        Ok(m) => out.push(m),
                        Err(()) => return Ok("null".to_string()),
                    },
                    _ => return Ok("null".to_string()),
                }
            }
            out
        }
        _ => return Ok("null".to_string()),
    };
    match xbpq_merge_headers(&groups) {
        None => Ok("null".to_string()),
        Some(merged) => Ok(marshal_string_map(&merged)),
    }
}

/// Port of `PortXbpqSplitSpec` (`core/portapi_xbpq.go:567`).
pub fn port_xbpq_split_spec(raw: String) -> Result<String, String> {
    let (address, method, body) = xbpq_split_spec(&raw);
    Ok(format!(
        "{{\"address\":{},\"method\":{},\"body\":{}}}",
        go_quote(&address),
        go_quote(&method),
        go_quote(&body)
    ))
}

/// Port of `PortXbpqHostOrigin` (`core/portapi_xbpq.go:581`).
pub fn port_xbpq_host_origin(address: String) -> Result<String, String> {
    Ok(xbpq_host_origin(&address))
}

/// Port of `PortXbpqCleanEmptySegments` (`core/portapi_xbpq.go:584`).
pub fn port_xbpq_clean_empty_segments(address: String) -> Result<String, String> {
    Ok(xbpq_clean_empty_segments(&address))
}

/// Port of `PortXbpqEpisodes` (`core/portapi_xbpq.go:587`).
pub fn port_xbpq_episodes(
    body: String,
    page_url: String,
    rule_json: String,
) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok("null".to_string()),
    };
    let episodes = xbpq_episodes(&body, &page_url, &fields);
    if episodes.is_empty() {
        return Ok("null".to_string());
    }
    let parts: Vec<String> = episodes
        .iter()
        .map(|e| {
            format!(
                "{{\"title\":{},\"url\":{}}}",
                go_quote(&e.title),
                go_quote(&e.url)
            )
        })
        .collect();
    Ok(format!("[{}]", parts.join(",")))
}

/// Port of `PortXbpqJSONPathValue` (`core/portapi_xbpq.go:616`).
pub fn port_xbpq_json_path_value(source: String, path: String) -> Result<String, String> {
    match xbpq_json_path_value(&source, &path) {
        None => Ok("{\"ok\":false,\"value\":null}".to_string()),
        Some(v) => Ok(format!("{{\"ok\":true,\"value\":{}}}", marshal_any(&v))),
    }
}

/// Port of `PortXbpqJSONStringValue` (`core/portapi_xbpq.go:629`).
pub fn port_xbpq_json_string_value(source: String, path: String) -> Result<String, String> {
    Ok(xbpq_json_string_value(&source, &path))
}

/// Port of `PortXbpqJSONPathRaw` (`core/portapi_xbpq.go:634`).
pub fn port_xbpq_json_path_raw(source: String, path: String) -> Result<String, String> {
    Ok(xbpq_json_path_raw(&source, &path))
}

/// Port of `PortXbpqJSONArrayItems` (`core/portapi_xbpq.go:637`).
pub fn port_xbpq_json_array_items(source: String, path: String) -> Result<String, String> {
    let out = xbpq_json_array_items(&source, &path);
    Ok(marshal_string_vec(if out.is_empty() {
        None
    } else {
        Some(&out)
    }))
}

/// Port of `PortXbpqJSONLikely` (`core/portapi_xbpq.go:646`).
pub fn port_xbpq_json_likely(source: String) -> Result<bool, String> {
    Ok(xbpq_json_likely(&source))
}

/// Port of `PortXbpqIsJSONPattern` (`core/portapi_xbpq.go:649`).
pub fn port_xbpq_is_json_pattern(pattern: String) -> Result<bool, String> {
    Ok(xbpq_is_json_pattern(&pattern))
}

/// Port of `PortXbpqDecodeBase64Segment` (`core/portapi_xbpq.go:652`).
pub fn port_xbpq_decode_base64_segment(s: String) -> Result<String, String> {
    Ok(xbpq_decode_base64_segment(&s))
}

/// Port of `PortXbpqBase64Wrapper` (`core/portapi_xbpq.go:655`).
pub fn port_xbpq_base64_wrapper(pattern: String) -> Result<String, String> {
    match xbpq_base64_wrapper(&pattern) {
        None => Ok("{\"ok\":false,\"inner\":\"\"}".to_string()),
        Some(inner) => Ok(format!("{{\"ok\":true,\"inner\":{}}}", go_quote(&inner))),
    }
}

/// Port of `PortMaccmsSourceIDFromURL` (`core/portapi_xbpq.go:670`).
pub fn port_maccms_source_id_from_url(link: String) -> Result<String, String> {
    Ok(maccms_source_id_from_url(&link))
}

/// Port of `PortMaccmsNormalizePlaybackURL` (`core/portapi_xbpq.go:673`).
pub fn port_maccms_normalize_playback_url(raw: String) -> Result<String, String> {
    Ok(maccms_normalize_playback_url(&raw))
}

/// Port of `PortMaccmsDecodeUnicode` (`core/portapi_xbpq.go:676`).
pub fn port_maccms_decode_unicode(value: String) -> Result<String, String> {
    Ok(maccms_decode_unicode(&value))
}

// ---------- 令牌续期族（provider_xbpq_token.go 纯函数；网络刷新与缓存按范围跳过） ----------

use go_compat::gob64::b64_decode_std;
use go_compat::gocrypto::base64_std;

/// Go: xbpqRule.tokenRefreshEndpoint —— 刷新接口地址；未配置或非法时返回空。
fn token_refresh_endpoint(fields: &BTreeMap<String, String>, base: &str) -> String {
    let raw = field_lookup(fields, &["刷新地址", "令牌刷新地址", "刷新url", "刷新接口"])
        .trim()
        .to_string();
    if raw.is_empty() {
        return String::new();
    }
    if raw.starts_with('/') {
        let home = home_url_value(fields);
        let pick = if base.is_empty() { home.as_str() } else { base };
        let origin = xbpq_host_origin(pick);
        let origin = origin.trim_end_matches('/').to_string();
        if origin.is_empty() {
            return String::new();
        }
        return format!("{origin}{raw}");
    }
    if !raw.starts_with("http") {
        return String::new();
    }
    raw
}

/// xbpqRule.homeURL 的内部取值（与 port_xbpq_home_url 同逻辑，复用其实现）。
fn home_url_value(fields: &BTreeMap<String, String>) -> String {
    let mut value = field_lookup(fields, &["主页url", "首页url", "请求"]);
    if value.is_empty() {
        for alt in ["分类url", "分类Url", "搜索url"] {
            let category = field_lookup(fields, &[alt]);
            if category.starts_with("http") {
                value = xbpq_host_origin(&category);
                break;
            }
        }
    }
    if value.is_empty() {
        return String::new();
    }
    if !value.contains("://") {
        value = format!("https://{value}");
    }
    let mut parsed = match url_parse(&value) {
        Ok(u) => u,
        Err(_) => return String::new(),
    };
    if parsed.host.is_empty() {
        return String::new();
    }
    while parsed.path.last() == Some(&b'/') {
        parsed.path.pop();
    }
    parsed.raw_query = String::new();
    parsed.force_query = false;
    parsed.fragment.clear();
    parsed.raw_fragment.clear();
    parsed.to_url_string()
}

/// Go: xbpqRule.tokenRefreshValue。
fn token_refresh_value(fields: &BTreeMap<String, String>) -> String {
    field_lookup(
        fields,
        &["刷新令牌", "refreshToken", "刷新token", "令牌刷新值"],
    )
    .trim()
    .to_string()
}

/// Go: xbpqRule.tokenAccessPath。
fn token_access_path(fields: &BTreeMap<String, String>) -> String {
    let path = field_lookup(fields, &["令牌路径", "新令牌路径", "访问令牌路径"])
        .trim()
        .to_string();
    if !path.is_empty() {
        return path;
    }
    "data.token".to_string()
}

/// Go: xbpqRule.tokenRefreshPath。
fn token_refresh_path(fields: &BTreeMap<String, String>) -> String {
    let path = field_lookup(fields, &["刷新令牌路径", "新刷新令牌路径"])
        .trim()
        .to_string();
    if !path.is_empty() {
        return path;
    }
    "data.refreshToken".to_string()
}

/// Go: xbpqFormatHeaderSet —— 头部表还原成 `名$值#名$值` 写法（按键排序）。
fn xbpq_format_header_set(headers: &BTreeMap<String, String>) -> String {
    if headers.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = headers
        .iter()
        .map(|(name, value)| format!("{name}${value}"))
        .collect();
    parts.join("#")
}

/// Go: xbpqHeaderSetWithToken —— 头部集合里的 Authorization 换成新令牌。
fn xbpq_header_set_with_token(raw: &str, access: &str) -> String {
    let mut headers = xbpq_parse_header_set(raw).unwrap_or_default();
    headers.insert("Authorization".to_string(), format!("Bearer {access}"));
    xbpq_format_header_set(&headers)
}

/// Go: xbpqRuleWithToken —— 返回替换了新令牌的规则副本（不改原规则）。
fn xbpq_rule_with_token(
    fields: &BTreeMap<String, String>,
    access: &str,
    refresh: &str,
) -> BTreeMap<String, String> {
    let mut next = fields.clone();
    let header_raw = field_lookup(fields, &["头部集合", "头部集合"]);
    next.insert(
        xbpq_normalize_key("头部集合"),
        xbpq_header_set_with_token(&header_raw, access),
    );
    if !refresh.is_empty() {
        next.insert(xbpq_normalize_key("刷新令牌"), refresh.to_string());
    }
    next
}

/// Port of `PortXbpqTokenRefreshEndpoint` (`core/portapi_xbpq.go:681`).
pub fn port_xbpq_token_refresh_endpoint(rule_json: String, base: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    Ok(token_refresh_endpoint(&fields, &base))
}

/// Port of `PortXbpqTokenRefreshValue` (`core/portapi_xbpq.go:690`).
pub fn port_xbpq_token_refresh_value(rule_json: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    Ok(token_refresh_value(&fields))
}

/// Port of `PortXbpqTokenAccessPath` (`core/portapi_xbpq.go:699`).
pub fn port_xbpq_token_access_path(rule_json: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    Ok(token_access_path(&fields))
}

/// Port of `PortXbpqTokenRefreshPath` (`core/portapi_xbpq.go:708`).
pub fn port_xbpq_token_refresh_path(rule_json: String) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(String::new()),
    };
    Ok(token_refresh_path(&fields))
}

/// Port of `PortXbpqFormatHeaderSet` (`core/portapi_xbpq.go:717`).
pub fn port_xbpq_format_header_set(headers_json: String) -> Result<String, String> {
    let node = match go_parse(headers_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    let headers = match decode_string_map_strict(&node) {
        Ok(m) => m,
        Err(_) => return Ok(String::new()),
    };
    Ok(xbpq_format_header_set(&headers))
}

/// Port of `PortXbpqHeaderSetWithToken` (`core/portapi_xbpq.go:726`).
pub fn port_xbpq_header_set_with_token(raw: String, access: String) -> Result<String, String> {
    Ok(xbpq_header_set_with_token(&raw, &access))
}

/// Port of `PortXbpqRuleWithToken` (`core/portapi_xbpq.go:732`).
pub fn port_xbpq_rule_with_token(
    rule_json: String,
    access: String,
    refresh: String,
) -> Result<String, String> {
    let fields = match decode_rule_fields(&rule_json) {
        Some(f) => f,
        None => return Ok(rule_json),
    };
    let next = xbpq_rule_with_token(&fields, &access, &refresh);
    // Go 包装层 marshal {"fields": ...} 信封（与入参同构）。
    Ok(format!("{{\"fields\":{}}}", marshal_string_map(&next)))
}

// ---------- xbpqMediaToProvider（provider_xbpq_source.go） ----------

/// providerMedia / provider.Media 的桥接解码值。bytes 用 Option 区分
/// nil（JSON null 或缺省）与空切片（空串）。
#[derive(Default, Clone)]
struct BridgeMedia {
    url: String,
    referer: String,
    duration: i64,
    playlist: String,
    hls_key: Option<Vec<u8>>,
    cenc_key: Option<Vec<u8>>,
    quality: i64,
    variants: Option<Vec<BridgeMedia>>,
}

/// Go json.Unmarshal 的 []byte 字段：标准 base64 字符串；null → None。
fn decode_b64_field(node: &Node) -> Result<Option<Vec<u8>>, ()> {
    match node.kind {
        Kind::Null => Ok(None),
        Kind::String => match b64_decode_std(node.str_val.as_bytes()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(_) => Err(()),
        },
        _ => Err(()),
    }
}

/// Go json.Unmarshal 的 int 字段：仅整数字面量（3.0 / 3e2 / 溢出均报错）；null → 跳过。
fn decode_int_field(node: &Node) -> Result<i64, ()> {
    match node.kind {
        Kind::Null => Ok(0),
        Kind::Number => {
            let digits = node.lit.strip_prefix(['+', '-']).unwrap_or(&node.lit);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(());
            }
            node.lit.parse::<i64>().map_err(|_| ())
        }
        _ => Err(()),
    }
}

/// Go json.Unmarshal 的 string 字段：null → 跳过（保持零值）。
fn decode_string_field(node: &Node) -> Result<String, ()> {
    match node.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(node.str_val.clone()),
        _ => Err(()),
    }
}

/// providerMedia JSON → BridgeMedia（Go 大小写折叠字段匹配 + 末键覆盖）。
fn decode_bridge_media(node: &Node) -> Result<BridgeMedia, ()> {
    let mut media = BridgeMedia::default();
    match node.kind {
        Kind::Null => return Ok(media),
        Kind::Object => {}
        _ => return Err(()),
    }
    for (key, value) in &node.obj {
        // Go 结构体字段匹配用 strings.EqualFold（Unicode 简单折叠）。
        let fold = |name: &str| equal_fold(key, name);
        let matched = if fold("url") {
            "url"
        } else if fold("referer") {
            "referer"
        } else if fold("duration") {
            "duration"
        } else if fold("playlist") {
            "playlist"
        } else if fold("hlskey") {
            "hlskey"
        } else if fold("cenckey") {
            "cenckey"
        } else if fold("quality") {
            "quality"
        } else if fold("variants") {
            "variants"
        } else if fold("label") {
            "label"
        } else if fold("official") {
            "official"
        } else {
            ""
        };
        match matched {
            "url" => media.url = decode_string_field(value)?,
            "referer" => media.referer = decode_string_field(value)?,
            "duration" => media.duration = decode_int_field(value)?,
            "playlist" => media.playlist = decode_string_field(value)?,
            "hlskey" => media.hls_key = decode_b64_field(value)?,
            "cenckey" => media.cenc_key = decode_b64_field(value)?,
            "quality" => media.quality = decode_int_field(value)?,
            "variants" => {
                media.variants = match value.kind {
                    Kind::Null => None,
                    Kind::Array => {
                        let mut out = Vec::new();
                        for item in &value.arr {
                            out.push(decode_bridge_media(item)?);
                        }
                        Some(out)
                    }
                    _ => return Err(()),
                }
            }
            // Label / Official / credentials 等其余字段：转换时丢弃，
            // 但类型错误仍会让整体 Unmarshal 失败（Go 语义）。
            "label" => {
                decode_string_field(value)?;
            }
            "official" => match value.kind {
                Kind::Null | Kind::Bool => {}
                _ => return Err(()),
            },
            _ => {}
        }
    }
    Ok(media)
}

/// provider.Media JSON marshal（Go 结构体字段序：URL/Referer/Duration/Playlist/
/// HLSKey/CENCKey/Quality/Variants；nil 切片输出 null）。
fn marshal_bridge_media(media: &BridgeMedia) -> String {
    let mut out = String::from("{\"URL\":");
    out.push_str(&go_quote(&media.url));
    out.push_str(",\"Referer\":");
    out.push_str(&go_quote(&media.referer));
    out.push_str(",\"Duration\":");
    out.push_str(&media.duration.to_string());
    out.push_str(",\"Playlist\":");
    out.push_str(&go_quote(&media.playlist));
    out.push_str(",\"HLSKey\":");
    match &media.hls_key {
        None => out.push_str("null"),
        Some(bytes) => out.push_str(&go_quote(&base64_std(bytes))),
    }
    out.push_str(",\"CENCKey\":");
    match &media.cenc_key {
        None => out.push_str("null"),
        Some(bytes) => out.push_str(&go_quote(&base64_std(bytes))),
    }
    out.push_str(",\"Quality\":");
    out.push_str(&media.quality.to_string());
    out.push_str(",\"Variants\":");
    match &media.variants {
        None => out.push_str("null"),
        Some(variants) => {
            let inner: Vec<String> = variants.iter().map(marshal_bridge_media).collect();
            out.push_str(&format!("[{}]", inner.join(",")));
        }
    }
    out.push('}');
    out
}

/// Go: xbpqMediaToProvider —— 递归拷贝公共字段（丢弃 Label/Official/credentials）。
fn xbpq_media_to_provider(media: &BridgeMedia) -> BridgeMedia {
    // Go 的 converted.Variants 只在 append 时分配：入参空切片时输出仍为 nil
    // （marshal null），与「入参 null」不可区分。
    let variants = match media.variants.as_ref() {
        None => None,
        Some(list) if list.is_empty() => None,
        Some(list) => Some(list.iter().map(xbpq_media_to_provider).collect()),
    };
    BridgeMedia {
        url: media.url.clone(),
        referer: media.referer.clone(),
        duration: media.duration,
        playlist: media.playlist.clone(),
        hls_key: media.hls_key.clone(),
        cenc_key: media.cenc_key.clone(),
        quality: media.quality,
        variants,
    }
}

/// Port of `PortXbpqMediaToProvider` (`core/portapi_xbpq.go:749`).
pub fn port_xbpq_media_to_provider(media_json: String) -> Result<String, String> {
    let node = match go_parse(media_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    let media = match decode_bridge_media(&node) {
        Ok(m) => m,
        Err(_) => return Ok(String::new()),
    };
    Ok(marshal_bridge_media(&xbpq_media_to_provider(&media)))
}
