//! XBPQ 选择器 DOM 引擎 + webhtml DOM 工具族（第 77 单元）。
//!
//! Go 源：core/provider_xbpq.go 的 p:/jsoup: 选择器引擎段
//! （xbpqParseSelector/Part、xbpqPartMatches、xbpqNodeHasAncestorChain、
//! xbpqSelectorNodes、xbpqRenderHTML、xbpqSelectorFirstString/Strings、
//! xbpqPartWithin）+ provider/webhtml.go 的 HTMLAttr/Class/Nodes/FirstClass/Text。
//! DOM 树经 portapi-html-parser-rs 的 Arena 复刻（heitao/maccms 先例），
//! 包装层在文档级解析 HTML 后执行引擎。

use go_compat::json::go_quote;
use portapi_html_parser_rs::dom::{Arena, ELEMENT_NODE, NodeData, TEXT_NODE};
use portapi_html_parser_rs::parse::parse_with_options;
use portapi_html_parser_rs::render::render;
use portapi_html_parser_rs::tokenizer::go_lossy;

use crate::unicode_tables::to_lower;

// ---------- webhtml.go DOM 工具族 ----------

/// Go: provider.HTMLAttr —— 属性键精确匹配取首个值（字节等值）。
fn html_attr_bytes(nd: &NodeData, name: &[u8]) -> Vec<u8> {
    for attribute in &nd.attrs {
        if attribute.key == name {
            return attribute.val.clone();
        }
    }
    Vec::new()
}

fn html_attr(nd: &NodeData, name: &str) -> String {
    go_lossy(&html_attr_bytes(nd, name.as_bytes()))
}

/// Go: provider.HTMLClass —— class 属性按 Fields 拆分后精确匹配。
fn html_class_nd(nd: &NodeData, name: &[u8]) -> bool {
    let class = html_attr_bytes(nd, b"class");
    // strings.Fields 按 Unicode 空白切分；无效字节经 go_lossy 对齐 Go 的
    // Fields（逐 rune 解码，无效字节非空白原样保留）。
    go_lossy(&class)
        .split_whitespace()
        .any(|w| w.as_bytes() == go_lossy(name).as_bytes())
}

/// Go: provider.HTMLNodes —— 栈式 DFS 前序（LastChild→PrevSibling 入栈）。
fn html_nodes(arena: &Arena, root: usize, pred: impl Fn(&NodeData) -> bool) -> Vec<usize> {
    let mut found = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        let nd = arena.get(node);
        if pred(nd) {
            found.push(node);
        }
        let mut child = nd.last_child;
        while let Some(c) = child {
            pending.push(c);
            child = arena.get(c).prev_sibling;
        }
    }
    found
}

/// Go: provider.HTMLFirstClass —— 依次按 class 找第一个匹配节点。
#[allow(dead_code)]
fn html_first_class(arena: &Arena, root: usize, name: &[u8]) -> Option<usize> {
    html_nodes(arena, root, |nd| html_class_nd(nd, name))
        .into_iter()
        .next()
}

/// Go: provider.HTMLText —— 跳过父节点为 script/style 的文本节点，
/// 逐个追加后补空格，最后 Fields join 单空格。
fn html_text(arena: &Arena, root: usize) -> String {
    let mut text = String::new();
    for node in html_nodes(arena, root, |nd| nd.ntype == TEXT_NODE) {
        let nd = arena.get(node);
        if let Some(p) = nd.parent {
            let pd = arena.get(p);
            if pd.data == b"script" || pd.data == b"style" {
                continue;
            }
        }
        text.push_str(&go_lossy(&nd.data));
        text.push(' ');
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------- xbpq 截取引擎共享段（xbpq crate 私有复制先例） ----------

/// xbpqMatchBracket：从右往左找与末尾 ] 配对的 [（不嵌套，简单取最右）。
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

/// xbpqSplitList：按逗号切分并去空白；无有效项返回 None（Go nil）。
fn xbpq_split_list(payload: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for item in payload.split(',') {
        let item = item.trim();
        if !item.is_empty() {
            out.push(item.to_string());
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

// ---------- 选择器结构 ----------

/// Go xbpqSelectorPart。id/classes 保留原始字节（ParseSelectorPart 的
/// index += closing+2 跳字节可能切出半截 rune，Go 侧按字节比较与序列化，
/// 序列化时才做 \ufffd 替换）。
#[derive(Clone, Default)]
struct SelectorPart {
    tag: String,
    classes: Option<Vec<Vec<u8>>>,
    id: Vec<u8>,
    attrs: Option<Vec<(String, String)>>,
    attr: String,
    contains: Option<Vec<String>>,
    not_contains: Option<Vec<String>>,
}

#[derive(Clone, Default)]
struct Selector {
    ancestors: Option<Vec<SelectorPart>>,
    target: SelectorPart,
    extract: String,
}

/// Go strings.ToLower：逐 rune 简单映射（无效字节已由 go_lossy 归 \ufffd）。
fn go_to_lower(s: &str) -> String {
    s.chars().map(to_lower).collect()
}

/// Go: xbpqParseSelectorPart —— 拆方括号段后按 .class / #id / tag 解析。
/// 注意 index += closing+2 会跳过 ] 后一个字节（Go 原样怪癖），base 可能
/// 拼出半截 rune，故 base 按字节累积。
fn parse_selector_part(token: &str) -> Option<SelectorPart> {
    let mut part = SelectorPart::default();
    let mut brackets: Vec<Vec<u8>> = Vec::new();
    let mut base: Vec<u8> = Vec::new();
    let bytes = token.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'[' {
            // strings.IndexByte(token[index:], ']')；<0 整体失败。
            let closing = token[index..].find(']')?;
            brackets.push(bytes[index + 1..index + closing].to_vec());
            index += closing + 2;
            continue;
        }
        base.push(bytes[index]);
        index += 1;
    }
    // name 按 '.' / '#' 切分：全部按字节操作，与 Go IndexByte 语义一致。
    let mut name: &[u8] = &base;
    if let Some(dot) = name.iter().position(|b| *b == b'.') {
        let rest = &name[dot + 1..];
        let mut classes: Option<Vec<Vec<u8>>> = None;
        for class in go_lossy(rest).split('.') {
            if !class.is_empty() {
                classes
                    .get_or_insert_with(Vec::new)
                    .push(class.as_bytes().to_vec());
            }
        }
        part.classes = classes;
        name = &name[..dot];
    }
    if let Some(hash) = name.iter().position(|b| *b == b'#') {
        if name.len() > hash + 1 {
            part.id = name[hash + 1..].to_vec();
        }
        name = &name[..hash];
    }
    if !name.is_empty() {
        part.tag = go_to_lower(&go_lossy(name));
    }
    for bracket in brackets {
        if bracket.is_empty() {
            continue;
        }
        let contains_eq_or_tick = bracket.iter().any(|b| *b == b'=' || *b == b'`');
        if contains_eq_or_tick {
            // strings.Trim(bracket, "`") 去两端反引号，再按首个 = 切。
            let trimmed: Vec<u8> = {
                let mut b = bracket.clone();
                while b.first() == Some(&b'`') {
                    b.remove(0);
                }
                while b.last() == Some(&b'`') {
                    b.pop();
                }
                b
            };
            let eq = trimmed.iter().position(|b| *b == b'=');
            let (key_b, value_b) = match eq {
                Some(p) => (trimmed[..p].to_vec(), trimmed[p + 1..].to_vec()),
                None => (trimmed.clone(), Vec::new()),
            };
            // value = strings.Trim(value, "'\"")：去两端单双引号（按字节）。
            let value: Vec<u8> = {
                let mut v = value_b;
                while v.first() == Some(&b'\'') || v.first() == Some(&b'"') {
                    v.remove(0);
                }
                while v.last() == Some(&b'\'') || v.last() == Some(&b'"') {
                    v.pop();
                }
                v
            };
            part.attrs
                .get_or_insert_with(Vec::new)
                .push((go_to_lower(go_lossy(&key_b).trim()), go_lossy(&value)));
            continue;
        }
        // [href] 简写：直接赋值（后者覆盖前者）。
        part.attr = go_lossy(&bracket);
    }
    Some(part)
}

/// Go: xbpqParseSelector —— p:/jsoup: 前缀 + [包含]/[不包含] 修饰符 +
/// 空格与 > 分级的部件链。
fn parse_selector(pattern: &str) -> Option<Selector> {
    let body: String = match pattern.strip_prefix("p:") {
        Some(rest) => rest.to_string(),
        None => pattern.strip_prefix("jsoup:")?.to_string(),
    };
    let mut body = body;
    let mut contains: Option<Vec<String>> = None;
    let mut not_contains: Option<Vec<String>> = None;
    while body.ends_with(']') {
        let open = xbpq_match_bracket(&body);
        if open < 0 {
            break;
        }
        let open = open as usize;
        let inner = &body[open + 1..body.len() - 1];
        let (word, payload) = match inner.split_once(':') {
            Some((w, p)) => (w, p),
            None => (inner, ""),
        };
        match word.trim() {
            "包含" => {
                contains = merge_opt(contains, xbpq_split_list(payload));
                body = body[..open].trim().to_string();
            }
            "不包含" => {
                not_contains = merge_opt(not_contains, xbpq_split_list(payload));
                body = body[..open].trim().to_string();
            }
            _ => break,
        }
    }
    let mut parsed: Vec<SelectorPart> = Vec::new();
    for token in body.split([' ', '>']) {
        if token.is_empty() {
            continue;
        }
        parsed.push(parse_selector_part(token)?);
    }
    if parsed.is_empty() {
        return None;
    }
    let target = parsed.pop().unwrap();
    // Go：len(parsed)>1 时 ancestors = parsed[:len-1]（非 nil），否则保持 nil。
    let ancestors = if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    };
    let mut selector = Selector {
        ancestors,
        target,
        extract: "text".to_string(),
    };
    selector.target.contains = merge_opt(selector.target.contains, contains);
    selector.target.not_contains = merge_opt(selector.target.not_contains, not_contains);
    Some(selector)
}

/// Go append(a, b...) 的 nil 语义：双 None 保持 None。
fn merge_opt(a: Option<Vec<String>>, b: Option<Vec<String>>) -> Option<Vec<String>> {
    match (a, b) {
        (None, None) => None,
        (a, b) => {
            let mut out = Vec::new();
            out.extend(a.unwrap_or_default());
            out.extend(b.unwrap_or_default());
            Some(out)
        }
    }
}

// ---------- 选择器匹配引擎 ----------

/// Go: xbpqPartMatches —— Element 节点按 tag/id/class/attrs/contains 匹配。
fn part_matches(arena: &Arena, node: usize, part: &SelectorPart, require_attr_value: bool) -> bool {
    let _ = require_attr_value;
    let nd = arena.get(node);
    if nd.ntype != ELEMENT_NODE {
        return false;
    }
    if !part.tag.is_empty() && go_to_lower(&go_lossy(&nd.data)) != part.tag {
        return false;
    }
    if !part.id.is_empty() && html_attr_bytes(nd, b"id") != part.id {
        return false;
    }
    if let Some(classes) = &part.classes {
        for class in classes {
            if !html_class_nd(nd, class) {
                return false;
            }
        }
    }
    if let Some(pairs) = &part.attrs {
        for (key, value) in pairs {
            // EqualFold 取首个命中属性；!found 或 (pair[1]!="" && value 不等) 失败。
            let mut found = false;
            let mut attr_value: Vec<u8> = Vec::new();
            for attribute in &nd.attrs {
                if go_equal_fold(&go_lossy(&attribute.key), key) {
                    found = true;
                    attr_value = attribute.val.clone();
                    break;
                }
            }
            if !found || (!value.is_empty() && attr_value != value.as_bytes()) {
                return false;
            }
        }
    }
    if let Some(words) = &part.contains {
        for word in words {
            if !html_text(arena, node).contains(word.as_str()) {
                return false;
            }
        }
    }
    if let Some(words) = &part.not_contains {
        for word in words {
            if html_text(arena, node).contains(word.as_str()) {
                return false;
            }
        }
    }
    true
}

/// Go strings.EqualFold：完整简单折叠（fold_norm 补 ſ/K/Å/µ 轨道）。
fn go_equal_fold(a: &str, b: &str) -> bool {
    let mut ai = a.chars();
    let mut bi = b.chars();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return true,
            (Some(ca), Some(cb)) => {
                if ca == cb {
                    continue;
                }
                let (fa, fb) = (fold_norm(ca), fold_norm(cb));
                if fa == fb {
                    continue;
                }
                let la: String = fa.to_lowercase().collect();
                let lb: String = fb.to_lowercase().collect();
                if la.chars().count() == 1 && lb.chars().count() == 1 && la == lb {
                    continue;
                }
                return false;
            }
            _ => return false,
        }
    }
}

fn fold_norm(c: char) -> char {
    match c {
        'ſ' => 's',
        '\u{212A}' => 'k',
        '\u{212B}' => '\u{00E5}',
        '\u{00B5}' | '\u{039C}' => '\u{03BC}',
        other => other,
    }
}

/// Go: xbpqNodeHasAncestorChain —— 祖先链按需逐级匹配。
fn node_has_ancestor_chain(arena: &Arena, node: usize, ancestors: &[SelectorPart]) -> bool {
    if ancestors.is_empty() {
        return true;
    }
    let mut need = ancestors.len() as i64 - 1;
    let mut current = arena.get(node).parent;
    while current.is_some() && need >= 0 {
        let cur = current.unwrap();
        let nd = arena.get(cur);
        if nd.ntype == ELEMENT_NODE && part_matches(arena, cur, &ancestors[need as usize], false) {
            need -= 1;
        }
        current = nd.parent;
    }
    need < 0
}

/// Go: xbpqSelectorNodes —— 全量元素节点过滤 target + 祖先链。
fn selector_nodes(arena: &Arena, document: usize, selector: &Selector) -> Vec<usize> {
    let mut found = Vec::new();
    for node in html_nodes(arena, document, |nd| nd.ntype == ELEMENT_NODE) {
        if !part_matches(arena, node, &selector.target, false) {
            continue;
        }
        let ancestors = selector.ancestors.as_deref().unwrap_or(&[]);
        if !node_has_ancestor_chain(arena, node, ancestors) {
            continue;
        }
        found.push(node);
    }
    found
}

/// Go: xbpqRenderHTML —— x/net/html Render（错误忽略，取已写部分）。
fn render_html(arena: &Arena, node: usize) -> String {
    match render(arena, node) {
        Ok(bytes) => String::from_utf8(bytes).unwrap_or_else(|e| go_lossy(e.as_bytes())),
        Err(_) => String::new(),
    }
}

/// Go: xbpqSelectorStrings —— 解析选择器后对整页执行，返回取值列表
/// （None 对应 Go nil）。
fn selector_strings_impl(source_html: &str, pattern: &str) -> Option<Vec<String>> {
    let selector = parse_selector(pattern)?;
    let Ok(parser) = parse_with_options(source_html.as_bytes().to_vec(), true) else {
        return None;
    };
    let arena = &parser.arena;
    let mut values: Option<Vec<String>> = None;
    for node in selector_nodes(arena, parser.doc, &selector) {
        let value = if !selector.target.attr.is_empty() {
            html_attr(arena.get(node), &selector.target.attr)
                .trim()
                .to_string()
        } else if selector.extract == "html" {
            render_html(arena, node)
        } else {
            html_text(arena, node)
        };
        values.get_or_insert_with(Vec::new).push(value);
    }
    values
}

// ---------- JSON marshal（Go encoding/json 对齐） ----------

fn marshal_str_opt(v: &Option<Vec<String>>) -> String {
    match v {
        None => "null".to_string(),
        Some(items) => {
            let inner: Vec<String> = items.iter().map(|s| go_quote(s)).collect();
            format!("[{}]", inner.join(","))
        }
    }
}

fn marshal_bytes_opt(v: &Option<Vec<Vec<u8>>>) -> String {
    match v {
        None => "null".to_string(),
        Some(items) => {
            let inner: Vec<String> = items.iter().map(|s| go_quote(&go_lossy(s))).collect();
            format!("[{}]", inner.join(","))
        }
    }
}

fn marshal_part(part: &SelectorPart) -> String {
    let mut out = String::from("{\"tag\":");
    out.push_str(&go_quote(&part.tag));
    out.push_str(",\"classes\":");
    out.push_str(&marshal_bytes_opt(&part.classes));
    out.push_str(",\"id\":");
    out.push_str(&go_quote(&go_lossy(&part.id)));
    out.push_str(",\"attrs\":");
    match &part.attrs {
        None => out.push_str("null"),
        Some(pairs) => {
            let inner: Vec<String> = pairs
                .iter()
                .map(|(k, v)| format!("[{},{}]", go_quote(k), go_quote(v)))
                .collect();
            out.push_str(&format!("[{}]", inner.join(",")));
        }
    }
    out.push_str(",\"attr\":");
    out.push_str(&go_quote(&part.attr));
    out.push_str(",\"contains\":");
    out.push_str(&marshal_str_opt(&part.contains));
    out.push_str(",\"notContains\":");
    out.push_str(&marshal_str_opt(&part.not_contains));
    out.push('}');
    out
}

fn marshal_selector(selector: &Selector) -> String {
    let mut out = String::from("{\"ancestors\":");
    match &selector.ancestors {
        None => out.push_str("null"),
        Some(parts) => {
            let inner: Vec<String> = parts.iter().map(marshal_part).collect();
            out.push_str(&format!("[{}]", inner.join(",")));
        }
    }
    out.push_str(",\"target\":");
    out.push_str(&marshal_part(&selector.target));
    out.push_str(",\"extract\":");
    out.push_str(&go_quote(&selector.extract));
    out.push('}');
    out
}

// ---------- 导出包装 ----------

/// Port of `PortXbpqParseSelector` (`core/portapi_xbpq_dom.go:46`).
pub fn port_xbpq_parse_selector(pattern: String) -> Result<String, String> {
    Ok(match parse_selector(&pattern) {
        Some(selector) => marshal_selector(&selector),
        None => "null".to_string(),
    })
}

/// Port of `PortXbpqParseSelectorPart` (`core/portapi_xbpq_dom.go:67`).
pub fn port_xbpq_parse_selector_part(token: String) -> Result<String, String> {
    Ok(match parse_selector_part(&token) {
        Some(part) => marshal_part(&part),
        None => "null".to_string(),
    })
}

/// Port of `PortXbpqSelectorStrings` (`core/portapi_xbpq_dom.go:76`).
pub fn port_xbpq_selector_strings(source_html: String, pattern: String) -> Result<String, String> {
    Ok(match selector_strings_impl(&source_html, &pattern) {
        None => "null".to_string(),
        Some(values) => {
            let inner: Vec<String> = values.iter().map(|s| go_quote(s)).collect();
            format!("[{}]", inner.join(","))
        }
    })
}

/// Port of `PortXbpqSelectorFirstString` (`core/portapi_xbpq_dom.go:86`).
pub fn port_xbpq_selector_first_string(
    source_html: String,
    pattern: String,
) -> Result<String, String> {
    Ok(selector_strings_impl(&source_html, &pattern)
        .and_then(|values| values.into_iter().next())
        .unwrap_or_default())
}

/// Port of `PortHTMLText` (`core/portapi_xbpq_dom.go:91`).
pub fn port_html_text(page_html: String) -> Result<String, String> {
    let Ok(parser) = parse_with_options(page_html.as_bytes().to_vec(), true) else {
        return Ok(String::new());
    };
    Ok(html_text(&parser.arena, parser.doc))
}
