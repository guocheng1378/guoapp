package core

// drpy 源的页面解析三件套（pdfh/pdfa/pd）背后的迷你选择器引擎。
//
// drpy 规则用 jsoup 风格的选择器串：`body&&.module-item&&a&&href`，&& 分段
// 逐层下钻，最后一段若是属性名/特殊词（text/html/innerhtml/outerhtml）则做
// 取值。这里用 x/net/html（已是依赖）实现常用子集，覆盖绝大多数 drpy 源：
//
//	标签：div / a / *（任意标签）
//	类：.item（可叠加 .a.b 取多类）
//	ID：#main
//	属性存在/等值：[data-id] / [data-id=88]
//	序号：:eq(0) 取第一个匹配；:eq(-1) 从尾数取最后一个
//	范围：:gt(n) 保留序号 > n、:lt(n) 保留序号 < n（class_parse 里
//	      li:gt(0):lt(5) 跳过首个导航项的写法很常见）
//	分隔：段内 -- 与 && 同义（div--small 即 div&&small，真实源常用）
//	取值：href/src/data-*/text/html/innerhtml/outerhtml
//
// 与 jsoup 的语义对齐点：对单个元素做选择时，元素本身也参与首段匹配
// （pdfa 返回的片段再喂给 pdfh 时 `a&&text` 能直接命中自身）。

import (
	"encoding/json"
	rustDrpyParse "rust-anything.local/portapi_drpy_parse_rs"

	"strings"

	"golang.org/x/net/html"
)

// drpyKnownTags 是常见 HTML 标签名：末段命中这些词时按「选元素」处理，
// 否则按属性名/取值词处理（title 之类既是标签也是属性的词，优先当标签，
// 与 jsoup 行为一致——真要取属性可写 `a&&title` 之外的显式形式）。
var drpyKnownTags = map[string]bool{
	"html": true, "head": true, "body": true, "div": true, "span": true, "a": true,
	"p": true, "ul": true, "ol": true, "li": true, "table": true, "thead": true,
	"tbody": true, "tr": true, "td": true, "th": true, "img": true, "script": true,
	"style": true, "h1": true, "h2": true, "h3": true, "h4": true, "h5": true,
	"h6": true, "form": true, "input": true, "button": true, "label": true,
	"section": true, "article": true, "header": true, "footer": true, "nav": true,
	"video": true, "source": true, "iframe": true, "meta": true, "link": true,
	"title": true, "strong": true, "em": true, "b": true, "i": true, "u": true,
	"small": true, "pre": true, "code": true, "br": true, "hr": true, "main": true,
	"aside": true, "dl": true, "dt": true, "dd": true, "figure": true,
	"figcaption": true, "time": true, "select": true, "option": true,
	"textarea": true, "svg": true, "path": true,
}

// drpySelStep 是选择器链里的一步。
type drpySelStep struct {
	tag       string // 标签名；空或 * 表示任意
	class     string // 类名（可空）
	id        string // ID（可空）
	attr      string // [attr] 存在性条件（可空）
	attrValue string // [attr=value] 等值条件（可空）
	index     int    // :eq(n)；-1 表示取全部；负值仅在与 fromEnd 搭配时生效
	fromEnd   bool   // :eq(-n) 从尾数（eq(-1) 是最后一个）
	gt        int    // :gt(n) 保留序号 > n 的匹配；-1 未启用
	lt        int    // :lt(n) 保留序号 < n 的匹配；-1 未启用
}

// drpyExtraction 是末段的取值方式。
type drpyExtraction struct {
	kind string // ""（外层 HTML）、"attr"、"text"、"html"、"innerhtml"、"outerhtml"
	name string // kind=attr 时的属性名
}

// drpyParseStep 解析单段选择器；语法不认识的部分忽略（宽松解析，
// 与 drpy 源里五花八门的写法共存）。
func drpyParseStep(segment string) drpySelStep {
	step := drpySelStep{index: -1, gt: -1, lt: -1}
	// 循环摘段尾伪类：li:gt(0):lt(5) 这类连写要逐个剥掉。
	for {
		rest, ok := drpyStripPseudo(&step, strings.TrimSpace(segment))
		if !ok {
			break
		}
		segment = rest
	}
	// 再摘 [attr] / [attr=value]。
	if pos := strings.Index(segment, "["); pos >= 0 && strings.HasSuffix(segment, "]") {
		inner := segment[pos+1 : len(segment)-1]
		if eq := strings.Index(inner, "="); eq >= 0 {
			step.attr = strings.TrimSpace(inner[:eq])
			step.attrValue = strings.Trim(strings.TrimSpace(inner[eq+1:]), `"'`)
		} else {
			step.attr = strings.TrimSpace(inner)
		}
		segment = segment[:pos]
	}
	// 剩下的按 标签.class#id 拆。
	segment = strings.TrimSpace(segment)
	if segment == "" {
		return step
	}
	if strings.HasPrefix(segment, ".") {
		step.class = strings.TrimPrefix(segment, ".")
		return step
	}
	if strings.HasPrefix(segment, "#") {
		step.id = strings.TrimPrefix(segment, "#")
		return step
	}
	// 标签名后可能还挂着 .class 或 #id。
	if dot := strings.Index(segment, "."); dot >= 0 {
		step.tag = segment[:dot]
		step.class = segment[dot+1:]
		return step
	}
	if hash := strings.Index(segment, "#"); hash >= 0 {
		step.tag = segment[:hash]
		step.id = segment[hash+1:]
		return step
	}
	step.tag = segment
	return step
}

// drpyStripPseudo 从段尾摘一个伪类（:eq/:gt/:lt），命中时把参数写进 step
// 并返回剩余段；段尾不是伪类时 ok=false。以最后一个「(」为锚点向前找伪类
// 名，避免 li:gt(0):lt(5) 连写时误配中间的伪类。
func drpyStripPseudo(step *drpySelStep, segment string) (string, bool) {
	if !strings.HasSuffix(segment, ")") {
		return segment, false
	}
	open := strings.LastIndex(segment, "(")
	if open < 0 {
		return segment, false
	}
	prefix := segment[:open]
	var name string
	for _, candidate := range []string{":eq", ":gt", ":lt"} {
		if strings.HasSuffix(prefix, candidate) {
			name = candidate
			break
		}
	}
	if name == "" {
		return segment, false
	}
	number := strings.TrimSpace(segment[open+1 : len(segment)-1])
	if number == "" {
		return prefix[:len(prefix)-len(name)], true
	}
	negative := strings.HasPrefix(number, "-")
	value := int(drpyAtoiSafe(strings.TrimPrefix(number, "-")))
	if negative {
		value = -value
	}
	switch name {
	case ":eq":
		if negative {
			// eq(-n) 从尾数：value 已是负数（eq(-1) → -1，即最后一个）。
			step.fromEnd = true
			step.index = value
		} else {
			step.index = value
		}
	case ":gt":
		step.gt = value
	case ":lt":
		step.lt = value
	}
	return prefix[:len(prefix)-len(name)], true
}

// drpyAtoiSafe 宽松转整数，失败返回 0。
func drpyAtoiSafe(text string) int64 {
	var out int64
	for _, r := range text {
		if r < '0' || r > '9' {
			return 0
		}
		out = out*10 + int64(r-'0')
	}
	return out
}

// drpyRule 是解析后的完整规则：选择步骤 + 末段取值 + 歧义兜底。
type drpyRule struct {
	steps      []drpySelStep
	extraction drpyExtraction
	// fallback 处理末段「既是标签名也是属性名」的歧义（如 title/value）：
	// 先按选择器下钻，无匹配时退回按属性取值（`a&&title` 取 title 属性，
	// `body&&h1` 选 h1 元素，两种写法都成立）。
	fallback drpyExtraction
}

// drpyParseRule 把完整规则拆成「选择器步骤 + 末段取值」。
// 规则形如 `body&&.module-item&&a&&href`：末段是属性名/取值词时做取值，
// 其余段（含段内空格）都是选择步骤。
func drpyParseRule(rule string) drpyRule {
	// 段内 -- 与 && 同义（div--small 即 div&&small，真实源常用写法）。
	rule = strings.ReplaceAll(rule, "--", "&&")
	segments := strings.Split(rule, "&&")
	if len(segments) == 0 {
		return drpyRule{}
	}
	steps := make([]drpySelStep, 0, len(segments))
	for i, segment := range segments {
		last := i == len(segments)-1
		// 段内空格当后代分隔（jsoup 语义）。
		parts := strings.Fields(segment)
		if len(parts) == 0 {
			continue
		}
		for j, part := range parts {
			isLast := last && j == len(parts)-1
			if isLast {
				if extraction, ok := drpyExtractionFromSegment(part); ok {
					// 末段是取值词：不再当选择步骤。
					return drpyRule{steps: steps, extraction: extraction}
				}
			}
			steps = append(steps, drpyParseStep(part))
		}
	}
	// 末段是已知标签名且同时符合属性名形态（title/value 等）：记兜底取值。
	if len(steps) > 0 {
		lastSegment := strings.TrimSpace(segments[len(segments)-1])
		if drpyIsAttrName(lastSegment) {
			return drpyRule{steps: steps, fallback: drpyExtraction{kind: "attr", name: lastSegment}}
		}
	}
	return drpyRule{steps: steps}
}

// drpyIsAttrName 判断末段是否符合属性名形态（字母数字短横线下划线冒号，
// 不含选择器语法字符）。
func drpyIsAttrName(segment string) bool {
	segment = strings.TrimSpace(segment)
	if segment == "" || strings.ContainsAny(segment, " .#[[:") {
		return false
	}
	for _, r := range segment {
		valid := r >= 'A' && r <= 'Z' || r >= 'a' && r <= 'z' ||
			r >= '0' && r <= '9' || r == '-' || r == '_' || r == ':'
		if !valid {
			return false
		}
	}
	return true
}

// drpyExtractionFromSegment 判断末段是不是取值词；是则返回取值方式。
func drpyExtractionFromSegment(segment string) (drpyExtraction, bool) {
	segment = strings.TrimSpace(segment)
	switch strings.ToLower(strings.TrimPrefix(segment, "@")) {
	case "text", "textnode":
		return drpyExtraction{kind: "text"}, true
	case "html", "innerhtml":
		return drpyExtraction{kind: "innerhtml"}, true
	case "outerhtml":
		return drpyExtraction{kind: "outerhtml"}, true
	}
	// 属性名：符合属性名形态且不是标签名 → 当属性取值
	// （title 之类既是标签也是属性的词不在此列，走歧义兜底）。
	if drpyIsAttrName(segment) && !drpyKnownTags[strings.ToLower(segment)] {
		return drpyExtraction{kind: "attr", name: segment}, true
	}
	return drpyExtraction{}, false
}

// drpyStepMatches 判断元素是否命中单步选择器。
func drpyStepMatches(node *html.Node, step drpySelStep) bool {
	if node.Type != html.ElementNode {
		return false
	}
	if step.tag != "" && step.tag != "*" && !strings.EqualFold(node.Data, step.tag) {
		return false
	}
	if step.id != "" || step.class != "" || step.attr != "" {
		attrs := map[string]string{}
		for _, attribute := range node.Attr {
			attrs[attribute.Key] = attribute.Val
		}
		if step.id != "" && attrs["id"] != step.id {
			return false
		}
		if step.class != "" {
			classes := strings.Fields(attrs["class"])
			found := false
			for _, class := range classes {
				if class == step.class || strings.HasPrefix(class, step.class+".") {
					found = true
					break
				}
			}
			if !found {
				return false
			}
		}
		if step.attr != "" {
			value, present := attrs[step.attr]
			if !present {
				return false
			}
			if step.attrValue != "" && value != step.attrValue {
				return false
			}
		}
	}
	return true
}

// drpyDescendants 收集元素的全部后代元素（不含自身）。
func drpyDescendants(node *html.Node) []*html.Node {
	var out []*html.Node
	var walk func(current *html.Node)
	walk = func(current *html.Node) {
		for child := current.FirstChild; child != nil; child = child.NextSibling {
			if child.Type == html.ElementNode {
				out = append(out, child)
				walk(child)
			}
		}
	}
	walk(node)
	return out
}

// drpySelectChain 从根出发逐段下钻；首段把根自身也算进候选（对齐 jsoup
// 的 Element.select 语义），后续段只在命中元素的后代里找。
func drpySelectChain(root *html.Node, steps []drpySelStep) []*html.Node {
	current := []*html.Node{root}
	for _, step := range steps {
		var next []*html.Node
		for _, node := range current {
			candidates := drpyDescendants(node)
			// 首段：根自身也参与匹配（jsoup Element.select 语义）。
			if node == root {
				candidates = append([]*html.Node{node}, candidates...)
			}
			for _, candidate := range candidates {
				if drpyStepMatches(candidate, step) {
					next = append(next, candidate)
				}
			}
		}
		// 序号裁剪：:eq 精确取一个（负数从尾数），:gt/:lt 截取范围
		// （jsoup 语义：lt(n) 保留前 n 个，不足 n 个时全保留）。
		if step.fromEnd {
			position := len(next) + step.index
			if position >= 0 && position < len(next) {
				next = next[position : position+1]
			} else {
				next = nil
			}
		} else if step.index >= 0 {
			if step.index < len(next) {
				next = next[step.index : step.index+1]
			} else {
				next = nil
			}
		}
		if step.gt >= 0 {
			if step.gt+1 < len(next) {
				next = next[step.gt+1:]
			} else {
				next = nil
			}
		}
		if step.lt >= 0 && step.lt < len(next) {
			next = next[:step.lt]
		}
		current = next
		if len(current) == 0 {
			return nil
		}
	}
	return current
}

// drpyNodeInnerHTML 取元素的内部 HTML（不含标签自身）。
func drpyNodeInnerHTML(node *html.Node) string {
	var builder strings.Builder
	for child := node.FirstChild; child != nil; child = child.NextSibling {
		drpyRenderNode(&builder, child)
	}
	return builder.String()
}

// drpyNodeOuterHTML 取元素的外层 HTML（含标签自身）。
func drpyNodeOuterHTML(node *html.Node) string {
	var builder strings.Builder
	drpyRenderNode(&builder, node)
	return builder.String()
}

// drpyRenderNode 把节点（含子树）还原成 HTML 文本。
func drpyRenderNode(builder *strings.Builder, node *html.Node) {
	switch node.Type {
	case html.TextNode:
		builder.WriteString(node.Data)
		return
	case html.ElementNode:
		builder.WriteString("<" + node.Data)
		for _, attribute := range node.Attr {
			builder.WriteString(" " + attribute.Key + `="` + strings.ReplaceAll(attribute.Val, `"`, "&quot;") + `"`)
		}
		builder.WriteString(">")
	}
	for child := node.FirstChild; child != nil; child = child.NextSibling {
		drpyRenderNode(builder, child)
	}
	if node.Type == html.ElementNode {
		builder.WriteString("</" + node.Data + ">")
	}
}

// drpyNodeText 取元素的纯文本（递归拼接文本节点）。
func drpyNodeText(node *html.Node) string {
	var builder strings.Builder
	var walk func(current *html.Node)
	walk = func(current *html.Node) {
		if current.Type == html.TextNode {
			builder.WriteString(current.Data)
		}
		for child := current.FirstChild; child != nil; child = child.NextSibling {
			walk(child)
		}
	}
	walk(node)
	return builder.String()
}

// drpyExtractValue 按取值方式从元素提取字符串。
func drpyExtractValue(node *html.Node, extraction drpyExtraction) string {
	switch extraction.kind {
	case "text":
		return drpyNodeText(node)
	case "innerhtml":
		return drpyNodeInnerHTML(node)
	case "outerhtml":
		return drpyNodeOuterHTML(node)
	case "attr":
		for _, attribute := range node.Attr {
			if attribute.Key == extraction.name {
				return attribute.Val
			}
		}
		return ""
	default:
		return drpyNodeOuterHTML(node)
	}
}

// drpyPDFH 实现 pdfh(html, rule)：返回第一个匹配的取值；无匹配返回空串。
func drpyPDFH(pageHTML, rule string) string{
	// 已切 Rust（portapi-drpy-parse-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDrpyParse.PortDrpyPDFH(pageHTML, rule)
}

// drpyPDFA 实现 pdfa(html, rule)：返回全部匹配的取值列表。
func drpyPDFA(pageHTML, rule string) []string {
	// 已切 Rust（portapi-drpy-parse-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustDrpyParse.PortDrpyPDFA(pageHTML, rule)
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil
	}
	var result []string
	if err := json.Unmarshal([]byte(out), &result); err != nil {
		return nil
	}
	return result
}

