//! Rust port of `core/provider_drpy_rule.go` (纯函数集群)。
//!
//! 语义对齐要点：
//! - drpyIsRuleStyleScript：正则 `var\s+rule\s*=`，Go \s 是 ASCII 类。
//! - drpyCleanText：去 \n、\t，再 TrimSpace（Unicode 空白）。
//! - drpyRegexGroup：正则编译失败返回原值；取第 1 捕获组，无捕获组退整段匹配；TrimSpace。
//! - drpyRuleVodsToDramas：items 元素须为对象；title/url/img/desc 四组键名回退；
//!   title/id 清洗后为空跳过；Drama 按 Go 字段赋值口径序列化。
//! - drpySplitDetailID：先找 $ 取其后；再找 @@ 切 link/title/pic。
//! - drpyIsDirectMedia：按 ? 切掉 query，小写后匹配后缀。
//! - drpySniffMedia：正则扫媒体直链取第一个，TrimSpace。
//! - buildPageURL：fyclass/fyfilter 替换、{{...}} 清空、[首页链接] 语法（第 1 页取内、之后取前）。
//! - expandPage：fypage 算术经 goja 求值（JS 语义），失败按字面替换。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::json::{Kind, Node, parse as go_parse};
use regex::Regex;
use std::sync::OnceLock;

// ---------- 正则（Go regexp 对齐） ----------

fn drpy_rule_decl_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?-u:var\s+rule\s*=)").unwrap())
}

fn drpy_jinja_expr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{[^}]*\}\}").unwrap())
}

fn drpy_media_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"https?://[^\s"'<>\\]+?\.(?-u:(?:m3u8|mp4|mkv|flv|ts))[^\s"'<>\\]*"#).unwrap()
    })
}

/// Port of `PortDrpyIsRuleStyleScript` (`core/portapi_drpy_rule.go:46`).
pub fn port_drpy_is_rule_style_script(script: String) -> Result<bool, String> {
    Ok(drpy_rule_decl_re().is_match(&script))
}

/// Port of `PortDrpyCleanText` (`core/provider_drpy_rule.go:329`).
pub fn port_drpy_clean_text(text: String) -> Result<String, String> {
    let t = text.replace(['\n', '\t'], "");
    Ok(t.trim().to_string())
}

/// Go regexp 语法校验：嵌套重复操作符（如 `**`）编译失败，Rust regex 却接受。
/// 检测量词字符直接跟在另一个量词字符后的情形；`?` 跟在 `*`/`+` 后是合法的
/// 非贪婪标记（`.*?`、`+?`），不算嵌套。命中则按 Go 语义视为编译失败。
fn go_regex_invalid_nested_quantifier(pattern: &str) -> bool {
    let chars: Vec<char> = pattern.chars().collect();
    for i in 1..chars.len() {
        if matches!(chars[i], '*' | '+') && matches!(chars[i - 1], '*' | '+' | '?') {
            return true;
        }
        if chars[i] == '?' && matches!(chars[i - 1], '*' | '+') {
            // `*?`/`+?` 是非贪婪；但 `**?` 中 `?` 前是 `*` 且再前是 `*` 仍非法。
            if i >= 2 && matches!(chars[i - 2], '*' | '+' | '?') {
                return true;
            }
        }
    }
    false
}

/// Port of `PortDrpyRegexGroup` (`core/provider_drpy_rule.go:349`).
pub fn port_drpy_regex_group(pattern: String, value: String) -> Result<String, String> {
    let re = match Regex::new(&pattern) {
        Ok(r) if !go_regex_invalid_nested_quantifier(&pattern) => r,
        _ => return Ok(value),
    };
    match re.captures(&value) {
        None => Ok(value),
        Some(caps) => {
            // Go FindStringSubmatch：found[0] 整段、found[1] 第 1 组。
            if caps.len() > 1 {
                Ok(caps
                    .get(1)
                    .map(|m| m.as_str().trim().to_string())
                    .unwrap_or_default())
            } else {
                Ok(caps
                    .get(0)
                    .map(|m| m.as_str().trim().to_string())
                    .unwrap_or_default())
            }
        }
    }
}

// ---------- Drama 序列化辅助（复用 go-compat） ----------

fn string_node(s: &str) -> Node {
    Node {
        kind: Kind::String,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: s.to_string(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

/// Port of `PortDrpyRuleVodsToDramas` (`core/provider_drpy_rule.go:456`).
/// 入参是 JSON 数组（Go 侧 []any），元素须为对象；返回 Drama 数组 JSON。
pub fn port_drpy_rule_vods_to_dramas(source: String, items_json: String) -> Result<String, String> {
    let root = match go_parse(items_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok("[]".to_string()),
    };
    // Go json.Unmarshal 到 []any：非数组报错 → items 为 nil → 返回空切片。
    let items: Vec<&Node> = if root.kind == Kind::Array {
        root.arr.iter().collect()
    } else {
        Vec::new()
    };
    let mut parts: Vec<String> = Vec::new();
    for raw in items {
        if raw.kind != Kind::Object {
            continue;
        }
        // entry[key].(string) 断言：键缺失或类型不符取零值 ""。
        let field = |key: &str| -> String {
            raw.obj
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| {
                    if v.kind == Kind::String {
                        v.str_val.clone()
                    } else {
                        String::new()
                    }
                })
                .unwrap_or_default()
        };
        let mut title = field("title");
        let mut id = field("url");
        if title.is_empty() {
            title = field("vod_name");
        }
        if id.is_empty() {
            id = field("vod_id");
        }
        let pic = {
            let mut p = field("img");
            if p.is_empty() {
                p = field("vod_pic");
            }
            p
        };
        let remark = {
            let mut r = field("desc");
            if r.is_empty() {
                r = field("vod_remarks");
            }
            r
        };
        let title = port_drpy_clean_text(title)?;
        let id = id.trim().to_string();
        if title.is_empty() || id.is_empty() {
            continue;
        }
        let d = Drama {
            vip: None,
            id: format!("{}:{}", source, id),
            source: source.clone(),
            source_id: id.clone(),
            title: title.clone(),
            name: String::new(),
            desc: String::new(),
            intro: String::new(),
            cover: Some(string_node(&pic)),
            cover_url: None,
            cover_url_snake: None,
            image: None,
            image_url: None,
            image_url_snake: None,
            img: None,
            pic: None,
            picture: None,
            poster: None,
            thumb: None,
            thumbnail: None,
            total_episode: None,
            total_episode_snake: None,
            chapter_count: None,
            chapter_count_snake: None,
            episode_count: None,
            episode_count_snake: None,
            total: None,
            episodes: None,
            duration: None,
            channel_name: source.clone(),
            category: String::new(),
            category_name: String::new(),
            category_name_snake: String::new(),
            type_name: String::new(),
            type_name_snake: String::new(),
            sort_name: String::new(),
            sort_name_snake: String::new(),
            remark: port_drpy_clean_text(remark)?,
            score: String::new(),
            views: String::new(),
            heat: String::new(),
            online_date: String::new(),
            area: String::new(),
            year: String::new(),
            tags: None,
            actors: None,
            release_status: String::new(),
            content_kind: String::new(),
            sort_metadata: None,
        };
        parts.push(marshal_drama(&d));
    }
    Ok(format!("[{}]", parts.join(",")))
}

/// Port of `PortDrpySplitDetailID` (`core/provider_drpy_rule.go:602`).
/// 返回 JSON 数组 [link, title, pic]。
pub fn port_drpy_split_detail_id(source_id: String) -> Result<String, String> {
    let value = match source_id.find('$') {
        Some(index) => source_id[index + 1..].to_string(),
        None => source_id.clone(),
    };
    let (link, title, pic) = if let Some(index) = value.find("@@") {
        let link = value[..index].to_string();
        let rest = value[index + 2..].to_string();
        let parts: Vec<&str> = rest.splitn(2, "@@").collect();
        let title = parts.first().copied().unwrap_or("").to_string();
        let pic = if parts.len() > 1 {
            parts[1].to_string()
        } else {
            String::new()
        };
        (link, title.trim().to_string(), pic.trim().to_string())
    } else {
        (value.trim().to_string(), String::new(), String::new())
    };
    let arr = [link, title, pic];
    let rendered: Vec<String> = arr.iter().map(|s| go_compat::json::go_quote(s)).collect();
    Ok(format!("[{}]", rendered.join(",")))
}

/// Port of `PortDrpyIsDirectMedia` (`core/provider_drpy_rule.go:736`).
pub fn port_drpy_is_direct_media(address: String) -> Result<bool, String> {
    let path = address.split('?').next().unwrap_or("").to_lowercase();
    for suffix in [
        ".m3u8", ".mp4", ".mkv", ".flv", ".ts", ".mp3", ".m4a", ".aac",
    ] {
        if path.ends_with(suffix) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Port of `PortDrpySniffMedia` (`core/provider_drpy_rule.go:751`).
pub fn port_drpy_sniff_media(page_html: String) -> Result<String, String> {
    Ok(drpy_media_re()
        .find(&page_html)
        .map(|m| m.as_str().trim().to_string())
        .unwrap_or_default())
}

// ---------- buildPageURL / expandPage ----------

/// goja 求值 fypage 算术（JS Number 语义）。MVP 用到的形态：整数四则运算
/// （+ - * / %），可能带一元负号。求值失败返回 None（走字面替换兜底）。
fn eval_int(expression: &str) -> Option<i64> {
    // 先展开括号（从最内层开始）。
    let mut expr = expression.trim().to_string();
    while let Some(open) = expr.find('(') {
        let close = expr[open..].find(')')? + open;
        let inner = eval_int(&expr[open + 1..close])?;
        expr = format!("{}{}{}", &expr[..open], inner, &expr[close + 1..]);
    }
    // 加减（最低优先级）：从左到右扫描，项之间用 + 或 - 连接。
    // 先按 +/- 切分（跳过一元负号：前面没有数字/右括号的 - 属于项内）。
    let chars: Vec<char> = expr.chars().collect();
    let mut terms: Vec<(bool, String)> = Vec::new(); // (is_minus, term)
    let mut current = String::new();
    let mut current_minus = false;
    let mut expect_operand = true;
    for &c in &chars {
        if c == '+' && !expect_operand {
            terms.push((current_minus, current.trim().to_string()));
            current = String::new();
            current_minus = false;
            expect_operand = true;
        } else if c == '-' && !expect_operand {
            terms.push((current_minus, current.trim().to_string()));
            current = String::new();
            current_minus = true;
            expect_operand = true;
        } else {
            if !c.is_whitespace() {
                expect_operand = false;
            }
            current.push(c);
        }
    }
    terms.push((current_minus, current.trim().to_string()));
    // 每项内部按乘除求值。
    let mut acc: i64 = 0;
    for (idx, (minus, term)) in terms.iter().enumerate() {
        let value = eval_mul_div(term)?;
        let signed = if *minus { -value } else { value };
        if idx == 0 && !*minus {
            acc = signed;
        } else {
            acc = acc.wrapping_add(signed);
        }
    }
    Some(acc)
}

/// 项内乘除：从左到右，操作数为整数或带一元负号的整数。
fn eval_mul_div(term: &str) -> Option<i64> {
    let term = term.trim();
    if term.is_empty() {
        return None;
    }
    // 切分 * / %（注意一元负号不属于操作符）。
    let chars: Vec<char> = term.chars().collect();
    let mut factors: Vec<(char, String)> = Vec::new(); // (op, factor)
    let mut current = String::new();
    let mut expect_operand = true;
    for &c in &chars {
        if (c == '*' || c == '/' || c == '%') && !expect_operand {
            factors.push(('*', current.trim().to_string()));
            current = String::new();
            expect_operand = true;
            // 记录实际操作符
            if let Some(last) = factors.last_mut() {
                last.0 = c;
            }
            continue;
        }
        if !c.is_whitespace() {
            expect_operand = false;
        }
        current.push(c);
    }
    factors.push(('*', current.trim().to_string()));
    let mut acc = token_to_i64(factors[0].1.trim())?;
    for (op, factor) in factors.iter().skip(1) {
        let value = token_to_i64(factor.trim())?;
        match op {
            '*' => acc = acc.wrapping_mul(value),
            '/' => {
                if value == 0 {
                    return None; // goja 除零 → Infinity → ToInteger 复杂，MVP 按失败兜底
                }
                acc /= value;
            }
            '%' => {
                if value == 0 {
                    return None;
                }
                acc %= value;
            }
            _ => return None,
        }
    }
    Some(acc)
}

fn token_to_i64(tok: &str) -> Option<i64> {
    let t = tok.trim();
    if t.is_empty() {
        return None;
    }
    // goja ToInteger：浮点截断向零。这里仅接受整数与浮点字面量。
    if let Ok(v) = t.parse::<i64>() {
        return Some(v);
    }
    if let Ok(f) = t.parse::<f64>() {
        return Some(f as i64);
    }
    None
}

/// Port of `PortDrpyExpandPage` (`core/provider_drpy_rule.go:301`).
pub fn port_drpy_expand_page(address: String, page: i64) -> Result<String, String> {
    if !address.contains("fypage") {
        return Ok(address);
    }
    if let Some(open) = address.find('(')
        && let Some(close_idx) = address.find(')')
    {
        let expr = &address[open + 1..close_idx];
        if expr.contains("fypage") {
            let substituted = expr.replace("fypage", &page.to_string());
            if let Some(value) = eval_int(&substituted) {
                return Ok(address.replace(expr, &value.to_string()).replace('(', ""));
            }
        }
    }
    Ok(address.replace("fypage", &page.to_string()))
}

/// Port of `PortDrpyBuildPageURL` (`core/provider_drpy_rule.go:282`).
pub fn port_drpy_build_page_url(
    template: String,
    category: String,
    page: i64,
) -> Result<String, String> {
    let mut address = template.replace("fyclass", &category);
    address = address.replace("fyfilter", "");
    address = drpy_jinja_expr_re().replace_all(&address, "").to_string();
    if let Some(bracket) = address.find('[')
        && let Some(close_idx) = address.find(']')
    {
        if page == 1 {
            let inner = address[bracket + 1..close_idx].to_string();
            address = format!("{}{}", &address[..bracket], inner);
        } else {
            address = address[..bracket].to_string();
        }
    }
    port_drpy_expand_page(address, page)
}
