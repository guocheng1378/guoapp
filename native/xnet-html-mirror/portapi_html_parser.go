package html

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 迁移对象：x/net/html 的 parse.go（树构建）+ node.go + foreign.go + iter.go + render.go。
// 与被迁逻辑同包（package html），直接调用原实现，保证被测逻辑就是依赖里的真实源码。
// 四项已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；包装层
// Go 复刻实现（树构建/渲染/迭代）随切换删除。

import (
	rustParser "rust-anything.local/portapi_html_parser_rs"
)

// PortHtmlParseRender 对应 ParseWithOptions + Render：整棵树渲染回 HTML。
// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortHtmlParseRender(s string, scripting bool) string {
	// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustParser.PortHtmlParseRender(s, scripting)
}

// PortHtmlParseTree 对应 ParseWithOptions 后输出整棵节点树的结构 JSON。
// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortHtmlParseTree(s string, scripting bool) string {
	// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustParser.PortHtmlParseTree(s, scripting)
}

// PortHtmlParseFragmentRender 对应 ParseFragmentWithOptions：上下文元素标签 + Render 各根节点。
// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortHtmlParseFragmentRender(s string, contextTag string, scripting bool) string {
	// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustParser.PortHtmlParseFragmentRender(s, contextTag, scripting)
}

// PortHtmlIterate 对应 Descendants 迭代器：深度优先先序遍历全树。
// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortHtmlIterate(s string, scripting bool) string {
	// 已切 Rust（portapi-html-parser-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustParser.PortHtmlIterate(s, scripting)
}
