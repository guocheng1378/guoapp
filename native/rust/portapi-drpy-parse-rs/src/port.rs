//! Port of `core/provider_drpy_parse.go`：drpy 源的页面解析三件套（pdfh/pdfa）
//! 背后的迷你选择器引擎。
//!
//! DOM 复用 portapi-html-parser-rs（x/net/html 树构建的移植，第 22 单元），
//! 在其 arena 之上实现 jsoup 风格选择器链与取值。

#![forbid(unsafe_code)]

use std::collections::HashMap;

use portapi_html_parser_rs::dom::{ELEMENT_NODE, TEXT_NODE};
use portapi_html_parser_rs::parse::parse_with_options;
use portapi_html_parser_rs::tokenizer::go_lossy;

use crate::unicode_tables::to_lower;

/// Go strings.EqualFold：逐 rune SimpleFold 比较。Rust to_lowercase 是全
/// 映射（İ → i̇ 两字符），Go 是简单映射（İ 自身成轨），逐字符比较恰好
/// 对齐；另补 Go 轨道里与 ASCII 互通的常见异体字符。
fn fold_norm(c: char) -> char {
    match c {
        'ſ' => 's',                            // LONG S ↔ s
        '\u{212A}' => 'k',                     // KELVIN SIGN ↔ k
        '\u{212B}' => '\u{00E5}',              // ANGSTROM SIGN ↔ å
        '\u{00B5}' | '\u{039C}' => '\u{03BC}', // MICRO SIGN / CAPITAL MU ↔ μ
        other => other,
    }
}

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

/// Go strings.ToLower：按 rune 简单映射（机械生成的精确表）。
fn go_to_lower(s: &str) -> String {
    s.chars().map(to_lower).collect()
}

/// drpyKnownTags：常见 HTML 标签名（末段命中按「选元素」处理）。
fn is_known_tag(tag: &str) -> bool {
    matches!(
        tag,
        "html"
            | "head"
            | "body"
            | "div"
            | "span"
            | "a"
            | "p"
            | "ul"
            | "ol"
            | "li"
            | "table"
            | "thead"
            | "tbody"
            | "tr"
            | "td"
            | "th"
            | "img"
            | "script"
            | "style"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "form"
            | "input"
            | "button"
            | "label"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "nav"
            | "video"
            | "source"
            | "iframe"
            | "meta"
            | "link"
            | "title"
            | "strong"
            | "em"
            | "b"
            | "i"
            | "u"
            | "small"
            | "pre"
            | "code"
            | "br"
            | "hr"
            | "main"
            | "aside"
            | "dl"
            | "dt"
            | "dd"
            | "figure"
            | "figcaption"
            | "time"
            | "select"
            | "option"
            | "textarea"
            | "svg"
            | "path"
    )
}

/// Port of `drpySelStep`：选择器链里的一步。
struct SelStep {
    tag: String,        // 标签名；空或 * 表示任意
    class: String,      // 类名（可空）
    id: String,         // ID（可空）
    attr: String,       // [attr] 存在性条件（可空）
    attr_value: String, // [attr=value] 等值条件（可空）
    index: i64,         // :eq(n)；-1 表示取全部；负值仅在与 fromEnd 搭配时生效
    from_end: bool,     // :eq(-n) 从尾数（eq(-1) 是最后一个）
    gt: i64,            // :gt(n) 保留序号 > n 的匹配；-1 未启用
    lt: i64,            // :lt(n) 保留序号 < n 的匹配；-1 未启用
}

impl SelStep {
    /// Go 初值：index/gt/lt 均为 -1。
    fn new() -> Self {
        SelStep {
            tag: String::new(),
            class: String::new(),
            id: String::new(),
            attr: String::new(),
            attr_value: String::new(),
            index: -1,
            from_end: false,
            gt: -1,
            lt: -1,
        }
    }
}

/// Port of `drpyExtraction`：末段的取值方式。
#[derive(Default)]
struct Extraction {
    kind: String, // ""（外层 HTML）、"attr"、"text"、"html"、"innerhtml"、"outerhtml"
    name: String, // kind=attr 时的属性名
}

/// Port of `drpyRule`：选择步骤 + 末段取值 + 歧义兜底。
struct Rule {
    steps: Vec<SelStep>,
    extraction: Extraction,
    fallback: Extraction,
}

/// Port of `drpyAtoiSafe`：宽松转整数，失败返回 0（i64 溢出按 Go 回绕）。
fn atoi_safe(text: &str) -> i64 {
    let mut out: i64 = 0;
    for r in text.chars() {
        if !r.is_ascii_digit() {
            return 0;
        }
        out = out.wrapping_mul(10).wrapping_add(r as i64 - '0' as i64);
    }
    out
}

/// Port of `drpyStripPseudo`：从段尾摘一个伪类（:eq/:gt/:lt）。
/// 以最后一个「(」为锚点向前找伪类名，避免 li:gt(0):lt(5) 连写误配。
fn strip_pseudo(step: &mut SelStep, segment: &str) -> Option<String> {
    if !segment.ends_with(')') {
        return None;
    }
    let open = segment.rfind('(')?;
    let prefix = &segment[..open];
    let name = [":eq", ":gt", ":lt"]
        .into_iter()
        .find(|c| prefix.ends_with(c))?;
    let number = segment[open + 1..segment.len() - 1].trim();
    if number.is_empty() {
        return Some(prefix[..prefix.len() - name.len()].to_string());
    }
    let negative = number.starts_with('-');
    let mut value = atoi_safe(number.strip_prefix('-').unwrap_or(number));
    if negative {
        value = value.wrapping_neg();
    }
    match name {
        ":eq" => {
            if negative {
                // eq(-n) 从尾数：value 已是负数（eq(-1) → -1，即最后一个）。
                step.from_end = true;
                step.index = value;
            } else {
                step.index = value;
            }
        }
        ":gt" => step.gt = value,
        ":lt" => step.lt = value,
        _ => unreachable!("pseudo name is one of :eq/:gt/:lt"),
    }
    Some(prefix[..prefix.len() - name.len()].to_string())
}

/// Port of `drpyParseStep`：解析单段选择器；语法不认识的部分忽略（宽松解析，
/// 与 drpy 源里五花八门的写法共存）。
fn parse_step(segment: &str) -> SelStep {
    let mut step = SelStep::new();
    let mut seg = segment.to_string();
    // 循环摘段尾伪类：li:gt(0):lt(5) 这类连写要逐个剥掉。
    while let Some(rest) = strip_pseudo(&mut step, seg.trim()) {
        seg = rest;
    }
    let mut segment = seg.trim();
    // 再摘 [attr] / [attr=value]。
    if let Some(pos) = segment.find('[')
        && segment.ends_with(']')
    {
        let inner = &segment[pos + 1..segment.len() - 1];
        if let Some(eq) = inner.find('=') {
            step.attr = inner[..eq].trim().to_string();
            step.attr_value = inner[eq + 1..].trim().trim_matches(['"', '\'']).to_string();
        } else {
            step.attr = inner.trim().to_string();
        }
        segment = &segment[..pos];
    }
    // 剩下的按 标签.class#id 拆。
    let segment = segment.trim();
    if segment.is_empty() {
        return step;
    }
    if let Some(class) = segment.strip_prefix('.') {
        step.class = class.to_string();
        return step;
    }
    if let Some(id) = segment.strip_prefix('#') {
        step.id = id.to_string();
        return step;
    }
    // 标签名后可能还挂着 .class 或 #id。
    if let Some(dot) = segment.find('.') {
        step.tag = segment[..dot].to_string();
        step.class = segment[dot + 1..].to_string();
        return step;
    }
    if let Some(hash) = segment.find('#') {
        step.tag = segment[..hash].to_string();
        step.id = segment[hash + 1..].to_string();
        return step;
    }
    step.tag = segment.to_string();
    step
}

/// Port of `drpyIsAttrName`：末段是否符合属性名形态（字母数字短横线下划线冒号，
/// 不含选择器语法字符）。
fn is_attr_name(segment: &str) -> bool {
    let segment = segment.trim();
    if segment.is_empty() || segment.contains([' ', '.', '#', '[', ':']) {
        return false;
    }
    segment.chars().all(|r| {
        r.is_ascii_uppercase()
            || r.is_ascii_lowercase()
            || r.is_ascii_digit()
            || r == '-'
            || r == '_'
            || r == ':'
    })
}

/// Port of `drpyExtractionFromSegment`：判断末段是不是取值词；是则返回取值方式。
fn extraction_from_segment(segment: &str) -> Option<Extraction> {
    let segment = segment.trim();
    let lowered = go_to_lower(segment.strip_prefix('@').unwrap_or(segment));
    match lowered.as_str() {
        "text" | "textnode" => {
            return Some(Extraction {
                kind: "text".to_string(),
                name: String::new(),
            });
        }
        "html" | "innerhtml" => {
            return Some(Extraction {
                kind: "innerhtml".to_string(),
                name: String::new(),
            });
        }
        "outerhtml" => {
            return Some(Extraction {
                kind: "outerhtml".to_string(),
                name: String::new(),
            });
        }
        _ => {}
    }
    // 属性名：符合属性名形态且不是标签名 → 当属性取值
    // （title 之类既是标签也是属性的词不在此列，走歧义兜底）。
    if is_attr_name(segment) && !is_known_tag(&go_to_lower(segment)) {
        return Some(Extraction {
            kind: "attr".to_string(),
            name: segment.to_string(),
        });
    }
    None
}

/// Port of `drpyParseRule`：把完整规则拆成「选择器步骤 + 末段取值」。
/// 规则形如 `body&&.module-item&&a&&href`：末段是属性名/取值词时做取值，
/// 其余段（含段内空格）都是选择步骤。
fn parse_rule(rule: &str) -> Rule {
    // 段内 -- 与 && 同义（div--small 即 div&&small，真实源常用写法）。
    let rule = rule.replace("--", "&&");
    let segments: Vec<&str> = rule.split("&&").collect();
    let mut steps: Vec<SelStep> = Vec::new();
    let last_idx = segments.len() - 1;
    for (i, segment) in segments.iter().enumerate() {
        let last = i == last_idx;
        // 段内空格当后代分隔（jsoup 语义）。
        let parts: Vec<&str> = segment.split_whitespace().collect();
        for (j, part) in parts.iter().enumerate() {
            let is_last = last && j == parts.len() - 1;
            if is_last && let Some(extraction) = extraction_from_segment(part) {
                // 末段是取值词：不再当选择步骤。
                return Rule {
                    steps,
                    extraction,
                    fallback: Extraction::default(),
                };
            }
            steps.push(parse_step(part));
        }
    }
    // 末段是已知标签名且同时符合属性名形态（title/value 等）：记兜底取值。
    if !steps.is_empty() {
        let last_segment = segments[last_idx].trim();
        if is_attr_name(last_segment) {
            return Rule {
                steps,
                extraction: Extraction::default(),
                fallback: Extraction {
                    kind: "attr".to_string(),
                    name: last_segment.to_string(),
                },
            };
        }
    }
    Rule {
        steps,
        extraction: Extraction::default(),
        fallback: Extraction::default(),
    }
}

/// Port of `drpyStepMatches`：判断元素是否命中单步选择器。
fn step_matches(arena: &portapi_html_parser_rs::dom::Arena, node: usize, step: &SelStep) -> bool {
    let nd = arena.get(node);
    if nd.ntype != ELEMENT_NODE {
        return false;
    }
    if !step.tag.is_empty() && step.tag != "*" && !go_equal_fold(&go_lossy(&nd.data), &step.tag) {
        return false;
    }
    if !step.id.is_empty() || !step.class.is_empty() || !step.attr.is_empty() {
        let mut attrs: HashMap<&[u8], &[u8]> = HashMap::new();
        for attribute in &nd.attrs {
            attrs.insert(attribute.key.as_slice(), attribute.val.as_slice());
        }
        if !step.id.is_empty()
            && attrs.get("id".as_bytes()).copied().unwrap_or(b"") != step.id.as_bytes()
        {
            return false;
        }
        if !step.class.is_empty() {
            let class_val = attrs.get("class".as_bytes()).copied().unwrap_or(b"");
            let prefix = format!("{}.", step.class);
            let found = go_lossy(class_val)
                .split_whitespace()
                .any(|class| class == step.class || class.starts_with(&prefix));
            if !found {
                return false;
            }
        }
        if !step.attr.is_empty() {
            let Some(value) = attrs.get(step.attr.as_bytes()) else {
                return false;
            };
            if !step.attr_value.is_empty() && *value != step.attr_value.as_bytes() {
                return false;
            }
        }
    }
    true
}

/// Port of `drpyDescendants`：收集元素的全部后代元素（不含自身）。
fn descendants(arena: &portapi_html_parser_rs::dom::Arena, node: usize, out: &mut Vec<usize>) {
    let mut child = arena.get(node).first_child;
    while let Some(c) = child {
        if arena.get(c).ntype == ELEMENT_NODE {
            out.push(c);
            descendants(arena, c, out);
        }
        child = arena.get(c).next_sibling;
    }
}

/// Port of `drpySelectChain`：从根出发逐段下钻；首段把根自身也算进候选
/// （对齐 jsoup 的 Element.select 语义），后续段只在命中元素的后代里找。
fn select_chain(
    arena: &portapi_html_parser_rs::dom::Arena,
    root: usize,
    steps: &[SelStep],
) -> Vec<usize> {
    let mut current: Vec<usize> = vec![root];
    for step in steps {
        let mut next: Vec<usize> = Vec::new();
        for &node in &current {
            let mut candidates: Vec<usize> = Vec::new();
            descendants(arena, node, &mut candidates);
            // 首段：根自身也参与匹配（jsoup Element.select 语义）。
            if node == root {
                candidates.insert(0, node);
            }
            for &candidate in &candidates {
                if step_matches(arena, candidate, step) {
                    next.push(candidate);
                }
            }
        }
        // 序号裁剪：:eq 精确取一个（负数从尾数），:gt/:lt 截取范围
        // （jsoup 语义：lt(n) 保留前 n 个，不足 n 个时全保留）。
        if step.from_end {
            let position = next.len() as i64 + step.index;
            next = if position >= 0 && position < next.len() as i64 {
                next[position as usize..position as usize + 1].to_vec()
            } else {
                Vec::new()
            };
        } else if step.index >= 0 {
            next = if (step.index as usize) < next.len() {
                next[step.index as usize..step.index as usize + 1].to_vec()
            } else {
                Vec::new()
            };
        }
        if step.gt >= 0 {
            next = if step.gt as usize + 1 < next.len() {
                next[step.gt as usize + 1..].to_vec()
            } else {
                Vec::new()
            };
        }
        if step.lt >= 0 && (step.lt as usize) < next.len() {
            next.truncate(step.lt as usize);
        }
        current = next;
        if current.is_empty() {
            return Vec::new();
        }
    }
    current
}

/// Port of `drpyRenderNode`：把节点（含子树）还原成 HTML 文本。
fn render_node(builder: &mut String, arena: &portapi_html_parser_rs::dom::Arena, node: usize) {
    let nd = arena.get(node);
    match nd.ntype {
        TEXT_NODE => {
            builder.push_str(&go_lossy(&nd.data));
            return;
        }
        ELEMENT_NODE => {
            builder.push('<');
            builder.push_str(&go_lossy(&nd.data));
            for attribute in &nd.attrs {
                builder.push(' ');
                builder.push_str(&go_lossy(&attribute.key));
                builder.push_str("=\"");
                builder.push_str(&go_lossy(&attribute.val).replace('"', "&quot;"));
                builder.push('"');
            }
            builder.push('>');
        }
        _ => {}
    }
    let mut child = nd.first_child;
    while let Some(c) = child {
        render_node(builder, arena, c);
        child = arena.get(c).next_sibling;
    }
    if nd.ntype == ELEMENT_NODE {
        builder.push_str("</");
        builder.push_str(&go_lossy(&nd.data));
        builder.push('>');
    }
}

/// Port of `drpyNodeInnerHTML`：取元素的内部 HTML（不含标签自身）。
fn node_inner_html(arena: &portapi_html_parser_rs::dom::Arena, node: usize) -> String {
    let mut builder = String::new();
    let mut child = arena.get(node).first_child;
    while let Some(c) = child {
        render_node(&mut builder, arena, c);
        child = arena.get(c).next_sibling;
    }
    builder
}

/// Port of `drpyNodeOuterHTML`：取元素的外层 HTML（含标签自身）。
fn node_outer_html(arena: &portapi_html_parser_rs::dom::Arena, node: usize) -> String {
    let mut builder = String::new();
    render_node(&mut builder, arena, node);
    builder
}

/// Port of `drpyNodeText`：取元素的纯文本（递归拼接文本节点）。
fn node_text(builder: &mut String, arena: &portapi_html_parser_rs::dom::Arena, node: usize) {
    let nd = arena.get(node);
    if nd.ntype == TEXT_NODE {
        builder.push_str(&go_lossy(&nd.data));
    }
    let mut child = nd.first_child;
    while let Some(c) = child {
        node_text(builder, arena, c);
        child = arena.get(c).next_sibling;
    }
}

/// Port of `drpyExtractValue`：按取值方式从元素提取字符串。
fn extract_value(
    arena: &portapi_html_parser_rs::dom::Arena,
    node: usize,
    extraction: &Extraction,
) -> String {
    match extraction.kind.as_str() {
        "text" => {
            let mut builder = String::new();
            node_text(&mut builder, arena, node);
            builder
        }
        "innerhtml" => node_inner_html(arena, node),
        "outerhtml" => node_outer_html(arena, node),
        "attr" => {
            let nd = arena.get(node);
            for attribute in &nd.attrs {
                if attribute.key == extraction.name.as_bytes() {
                    return go_lossy(&attribute.val);
                }
            }
            String::new()
        }
        _ => node_outer_html(arena, node),
    }
}

/// Go json.Marshal([]string)：元素经 go_quote（含 HTML 转义），空切片 "[]"。
fn json_string_array(vals: &[String]) -> String {
    use go_compat::json::go_quote;
    let parts: Vec<String> = vals.iter().map(|v| go_quote(v)).collect();
    format!("[{}]", parts.join(","))
}

/// Port of `drpyPDFH`：pdfh(html, rule)——返回第一个匹配的取值；无匹配返回空串。
pub fn port_drpy_pdfh(page_html: String, rule: String) -> Result<String, String> {
    let parsed = parse_rule(&rule);
    if parsed.steps.is_empty() {
        return Ok(String::new());
    }
    let parser = match parse_with_options(page_html.into_bytes(), true) {
        Ok(p) => p,
        Err(_) => return Ok(String::new()),
    };
    let arena = &parser.arena;
    let matches = select_chain(arena, parser.doc, &parsed.steps);
    if matches.is_empty() {
        // 歧义兜底：末段按属性取值重试（`a&&title` 里 title 不是子元素）。
        if !parsed.fallback.kind.is_empty() && parsed.steps.len() > 1 {
            let parent = select_chain(arena, parser.doc, &parsed.steps[..parsed.steps.len() - 1]);
            if !parent.is_empty() {
                return Ok(extract_value(arena, parent[0], &parsed.fallback));
            }
        }
        return Ok(String::new());
    }
    Ok(extract_value(arena, matches[0], &parsed.extraction))
}

/// Port of `drpyPDFA`：pdfa(html, rule)——返回全部匹配的取值列表（JSON 数组；
/// nil 场景输出 "null"，空切片输出 "[]"）。
pub fn port_drpy_pdfa(page_html: String, rule: String) -> Result<String, String> {
    let parsed = parse_rule(&rule);
    if parsed.steps.is_empty() {
        return Ok("null".to_string());
    }
    let parser = match parse_with_options(page_html.into_bytes(), true) {
        Ok(p) => p,
        Err(_) => return Ok("null".to_string()),
    };
    let arena = &parser.arena;
    let matches = select_chain(arena, parser.doc, &parsed.steps);
    if matches.is_empty() && !parsed.fallback.kind.is_empty() && parsed.steps.len() > 1 {
        // 歧义兜底：末段按属性取值重试（只取第一个匹配）。
        let parent = select_chain(arena, parser.doc, &parsed.steps[..parsed.steps.len() - 1]);
        if let Some(&match_node) = parent.first() {
            return Ok(json_string_array(&[extract_value(
                arena,
                match_node,
                &parsed.fallback,
            )]));
        }
        return Ok("null".to_string());
    }
    let out: Vec<String> = matches
        .iter()
        .map(|&m| extract_value(arena, m, &parsed.extraction))
        .collect();
    Ok(json_string_array(&out))
}
