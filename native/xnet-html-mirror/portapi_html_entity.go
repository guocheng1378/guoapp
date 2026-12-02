package html

import (
	rustEntity "rust-anything.local/portapi_html_entity_rs"
)

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 迁移对象：golang.org/x/net@v0.48.0/html 的 entity.go / escape.go / const.go。
// 镜像目录与被迁逻辑同包（package html），直接调用原实现，保证被测逻辑
// 就是依赖里的真实源码（零拷贝）。

// PortHtmlUnescapeString 对应 x/net/html.UnescapeString（公开 API）。
func PortHtmlUnescapeString(s string) string { return UnescapeString(s) }

// PortHtmlEscapeString 对应 x/net/html.EscapeString（公开 API）。
func PortHtmlEscapeString(s string) string { return EscapeString(s) }

// PortHtmlUnescape 对应非导出 unescape(b, attribute)：attribute 模式供 tokenizer 属性值使用。
func PortHtmlUnescape(s string, attribute bool) string {
	return string(unescape([]byte(s), attribute))
}

// PortHtmlUnescapeEntity 对应非导出 unescapeEntity：对以 '&' 开头的输入执行单次实体消费，
// 返回写入前缀（b[:dst1]）。仅用于 diff 覆盖实体消费游标语义。
// 已切 Rust（portapi-html-entity-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除
// （unescapeEntity 本体仍被 unescape 链使用，保留）。
func PortHtmlUnescapeEntity(s string, attribute bool) string {
	// 已切 Rust（portapi-html-entity-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustEntity.PortHtmlUnescapeEntity(s, attribute)
}

// PortHtmlEscapeCommentString 对应非导出 escapeCommentString：注释体转义（& 与条件性 >）。
func PortHtmlEscapeCommentString(s string) string { return escapeCommentString(s) }

// PortHtmlLower 对应非导出 lower：仅 ASCII A-Z 小写化。
func PortHtmlLower(s string) string { return string(lower([]byte(s))) }
