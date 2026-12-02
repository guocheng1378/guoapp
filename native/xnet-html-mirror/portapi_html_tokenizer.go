package html

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 迁移对象：x/net/html 的 token.go（词法分析器）与 doctype.go（parseDoctype）。
// 与被迁逻辑同包（package html），直接调用原实现，保证被测逻辑就是依赖里的真实源码。
// 两项已切 Rust（portapi-html-tokenizer-rs）：行为以迁移期对拍用例为准；包装层
// Go 复刻实现随切换删除（tokenizer 本体仍被 parse 链使用，保留）。

import (
	rustTokenizer "rust-anything.local/portapi_html_tokenizer_rs"
)

// PortHtmlTokenizeAll 对应 Tokenizer 全量分词：NewTokenizerFragment + AllowCDATA +
// SetMaxBuf 后循环 Next/Raw/Token 直到 ErrorToken。返回 JSON：
// tokens 每项 {type, raw, str(Token.String()), data, attrs}，err 为最终 Err() 文案。
// 已切 Rust（portapi-html-tokenizer-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortHtmlTokenizeAll(s string, contextTag string, allowCDATA bool, maxBuf int) string {
	// 已切 Rust（portapi-html-tokenizer-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustTokenizer.PortHtmlTokenizeAll(s, contextTag, allowCDATA, maxBuf)
}

// PortHtmlParseDoctype 对应非导出 parseDoctype：doctype 文本 → 名称/怪异模式/标识符属性。
// 已切 Rust（portapi-html-tokenizer-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除
// （parseDoctype 本体仍被 parse 链使用，保留）。
func PortHtmlParseDoctype(s string) string {
	// 已切 Rust（portapi-html-tokenizer-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustTokenizer.PortHtmlParseDoctype(s)
}
