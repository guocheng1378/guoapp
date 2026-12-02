//! Go 侧 HTML 属性提取对齐（provider_huangguo.go extractAttr）：
//! `\bNAME\s*=\s*["']([^"']+)["']`（?is），命中即返回 TrimSpace(html.UnescapeString(m[1]))。

/// Go regexp.QuoteMeta：转义正则元字符。
pub fn quote_meta(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Go: extractAttr —— 依次尝试属性名，第一个命中（无论值是否为空）即返回。
pub fn extract_attr(block: &str, names: &[&str]) -> String {
    for name in names {
        let pattern = format!(
            r#"(?is)(?-u:\b){}\s*=\s*["']([^"']+)["']"#,
            quote_meta(name)
        );
        let Ok(re) = regex::Regex::new(&pattern) else {
            continue;
        };
        if let Some(m) = re.captures(block) {
            let raw = m.get(1).map(|x| x.as_str()).unwrap_or("");
            return crate::stdlib::unescape_html(raw).trim().to_string();
        }
    }
    String::new()
}
