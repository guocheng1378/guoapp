//! Port of `xnet-html-mirror/portapi_html_parser.go`：四个导出入口（实现在 `crate::parse`）。
//!
//! 语义对齐要点：
//! - Go parse() 的 recover → catch_unwind，panic 文案经 panic_message 逐字对齐；
//! - 输出 JSON 手工拼装，字符串经 go_quote（与 Go json.Marshal 的 HTML 转义一致）；
//! - nil 切片输出 null（htmls/seq/tree），与 Go json.Marshal 一致。

#![forbid(unsafe_code)]

/// `func PortHtmlParseRender(s string, scripting bool) string`。
pub fn port_html_parse_render(s: String, scripting: bool) -> Result<String, String> {
    crate::parse::port_html_parse_render(s, scripting)
}

/// `func PortHtmlParseTree(s string, scripting bool) string`。
pub fn port_html_parse_tree(s: String, scripting: bool) -> Result<String, String> {
    crate::parse::port_html_parse_tree(s, scripting)
}

/// `func PortHtmlParseFragmentRender(s string, contextTag string, scripting bool) string`。
pub fn port_html_parse_fragment_render(
    s: String,
    context_tag: String,
    scripting: bool,
) -> Result<String, String> {
    crate::parse::port_html_parse_fragment_render(s, context_tag, scripting)
}

/// `func PortHtmlIterate(s string, scripting bool) string`。
pub fn port_html_iterate(s: String, scripting: bool) -> Result<String, String> {
    crate::parse::port_html_iterate(s, scripting)
}
