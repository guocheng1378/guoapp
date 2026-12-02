package core

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 迁移对象：golang.org/x/net@v0.48.0/html 的 entity.go / escape.go / const.go。
// x/net/html 的 unescape/unescapeEntity/escapeCommentString/lower 为非导出函数，
// 通过 //go:linkname 直接触达原实现，保证被测逻辑就是依赖里的真实源码（零拷贝）。

import (
	xhtml "golang.org/x/net/html"

	_ "unsafe"
)

// PortHtmlUnescapeString 对应 x/net/html.UnescapeString（公开 API）。
func PortHtmlUnescapeString(s string) string { return xhtml.UnescapeString(s) }

// PortHtmlEscapeString 对应 x/net/html.EscapeString（公开 API）。
func PortHtmlEscapeString(s string) string { return xhtml.EscapeString(s) }

//go:linkname portXnetUnescape golang.org/x/net/html.unescape
func portXnetUnescape(b []byte, attribute bool) []byte

//go:linkname portXnetUnescapeEntity golang.org/x/net/html.unescapeEntity
func portXnetUnescapeEntity(b []byte, dst, src int, attribute bool) (dst1, src1 int)

//go:linkname portXnetEscapeCommentString golang.org/x/net/html.escapeCommentString
func portXnetEscapeCommentString(s string) string

//go:linkname portXnetLower golang.org/x/net/html.lower
func portXnetLower(b []byte) []byte

// PortHtmlUnescape 对应非导出 unescape(b, attribute)：attribute 模式供 tokenizer 属性值使用。
func PortHtmlUnescape(s string, attribute bool) string {
	return string(portXnetUnescape([]byte(s), attribute))
}

// PortHtmlUnescapeEntity 对应非导出 unescapeEntity：对以 '&' 开头的输入执行单次实体消费，
// 返回写入前缀（b[:dst1]）。仅用于 diff 覆盖实体消费游标语义。
func PortHtmlUnescapeEntity(s string, attribute bool) string {
	b := []byte(s)
	dst, _ := portXnetUnescapeEntity(b, 0, 0, attribute)
	return string(b[:dst])
}

// PortHtmlEscapeCommentString 对应非导出 escapeCommentString：注释体转义（& 与条件性 >）。
func PortHtmlEscapeCommentString(s string) string { return portXnetEscapeCommentString(s) }

// PortHtmlLower 对应非导出 lower：仅 ASCII A-Z 小写化。
func PortHtmlLower(s string) string { return string(portXnetLower([]byte(s))) }
