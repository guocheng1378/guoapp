package core

import (
	"encoding/json"
	"strings"

	"duanjuapp/native/provider"
	"golang.org/x/net/html"
)

// 迁移导出包装（XBPQ 选择器 DOM 引擎 + webhtml DOM 工具族）：第 16 单元
// 明确留待后续的 p:/jsoup: 选择器引擎，本轮补齐。不迁：xbpqItemField /
// xbpqExtractItems（条目携带 *html.Node 引用且依赖网络抓取）。
//
// 桥接口径：
//   - xbpqSelectorPart / xbpqSelector 未导出字段 → 影子结构按字段声明序
//     marshal；nil 切片输出 null，空串输出 ""。
//   - HTMLAttr/HTMLClass/HTMLNodes/HTMLFirstClass 以节点为参，跨桥无法
//     传树，语义由选择器引擎内部覆盖（heitao/maccms 私有复制先例）；
//     HTMLText 以整页解析后的文档根为参单独导出。

// portXbpqSelectorPart 是 xbpqSelectorPart 的桥接影子结构。
type portXbpqSelectorPart struct {
	Tag         string      `json:"tag"`
	Class       []string    `json:"classes"`
	ID          string      `json:"id"`
	Attrs       [][2]string `json:"attrs"`
	Attr        string      `json:"attr"`
	Contains    []string    `json:"contains"`
	NotContains []string    `json:"notContains"`
}

// xbpqPartJSON 按字段声明序序列化选择器部件。
func xbpqPartJSON(part xbpqSelectorPart) json.RawMessage {
	out, err := json.Marshal(portXbpqSelectorPart{
		Tag: part.tag, Class: part.classes, ID: part.id, Attrs: part.attrs,
		Attr: part.attr, Contains: part.contains, NotContains: part.notContains,
	})
	if err != nil {
		return json.RawMessage("null")
	}
	return out
}

// PortXbpqParseSelector 包装 xbpqParseSelector；解析失败返回 "null"。
func PortXbpqParseSelector(pattern string) string {
	selector, ok := xbpqParseSelector(pattern)
	if !ok {
		return "null"
	}
	ancestors := []json.RawMessage(nil)
	for _, part := range selector.ancestors {
		ancestors = append(ancestors, xbpqPartJSON(part))
	}
	out, err := json.Marshal(struct {
		Ancestors []json.RawMessage `json:"ancestors"`
		Target    json.RawMessage   `json:"target"`
		Extract   string            `json:"extract"`
	}{ancestors, xbpqPartJSON(selector.target), selector.extract})
	if err != nil {
		return "null"
	}
	return string(out)
}

// PortXbpqParseSelectorPart 包装 xbpqParseSelectorPart；解析失败返回 "null"。
func PortXbpqParseSelectorPart(token string) string {
	part, ok := xbpqParseSelectorPart(token)
	if !ok {
		return "null"
	}
	return string(xbpqPartJSON(part))
}

// PortXbpqSelectorStrings 包装 xbpqSelectorStrings；nil 切片输出 "null"。
func PortXbpqSelectorStrings(sourceHTML, pattern string) string {
	values := xbpqSelectorStrings(sourceHTML, pattern)
	out, err := json.Marshal(values)
	if err != nil {
		return "null"
	}
	return string(out)
}

// PortXbpqSelectorFirstString 包装 xbpqSelectorFirstString。
func PortXbpqSelectorFirstString(sourceHTML, pattern string) string {
	return xbpqSelectorFirstString(sourceHTML, pattern)
}

// PortHTMLText 包装 provider.HTMLText：整页解析后提取可见文本。
func PortHTMLText(pageHTML string) string {
	document, err := html.Parse(strings.NewReader(pageHTML))
	if err != nil {
		return ""
	}
	return provider.HTMLText(document)
}
