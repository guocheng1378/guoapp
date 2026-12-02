package core

import (
	rustXbpq "rust-anything.local/portapi_xbpq_rs"
	rustXbpqDom "rust-anything.local/portapi_xbpq_dom_rs"
	rustXbpqMaccms "rust-anything.local/portapi_xbpq_maccms_rs"

	"context"
	"encoding/json"
	"fmt"
	"net/url"
	"regexp"
	"strconv"
	"strings"

	"golang.org/x/net/html"
	"golang.org/x/text/encoding/simplifiedchinese"
	"golang.org/x/text/transform"
)

// ---- XBPQ 规则驱动自定义源 ----
//
// 兼容 TVBox XBPQ 爬虫的「html 截取」规则：用户把爬虫 JSON（形如
// {"请求头":"...","主页url":"...","分类url":"...","分类":"电影$1#...","播放数组":"mac_url='&&'",...}）
// 直接作为自定义源录入，核心按规则逐字段截取页面内容，不再依赖模板家族猜测。
// 实现范围（XBPQ 语义的常用子集）：
//   - 截取语法：start&&end（|| 多组备选、&& 前后缀单侧截取）；
//   - 选择器语法：p:标签.类#id[attr=val] 空格分隔后代，提取 text/html/attr；
//   - 修饰符：[包含:x,y] [不包含:x,y] [替换:a>>b#c>>d] [含序号:n]；
//   - 占位符：{cateId} {catePg} {wd} {id} {name}（详情页播放链接用）；
//   - 播放串：$$$ 分线路、# 分集、标题$链接；跳转播放链接二次嗅探；
//   - 搜索 POST（分号形态 url;post;body）、请求头 UA、GBK/GB2312 页面转码。

type xbpqRule struct {
	fields map[string]string // 归一化键（去空白、小写保留原样）→ 值
	order  []string          // 原始键顺序（导入导出保真用）
}

// xbpqNormalizeKey 归一化字段名：全角方括号转半角、去空白。
func xbpqNormalizeKey(key string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqNormalizeKey(key)
}

func xbpqNormalizeValue(value string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqNormalizeValue(value)
}

// parseXBPQRule 解析爬虫 JSON 文本；识别成功返回规则与 true。
// 兼容形态：整体对象、[{对象}] 数组、@long-text 拼接片段。
func parseXBPQRule(text string) (xbpqRule, bool) {
	text = strings.TrimSpace(text)
	if text == "" || len(text) > customSourceMaxBytes {
		return xbpqRule{}, false
	}
	// @long-text:"{...}" 形态：把引用段拼回主 JSON（本项目不执行其内容，只做结构合并）。
	if index := strings.Index(text, `@long-text:`); index >= 0 {
		head := xbpqTrimTrailingComma(text[:index])
		tail := text[index:]
		if json.Valid([]byte(head)) {
			if embedded := xbpqExtractLongText(tail); embedded != "" {
				if merged := xbpqMergeLongText(head, embedded); merged != "" {
					text = merged
				}
			}
		}
	}
	var decoded any
	if err := json.Unmarshal([]byte(text), &decoded); err != nil {
		repaired := xbpqTrimTrailingComma(text)
		if json.Unmarshal([]byte(repaired), &decoded) != nil {
			return xbpqRule{}, false
		}
	}
	fields := map[string]string{}
	var order []string
	collect := func(node map[string]any) {
		for key, value := range node {
			nk := xbpqNormalizeKey(key)
			if nk == "" {
				continue
			}
			nv := xbpqNormalizeValue(xbpqStringValue(value))
			if _, exists := fields[nk]; !exists {
				order = append(order, nk)
			}
			fields[nk] = nv
		}
	}
	switch typed := decoded.(type) {
	case map[string]any:
		collect(typed)
	case []any:
		for _, entry := range typed {
			if node, ok := entry.(map[string]any); ok {
				collect(node)
			}
		}
	default:
		return xbpqRule{}, false
	}
	if fields["主页url"] == "" && fields["首页url"] == "" && fields["请求"] == "" &&
		fields["分类url"] == "" && fields["分类Url"] == "" {
		return xbpqRule{}, false // 不是 XBPQ 爬虫 JSON
	}
	rule := xbpqRule{fields: fields, order: order}
	rule.xbpqApplyTemplate() // 简写：按 分类url 形态补齐内置模板（对齐 jar）
	return rule, true
}

func xbpqStringValue(value any) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	encoded, err := json.Marshal(value)
	if err != nil {
		return fmt.Sprint(value)
	}
	return rustXbpq.PortXbpqStringValue(string(encoded))
}

var xbpqLongTextPattern = regexp.MustCompile(`(?s)@long-text:\s*"((?:[^"\\]|\\.)*)"\s*;?\s*$`)

func xbpqExtractLongText(tail string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqExtractLongText(tail)
}

var xbpqTrailingComma = regexp.MustCompile(`,\s*([}\]])`)

// xbpqTrimTrailingComma 去掉 JSON 尾部多余逗号（爬虫导出里很常见）。
func xbpqTrimTrailingComma(text string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqTrimTrailingComma(text)
}

// xbpqMergeLongText 把 long-text 中的附加字段合并进主 JSON（同键以主 JSON 优先）。
func xbpqMergeLongText(head, embedded string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqMergeLongText(head, embedded)
}

// xbpqRuleBridgeJSON 把 fields 包装成桥接规则 JSON（{"fields":{...}}，order
// 不参与桥接，与 PortXbpqField 同约定）。
func xbpqRuleBridgeJSON(fields map[string]string) string {
	encoded, err := json.Marshal(struct {
		Fields map[string]string `json:"fields"`
	}{Fields: fields})
	if err != nil {
		return ""
	}
	return string(encoded)
}

// field 依次尝试多个字段名（含 XBPQ 常见别名）。
func (r xbpqRule) field(names ...string) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	namesJSON, err := json.Marshal(names)
	if err != nil {
		return ""
	}
	return rustXbpq.PortXbpqField(xbpqRuleBridgeJSON(r.fields), string(namesJSON))
}

func (r xbpqRule) homeURL() string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqHomeURL(xbpqRuleBridgeJSON(r.fields))
}

func (r xbpqRule) userAgent() string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqUserAgent(xbpqRuleBridgeJSON(r.fields))
}

// ---- 自定义请求头 ----
//
// 规则字段（与 XBPQ jar、wrxbpq 写源工具的字段字典一致）：
//
//	头部集合   Key$Value#Key$Value   站点所有页面请求附加头（Authorization / Cookie / Referer …）
//	播放请求头  同上                   取直链与播放阶段专用，同名键覆盖 头部集合
//
// 分隔符兼容：# 或换行或 ||；键值兼容 $ : = 三种写法。不含分隔符的裸串
// （例如直接把 UA 写进 头部集合）会被忽略，UA 仍由 请求头 字段负责。

var xbpqHeaderLineBreak = strings.NewReplacer("\r\n", "#", "\n", "#", "||", "#")

// xbpqValidHeaderName 头名必须是合法 token（字母数字与 -_），用来在 $ : = 三种
// 键值写法里挑对分隔符——否则 "Referer=https://a.test/" 会被冒号误切成
// name="Referer=https"。
func xbpqValidHeaderName(name string) bool{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqValidHeaderName(name)
}

func xbpqParseHeaderSet(raw string) map[string]string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqParseHeaderSet(raw)
	if out == "" || out == "null" {
		return nil
	}
	var headers map[string]string
	if err := json.Unmarshal([]byte(out), &headers); err != nil {
		return nil
	}
	return headers
}

// headerSet 站点级附加头（头部集合 / 请求头集合 / Headers）。
func (r xbpqRule) headerSet() map[string]string {
	return xbpqParseHeaderSet(r.field("头部集合", "请求头集合", "Headers"))
}

// playHeaderSet 播放阶段附加头：头部集合 + 播放请求头合并，后者优先。
func (r xbpqRule) playHeaderSet() map[string]string {
	site := r.headerSet()
	play := xbpqParseHeaderSet(r.field("播放请求头", "播放头部集合"))
	if len(site) == 0 && len(play) == 0 {
		return nil
	}
	merged := make(map[string]string, len(site)+len(play))
	for name, value := range site {
		merged[name] = value
	}
	for name, value := range play {
		merged[name] = value
	}
	return merged
}

// xbpqHeaderValue 大小写不敏感取某个头。
func xbpqHeaderValue(headers map[string]string, name string) string {
	for key, value := range headers {
		if strings.EqualFold(key, name) {
			return value
		}
	}
	return ""
}

// xbpqPlayReferer 播放阶段的 Referer：规则写了就用规则的，否则回落默认值。
func xbpqPlayReferer(rule xbpqRule, fallback string) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqPlayReferer(xbpqRuleBridgeJSON(rule.fields), fallback)
}

// ---- 截取引擎 ----

type xbpqStep struct {
	start       string
	end         string
	contains    []string
	notContains []string
	replaces    [][2]string
	order       []string // [排序:a>b>c]，按关键词给条目排优先级
	index       int      // [含序号:n] / [序号:n]，1 起；0 表示不启用
}

var xbpqModifierKeyword = regexp.MustCompile(`^(包含|不包含|替换|序号|含序号|截右|右截|排序)$`)

// xbpqSplitUnescaped 按分隔符切分，但跳过被反斜杠 \ 转义的分隔符（XBPQ 转义符语义：
// \$ \# \& \* \[ \] 表示该字符是本义而非连接符）。
func xbpqSplitUnescaped(s, sep string) []string {
	if sep == "" {
		return []string{s}
	}
	var out []string
	var cur strings.Builder
	for i := 0; i < len(s); {
		if s[i] == '\\' && i+1 < len(s) {
			cur.WriteByte(s[i])
			cur.WriteByte(s[i+1])
			i += 2
			continue
		}
		if strings.HasPrefix(s[i:], sep) {
			out = append(out, cur.String())
			cur.Reset()
			i += len(sep)
			continue
		}
		cur.WriteByte(s[i])
		i++
	}
	out = append(out, cur.String())
	return out
}

// xbpqUnescape 去掉转义：\$ \# \& \* \[ \] \\ → 原字符。
func xbpqUnescape(s string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqUnescape(s)
}

// xbpqTrimModifier 从 token 尾部剥出 [修饰符] 列表，返回剩余字面与修饰符。
func xbpqTrimModifier(token string) (string, []xbpqStep) {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqTrimModifier(token)
	var payload struct {
		Rest string         `json:"rest"`
		Mods []portXbpqStep `json:"mods"`
	}
	if err := json.Unmarshal([]byte(out), &payload); err != nil {
		return "", nil
	}
	mods := make([]xbpqStep, len(payload.Mods))
	for i := range payload.Mods {
		mods[i] = payload.Mods[i].toStep()
	}
	return payload.Rest, mods
}

// xbpqMatchBracket 从右往左找与末尾 ] 配对的 [（不嵌套，简单取最右）。
func xbpqMatchBracket(token string) int {
	for index := len(token) - 2; index >= 0; index-- {
		switch token[index] {
		case ']':
			return -1
		case '[':
			return index
		}
	}
	return -1
}

func xbpqSplitList(payload string) []string {
	var out []string
	for _, item := range strings.Split(payload, ",") {
		if item = strings.TrimSpace(item); item != "" {
			out = append(out, item)
		}
	}
	return out
}

// xbpqParseSteps 把「数组/列表」形态的 pattern 拆成截取步骤链。
// pattern 形如 A&&B&&C&&D：(A,B)、(C,D) 两步链；单侧截取（A&& 或 &&B）亦兼容。
// && 分隔符支持 \ 转义（\&& 中吃掉一个 &，剩下字面 &，XBPQ 转义符语义）。
func xbpqParseSteps(pattern string) []xbpqStep {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return portXbpqDecodeSteps(rustXbpq.PortXbpqParseSteps(pattern))
}

// xbpqSplitTopLevelPlus 按 + 切分，但跳过 [修饰符] 方括号内部与被转义的 +。
// 返回 nil 表示没有可切分的顶层 +（不是拼接形态）。
func xbpqSplitTopLevelPlus(pattern string) []string {
	var out []string
	var cur strings.Builder
	depth := 0
	hasPlus := false
	for i := 0; i < len(pattern); {
		if pattern[i] == '\\' && i+1 < len(pattern) {
			cur.WriteByte(pattern[i])
			cur.WriteByte(pattern[i+1])
			i += 2
			continue
		}
		switch pattern[i] {
		case '[':
			depth++
		case ']':
			if depth > 0 {
				depth--
			}
		case '+':
			if depth == 0 {
				out = append(out, cur.String())
				cur.Reset()
				hasPlus = true
				i++
				continue
			}
		}
		cur.WriteByte(pattern[i])
		i++
	}
	if !hasPlus {
		return nil
	}
	out = append(out, cur.String())
	return out
}

// xbpqConcatCut 处理 + 拼接：把 pattern 按顶层 + 拆成若干段，含 && 的段作为
// 截取指令，不含 && 的段作为字面量，顺序拼接结果。XBPQ 实战里 297 处 拼接、
// 90 处 * 通配均依赖该语义（笔记：/play/+/vod/&&.html+-1-1.html）。
func xbpqConcatCut(source, pattern string) (string, bool) {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqConcatCut(source, pattern)
	var payload struct {
		OK    bool   `json:"ok"`
		Value string `json:"value"`
	}
	if err := json.Unmarshal([]byte(out), &payload); err != nil {
		return "", false
	}
	return payload.Value, payload.OK
}

// xbpqCutOnce 按 pattern 在 source 上截取第一段。pattern 多组用 || 分隔时依次尝试。
func xbpqCutOnce(source, pattern string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqCutOnce(source, pattern)
}

func xbpqApplyStepOnce(source string, step xbpqStep) (string, bool) {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqApplyStepOnce(source, portXbpqStepsJSON([]xbpqStep{step}))
	var payload struct {
		OK    bool   `json:"ok"`
		Value string `json:"value"`
	}
	if err := json.Unmarshal([]byte(out), &payload); err != nil {
		return "", false
	}
	return payload.Value, payload.OK
}

func xbpqFinishSegment(segment string, step xbpqStep) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqFinishSegment(segment, portXbpqStepsJSON([]xbpqStep{step}))
}

// xbpqList 按数组 pattern 迭代抽取全部条目（列表层）。支持 j: json 路径数组。
func xbpqList(source, pattern string) []string {
	if source == "" || pattern == "" {
		return nil
	}
	if strings.HasPrefix(pattern, "j:") && xbpqJSONLikely(source) {
		return xbpqJSONArrayItems(source, pattern)
	}
	var items []string
	for _, part := range xbpqSplitUnescaped(pattern, "||") {
		steps := xbpqParseSteps(part)
		if len(steps) == 0 {
			continue
		}
		first := steps[0]
		rest := source
		for {
			segment, consumed, ok := xbpqApplyStepScan(rest, first)
			if !ok {
				break
			}
			if len(steps) > 1 {
				for _, step := range steps[1:] {
					segment, ok = xbpqApplyStepOnce(segment, step)
					if !ok {
						segment = ""
						break
					}
				}
			}
			if segment != "" {
				items = append(items, segment)
			}
			if consumed >= len(rest) {
				break
			}
			rest = rest[consumed:]
		}
		if len(items) > 0 {
			if len(first.order) > 0 {
				items = xbpqOrderItems(items, first.order)
			}
			break
		}
	}
	return items
}

// xbpqOrderItems 按 [排序:a>b>c] 的关键词优先级重排条目（线路数组常用）。
func xbpqOrderItems(items []string, order []string) []string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	itemsJSON, err := json.Marshal(items)
	if err != nil {
		return append([]string{}, items...)
	}
	orderJSON, err := json.Marshal(order)
	if err != nil {
		return append([]string{}, items...)
	}
	out := rustXbpq.PortXbpqOrderItems(string(itemsJSON), string(orderJSON))
	var result []string
	if err := json.Unmarshal([]byte(out), &result); err != nil {
		return append([]string{}, items...)
	}
	return result
}

// xbpqApplyStepScan 找第一个 start&&end 段；返回段内容与「消费到的绝对偏移」。
// 锚点支持 * 通配与转义；本处 start 截不出内容时自动跳到下一个 start 继续。
func xbpqApplyStepScan(source string, step xbpqStep) (string, int, bool) {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqApplyStepScan(source, portXbpqStepsJSON([]xbpqStep{step}))
	var payload struct {
		OK       bool   `json:"ok"`
		Segment  string `json:"segment"`
		Consumed int    `json:"consumed"`
	}
	if err := json.Unmarshal([]byte(out), &payload); err != nil {
		return "", 0, false
	}
	return payload.Segment, payload.Consumed, payload.OK
}

// ---- 选择器子集（p: 语法）----

type xbpqSelectorPart struct {
	tag         string
	classes     []string
	id          string
	attrs       [][2]string // key=value（value 可为空表示存在即可）
	attr        string      // 末尾 [href] 形式：取值属性
	contains    []string
	notContains []string
}

type xbpqSelector struct {
	ancestors []xbpqSelectorPart
	target    xbpqSelectorPart
	extract   string // text / html；空 = text
}

func xbpqParseSelector(pattern string) (xbpqSelector, bool) {
	body := pattern
	switch {
	case strings.HasPrefix(body, "p:"):
		body = body[2:]
	case strings.HasPrefix(body, "jsoup:"):
		body = body[6:]
	default:
		return xbpqSelector{}, false
	}
	// 修饰符后缀：[包含:xx] 作用于目标
	var contains, notContains []string
	for strings.HasSuffix(body, "]") {
		open := xbpqMatchBracket(body)
		if open < 0 {
			break
		}
		inner := body[open+1 : len(body)-1]
		word, payload, _ := strings.Cut(inner, ":")
		switch strings.TrimSpace(word) {
		case "包含":
			contains = append(contains, xbpqSplitList(payload)...)
			body = strings.TrimSpace(body[:open])
			continue
		case "不包含":
			notContains = append(notContains, xbpqSplitList(payload)...)
			body = strings.TrimSpace(body[:open])
			continue
		}
		break
	}
	parts := strings.FieldsFunc(body, func(r rune) bool { return r == ' ' || r == '>' })
	var parsed []xbpqSelectorPart
	for _, token := range parts {
		part, ok := xbpqParseSelectorPart(token)
		if !ok {
			return xbpqSelector{}, false
		}
		parsed = append(parsed, part)
	}
	if len(parsed) == 0 {
		return xbpqSelector{}, false
	}
	selector := xbpqSelector{target: parsed[len(parsed)-1], extract: "text"}
	if len(parsed) > 1 {
		selector.ancestors = parsed[:len(parsed)-1]
	}
	selector.target.contains = append(selector.target.contains, contains...)
	selector.target.notContains = append(selector.target.notContains, notContains...)
	return selector, true
}

func xbpqParseSelectorPart(token string) (xbpqSelectorPart, bool) {
	part := xbpqSelectorPart{}
	// 拆出方括号段
	var brackets []string
	var base strings.Builder
	for index := 0; index < len(token); {
		if token[index] == '[' {
			closing := strings.IndexByte(token[index:], ']')
			if closing < 0 {
				return part, false
			}
			brackets = append(brackets, token[index+1:index+closing])
			index += closing + 2
			continue
		}
		base.WriteByte(token[index])
		index++
	}
	name := base.String()
	if dot := strings.IndexByte(name, '.'); dot >= 0 {
		for _, class := range strings.Split(name[dot+1:], ".") {
			if class != "" {
				part.classes = append(part.classes, class)
			}
		}
		name = name[:dot]
	}
	if hash := strings.IndexByte(name, '#'); hash >= 0 {
		if len(name) > hash+1 {
			part.id = name[hash+1:]
		}
		name = name[:hash]
	}
	if name != "" {
		part.tag = strings.ToLower(name)
	}
	for _, bracket := range brackets {
		if bracket == "" {
			continue
		}
		if strings.ContainsAny(bracket, "=`") {
			key, value, _ := strings.Cut(strings.Trim(bracket, "`"), "=")
			value = strings.Trim(value, "'\"")
			part.attrs = append(part.attrs, [2]string{strings.ToLower(strings.TrimSpace(key)), value})
			continue
		}
		// [href] / [data-value] / [class="x"] 简写：取属性
		part.attr = bracket
	}
	return part, true
}

func xbpqPartMatches(node *html.Node, part xbpqSelectorPart, requireAttrValue bool) bool {
	if node == nil || node.Type != html.ElementNode {
		return false
	}
	if part.tag != "" && strings.ToLower(node.Data) != part.tag {
		return false
	}
	if part.id != "" && providerHTMLAttr(node, "id") != part.id {
		return false
	}
	for _, class := range part.classes {
		if !providerHTMLClass(node, class) {
			return false
		}
	}
	for _, pair := range part.attrs {
		value, found := "", false
		for _, attribute := range node.Attr {
			if strings.EqualFold(attribute.Key, pair[0]) {
				value, found = attribute.Val, true
				break
			}
		}
		if !found || (pair[1] != "" && value != pair[1]) {
			return false
		}
	}
	for _, word := range part.contains {
		if !strings.Contains(providerHTMLText(node), word) {
			return false
		}
	}
	for _, word := range part.notContains {
		if strings.Contains(providerHTMLText(node), word) {
			return false
		}
	}
	_ = requireAttrValue
	return true
}

func xbpqNodeHasAncestorChain(node *html.Node, ancestors []xbpqSelectorPart) bool {
	if len(ancestors) == 0 {
		return true
	}
	need := len(ancestors) - 1
	current := node.Parent
	for current != nil && need >= 0 {
		if current.Type == html.ElementNode && xbpqPartMatches(current, ancestors[need], false) {
			need--
		}
		current = current.Parent
	}
	return need < 0
}

// xbpqSelectorNodes 在 document 上执行选择器，返回目标节点列表。
func xbpqSelectorNodes(document *html.Node, selector xbpqSelector) []*html.Node {
	var found []*html.Node
	for _, node := range providerHTMLNodes(document, func(n *html.Node) bool { return n.Type == html.ElementNode }) {
		if !xbpqPartMatches(node, selector.target, false) {
			continue
		}
		if !xbpqNodeHasAncestorChain(node, selector.ancestors) {
			continue
		}
		found = append(found, node)
	}
	return found
}

func xbpqRenderHTML(node *html.Node) string {
	var builder strings.Builder
	if node != nil {
		_ = html.Render(&builder, node)
	}
	return builder.String()
}

// xbpqSelectorExtractString 从 html 字符串重新解析后执行选择器取第一项。
func xbpqSelectorFirstString(sourceHTML, pattern string) string{
	// 已切 Rust（portapi-xbpq-dom-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqDom.PortXbpqSelectorFirstString(sourceHTML, pattern)
}

func xbpqSelectorStrings(sourceHTML, pattern string) []string {
	selector, ok := xbpqParseSelector(pattern)
	if !ok {
		return nil
	}
	document, err := html.Parse(strings.NewReader(sourceHTML))
	if err != nil {
		return nil
	}
	var values []string
	for _, node := range xbpqSelectorNodes(document, selector) {
		if selector.target.attr != "" {
			values = append(values, strings.TrimSpace(providerHTMLAttr(node, selector.target.attr)))
			continue
		}
		if selector.extract == "html" {
			values = append(values, xbpqRenderHTML(node))
			continue
		}
		values = append(values, providerHTMLText(node))
	}
	return values
}

// ---- URL 组装 ----

// xbpqRenderURL 填充占位符并把相对路径转绝对。规则里的绝对域名与站源当前
// 地址不一致时（镜像、换域名），以站源地址为准重写 host——XBPQ 规则惯例
// 「分类url 域名 = 主页url 域名」，重写不影响内容链接（只重写请求模板）。
func xbpqRenderURL(template, base string, values map[string]string) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	valuesJSON, err := json.Marshal(values)
	if err != nil {
		return ""
	}
	return rustXbpq.PortXbpqRenderURL(template, base, string(valuesJSON))
}

// xbpqJoinLink 处理「多线链接」风格的 + 拼接（字面量用引号包裹，其余段丢弃）。
func xbpqJoinLink(pageURL, raw string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqJoinLink(pageURL, raw)
}

// xbpqIDFromLink 从详情链接提取稳定 ID。规则给了 详情url 模板时提数字 ID，
// 否则整个链接编码成 ID（详情阶段可无损还原页面地址）。
func xbpqIDFromLink(link string, numeric bool) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqIDFromLink(link, numeric)
}

// xbpqLinkFromID 还原 SourceID 对应的详情页 URL。
func xbpqLinkFromID(base, id string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqLinkFromID(base, id)
}

// ---- 抓取 ----

var xbpqCharsetPattern = regexp.MustCompile(`(?i)charset\s*=\s*["' ]?(gbk|gb2312|gb18030)`)

// xbpqFetch 按规则抓取页面文本：自定义 UA、GBK 转码、POST 支持。
// spec 形如 url;post;body 或 url;get 时取第一段为 URL，第二段为 post 则发 POST。
func (d *Downloader) xbpqFetch(ctx context.Context, raw, referer, agent string) (string, error) {
	return d.xbpqFetchWithHeaders(ctx, raw, referer, agent, nil)
}

// xbpqFetchWithHeaders 在 xbpqFetch 基础上附加规则里的 头部集合/播放请求头。
func (d *Downloader) xbpqFetchWithHeaders(ctx context.Context, raw, referer, agent string, headers map[string]string) (string, error) {
	address, method, body := xbpqSplitSpec(raw)
	if address == "" {
		return "", fmt.Errorf("规则地址为空")
	}
	if method == "" {
		if agent = strings.TrimSpace(agent); agent != "" {
			ctx = context.WithValue(ctx, providerTextUserAgentKey{}, agent)
		}
		if len(headers) > 0 {
			ctx = context.WithValue(ctx, providerTextHeadersKey{}, headers)
		}
		payload, err := d.fetchProviderText(ctx, address, referer)
		if err != nil {
			return "", err
		}
		return xbpqDecodeBody(payload), nil
	}
	request := duanjuRequest{
		Method:  method,
		Address: address,
		Referer: referer,
		Agent:   xbpqAgent(agent),
		Headers: xbpqMergeHeaders(headers, map[string]string{"Content-Type": "application/x-www-form-urlencoded"}),
		Body:    []byte(body),
	}
	payload, err := d.duanjuDo(ctx, request)
	if err != nil {
		return "", err
	}
	return xbpqDecodeBody(string(payload)), nil
}

func xbpqAgent(agent string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqAgent(agent)
}

// xbpqMergeHeaders 合并多组请求头，后面的覆盖前面的；全空返回 nil。
func xbpqMergeHeaders(groups ...map[string]string) map[string]string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	groupsJSON, err := json.Marshal(groups)
	if err != nil {
		return nil
	}
	out := rustXbpq.PortXbpqMergeHeaders(string(groupsJSON))
	if out == "" || out == "null" {
		return nil
	}
	var merged map[string]string
	if err := json.Unmarshal([]byte(out), &merged); err != nil {
		return nil
	}
	return merged
}

// xbpqSplitSpec 解析 `url;post;body` / `url;get` 形态。
func xbpqSplitSpec(raw string) (address, method, body string) {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqSplitSpec(raw)
	var payload struct {
		Address string `json:"address"`
		Method  string `json:"method"`
		Body    string `json:"body"`
	}
	if err := json.Unmarshal([]byte(out), &payload); err != nil {
		return "", "", ""
	}
	return payload.Address, payload.Method, payload.Body
}

// xbpqDecodeBody GBK/GB2312 页面转 UTF-8。
func xbpqDecodeBody(body string) string {
	if body == "" {
		return body
	}
	head := body
	if len(head) > 4096 {
		head = head[:4096]
	}
	if !xbpqCharsetPattern.MatchString(head) {
		return body
	}
	decoded, _, err := transform.String(simplifiedchinese.GBK.NewDecoder(), body)
	if err != nil || strings.TrimSpace(decoded) == "" {
		return body
	}
	return decoded
}

// ---- 管道 ----

// xbpqPage 是分类 URL 的一页：渲染 + 抓取 + 抽取条目。
func (d *Downloader) xbpqPage(ctx context.Context, base, pageURL string) (string, error) {
	return d.xbpqFetch(ctx, pageURL, base+"/", base)
}

// xbpqItems 抽取列表条目（selector 模式返回节点，cut 模式返回字符串段）。
type xbpqItem struct {
	text string
	node *html.Node
	doc  *html.Node
}

func (d *Downloader) xbpqExtractItems(ctx context.Context, rule xbpqRule, base, pageURL, prefix string) ([]xbpqItem, error) {
	body, err := d.xbpqFetchWithHeaders(ctx, pageURL, base+"/", rule.userAgent(), rule.headerSet())
	if err != nil {
		// 抓取失败（403/超时/DNS）必须原样上抛：否则会被上层统一报成
		// 「未抽取到列表条目」，让用户误以为规则写错，排查方向被带偏。
		return nil, err
	}
	if strings.TrimSpace(body) == "" {
		return nil, fmt.Errorf("站点返回空页面")
	}
	arrayPattern := rule.field(prefix+"数组", "数组")
	// json 模式数组（笔记 item 7）：二次截取先按路径缩小，数组按路径迭代元素。
	if arrayPattern != "" && strings.HasPrefix(arrayPattern, "j:") {
		if region := rule.field(prefix+"二次截取", "二次截取"); region != "" && strings.HasPrefix(region, "j:") {
			if scoped := xbpqJSONPathRaw(body, region); scoped != "" {
				body = scoped
			}
		}
		var items []xbpqItem
		for _, one := range xbpqJSONArrayItems(body, arrayPattern) {
			items = append(items, xbpqItem{text: one})
		}
		if len(items) > 0 {
			return items, nil
		}
	}
	if arrayPattern == "" {
		if jsonItems := xbpqJSONList(body, rule, prefix); len(jsonItems) > 0 {
			return jsonItems, nil
		}
		return nil, nil
	}
	document, _ := html.Parse(strings.NewReader(body))
	if strings.HasPrefix(arrayPattern, "p:") || strings.HasPrefix(arrayPattern, "jsoup:") {
		selector, ok := xbpqParseSelector(arrayPattern)
		if !ok {
			return nil, nil
		}
		var items []xbpqItem
		for _, node := range xbpqSelectorNodes(document, selector) {
			items = append(items, xbpqItem{node: node, doc: document, text: xbpqRenderHTML(node)})
		}
		return items, nil
	}
	// 截掉 [列表] 之外的部分：二次截取先行
	if region := rule.field(prefix+"二次截取", "二次截取"); region != "" {
		if cut := xbpqCutOnce(body, region); cut != "" {
			body = cut
			document, _ = html.Parse(strings.NewReader(body))
		}
	}
	var items []xbpqItem
	for _, segment := range xbpqList(body, arrayPattern) {
		items = append(items, xbpqItem{text: segment, doc: document})
	}
	if len(items) == 0 {
		// 通用兜底：主 数组 模式截不到时尝试 <li>/<a>/<article> 通用容器，
		// 提升对未覆盖站点结构的适应性（模板未命中或 pattern 与实际 HTML 不符时救场）。
		for _, fallback := range []string{"<li&&</li>", "<a &&</a>", "<article&&</article>", "class=\"item\"&&</div>", "class=\"card\"&&</div>"} {
			if extra := xbpqList(body, fallback); len(extra) > 0 {
				for _, seg := range extra {
					items = append(items, xbpqItem{text: seg, doc: document})
				}
				break
			}
		}
	}
	if len(items) == 0 {
		if jsonItems := xbpqJSONList(body, rule, prefix); len(jsonItems) > 0 {
			return jsonItems, nil
		}
	}
	return items, nil
}

// xbpqJSONList 兜底：页面里嵌着 MacCMS 风格 JSON（vod_name/vod_id…）时直接解析。
func xbpqJSONList(body string, rule xbpqRule, prefix string) []xbpqItem {
	start := strings.Index(body, `[{`)
	if start < 0 {
		return nil
	}
	decoder := json.NewDecoder(strings.NewReader(body[start:]))
	var payload any
	if decoder.Decode(&payload) != nil {
		return nil
	}
	var rows []any
	switch typed := payload.(type) {
	case []any:
		rows = typed
	case map[string]any:
		for _, key := range []string{"list", "data", "result", "rows"} {
			if entries, found := typed[key].([]any); found {
				rows = entries
				break
			}
		}
	}
	var items []xbpqItem
	for _, row := range rows {
		node, ok := row.(map[string]any)
		if !ok {
			continue
		}
		body, err := json.Marshal(node)
		if err != nil {
			continue
		}
		items = append(items, xbpqItem{text: string(body)})
	}
	return items
}

func xbpqItemField(item xbpqItem, pattern string) string {
	if pattern == "" || item.text == "" {
		return ""
	}
	if strings.HasPrefix(pattern, "p:") || strings.HasPrefix(pattern, "jsoup:") {
		if item.node != nil {
			selector, ok := xbpqParseSelector(pattern)
			if !ok {
				return ""
			}
			nodes := xbpqSelectorNodes(item.node, selector)
			if len(nodes) == 0 && item.doc != nil {
				// 条目节点外的兄弟容器：在整页里找同选择器且属于本条目的第一个
				nodes = xbpqSelectorNodes(item.doc, selector)
			}
			for _, node := range nodes {
				if !xbpqPartWithin(node, item.node) {
					continue
				}
				if selector.target.attr != "" {
					return strings.TrimSpace(providerHTMLAttr(node, selector.target.attr))
				}
				return providerHTMLText(node)
			}
			if len(nodes) > 0 {
				node := nodes[0]
				if selector.target.attr != "" {
					return strings.TrimSpace(providerHTMLAttr(node, selector.target.attr))
				}
				return providerHTMLText(node)
			}
			return ""
		}
		return xbpqSelectorFirstString(item.text, pattern)
	}
	// 形如 "vod_name":"&&" 的 JSON 字段截取
	if strings.Contains(pattern, `"`) && strings.Contains(item.text, "{") && json.Valid([]byte(item.text)) {
		value := xbpqJSONField(item.text, pattern)
		if value != "" {
			return value
		}
	}
	return xbpqCutOnce(item.text, pattern)
}

func xbpqPartWithin(node, scope *html.Node) bool {
	if scope == nil {
		return true
	}
	for current := node; current != nil; current = current.Parent {
		if current == scope {
			return true
		}
	}
	return false
}

func xbpqJSONField(itemJSON, pattern string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqJSONField(itemJSON, pattern)
}

// xbpqCleanText 去除标签实体噪音。
var xbpqTagPattern = regexp.MustCompile(`(?s)<[^>]*>`)

func xbpqCleanText(value string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqCleanText(value)
}

// xbpqCategoryIDPattern 规则「分类」字段里的分类标识：既收 MacCMS 模板的纯数字
// ID，也收站点把分类写成路径片段的形态（tv、/fenlei/1…）——validNativeCategory
// 已为自定义源放行这类 ID，规则解析这里不应再按纯数字过滤。
var xbpqCategoryIDPattern = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9_/-]{0,79}$`)

// categories：分类串 name$id#name$id（含 `1--子分类$5#...` 变体）
func xbpqRuleCategories(rule xbpqRule) []nativeCategory {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqRuleCategories(xbpqRuleBridgeJSON(rule.fields))
	if out == "" || out == "null" {
		return nil
	}
	var categories []nativeCategory
	if err := json.Unmarshal([]byte(out), &categories); err != nil {
		return nil
	}
	return categories
}

// xbpqCategoryURL 渲染分类页地址（含翻页）。
func xbpqCategoryURL(rule xbpqRule, base, categoryID string, page int) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqCategoryURL(xbpqRuleBridgeJSON(rule.fields), base, categoryID, page)
}

// xbpqArrayMismatchHint 生成「条数为 0」时的定位提示：带出实际生效的 数组 模式，
// 让用户能直接对照站点 HTML 判断是模式写错还是页面结构变了。
func xbpqArrayMismatchHint(rule xbpqRule, prefix string) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqArrayMismatchHint(xbpqRuleBridgeJSON(rule.fields), prefix)
}

// ---- 目录 ----

func (d *Downloader) xbpqCatalog(ctx context.Context, source, base string, page int, category string, rule xbpqRule) ([]Drama, bool, error) {
	categoryID := strings.TrimSpace(category)
	if matches := regexp.MustCompile(`^/?(\d{1,6})(?:\.html)?$`).FindStringSubmatch(strings.TrimPrefix(categoryID, "/")); len(matches) > 1 {
		categoryID = matches[1]
	}
	if categoryID == "" {
		if categories := xbpqRuleCategories(rule); len(categories) > 0 {
			categoryID = categories[0].ID
		}
	}
	pageURL := xbpqCategoryURL(rule, base, categoryID, page)
	if pageURL == "" {
		return nil, false, fmt.Errorf("规则缺少分类url")
	}
	prefix := ""
	if categoryID != "" {
		prefix = "列表"
	}
	items, fetchErr := d.xbpqExtractItems(ctx, rule, base, pageURL, prefix)
	if len(items) == 0 {
		if fetchErr != nil {
			return nil, false, fmt.Errorf("规则列表页抓取失败：%w", fetchErr)
		}
		return nil, false, fmt.Errorf("规则未抽取到列表条目（%s）", xbpqArrayMismatchHint(rule, prefix))
	}
	titlePattern := rule.field("标题", prefix+"标题")
	linkPattern := rule.field("链接", prefix+"链接")
	// 列表封面：新写源工具把列表层封面写成 列表图片（图片/主图/封面图 都是它的别名），
	// 这里优先取 列表图片，避免规则同时写了详情封面 封面 时把列表封面取错。
	picturePattern := rule.field(prefix+"图片", "图片", "主图", "封面图")
	remarkPattern := rule.field("副标题", prefix+"副标题", "备注")
	numericID := rule.field("详情url", "详情页url") != ""
	var dramas []Drama
	for _, item := range items {
		title := xbpqCleanText(xbpqItemField(item, titlePattern))
		link := xbpqItemField(item, linkPattern)
		link = xbpqJoinLink(pageURL, link)
		if title == "" || link == "" || !strings.HasPrefix(link, "http") {
			continue
		}
		cover := xbpqJoinLink(pageURL, xbpqItemField(item, picturePattern))
		remark := xbpqCleanText(xbpqItemField(item, remarkPattern))
		id := xbpqIDFromLink(link, numericID)
		drama := Drama{
			ID:          providerDramaID(source, id),
			Source:      source,
			SourceID:    id,
			Title:       title,
			Cover:       cover,
			Remark:      remark,
			ChannelName: duanjuSourceName(source),
		}
		if number := duanjuEpisodeNumber(remark, 0); number > 0 {
			drama.EpisodeCount = json.Number(strconv.Itoa(number))
		}
		dramas = append(dramas, drama)
	}
	if len(dramas) == 0 {
		return nil, false, fmt.Errorf("规则抽取的条目缺少标题或链接")
	}
	return dramas, true, nil
}

// ---- 搜索 ----

func (d *Downloader) xbpqSearch(ctx context.Context, source, base, query string, rule xbpqRule) ([]Drama, error) {
	template := rule.field("搜索url", "搜索Url")
	if template == "" {
		return nil, fmt.Errorf("规则缺少搜索url")
	}
	encoded := url.QueryEscape(query)
	pathEscaped := url.PathEscape(query)
	candidates := []string{
		strings.NewReplacer("{wd}", encoded).Replace(template),
		strings.NewReplacer("{wd}", pathEscaped).Replace(template),
	}
	var lastErr error
	for _, candidate := range candidates {
		address, method, body := xbpqSplitSpec(candidate)
		if address == "" {
			continue
		}
		if !strings.Contains(address, "{wd}") {
			pageURL := xbpqRenderURL(address, base, map[string]string{"wd": encoded})
			if method != "" && strings.Contains(body, "{wd}") {
				body = strings.ReplaceAll(body, "{wd}", query)
			}
			items, fetchErr := d.xbpqExtractItems(ctx, rule, base, xbpqComposeSpec(pageURL, method, body), "搜索")
			if len(items) == 0 {
				items, fetchErr = d.xbpqExtractItems(ctx, rule, base, xbpqComposeSpec(pageURL, method, body), "")
			}
			if len(items) == 0 {
				if fetchErr != nil {
					lastErr = fmt.Errorf("搜索页抓取失败：%w", fetchErr)
				} else {
					lastErr = fmt.Errorf("搜索页未抽取到结果（%s）", xbpqArrayMismatchHint(rule, "搜索"))
				}
				continue
			}
			dramas, _, err := d.xbpqItemsToCatalog(ctx, source, base, pageURL, items, rule, "搜索")
			if err != nil {
				lastErr = err
				continue
			}
			return dramas, nil
		}
	}
	if lastErr == nil {
		lastErr = fmt.Errorf("搜索规则不可用")
	}
	return nil, lastErr
}

func xbpqComposeSpec(address, method, body string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqComposeSpec(address, method, body)
}

func (d *Downloader) xbpqItemsToCatalog(ctx context.Context, source, base, pageURL string, items []xbpqItem, rule xbpqRule, prefix string) ([]Drama, bool, error) {
	titlePattern := rule.field(prefix+"标题", "标题")
	linkPattern := rule.field(prefix+"链接", "链接")
	picturePattern := rule.field(prefix+"图片", "图片", "主图", "封面图")
	remarkPattern := rule.field(prefix+"副标题", "副标题")
	numericID := rule.field("详情url", "详情页url") != ""
	var dramas []Drama
	for _, item := range items {
		title := xbpqCleanText(xbpqItemField(item, titlePattern))
		link := xbpqJoinLink(pageURL, xbpqItemField(item, linkPattern))
		if title == "" || link == "" || !strings.HasPrefix(link, "http") {
			continue
		}
		id := xbpqIDFromLink(link, numericID)
		remark := xbpqCleanText(xbpqItemField(item, remarkPattern))
		dramas = append(dramas, Drama{
			ID: providerDramaID(source, id), Source: source, SourceID: id, Title: title,
			Cover: xbpqJoinLink(pageURL, xbpqItemField(item, picturePattern)), Remark: remark,
			ChannelName: duanjuSourceName(source),
		})
	}
	return dramas, len(dramas) >= 8, nil
}

// ---- 详情与分集 ----

func (d *Downloader) xbpqDetail(ctx context.Context, source, base, sourceID string, rule xbpqRule) (Drama, []Chapter, error) {
	pageURL := xbpqLinkFromID(base, sourceID)
	if pageURL == "" {
		template := rule.field("详情url", "详情页url")
		pageURL = xbpqRenderURL(template, base, map[string]string{"id": sourceID})
	}
	if pageURL == "" {
		candidates := maccmsDetailCandidates(source, base, sourceID)
		if len(candidates) > 0 {
			pageURL = candidates[0]
		}
	}
	if pageURL == "" {
		return Drama{}, nil, fmt.Errorf("无法定位详情页地址")
	}
	body, err := d.xbpqFetchWithHeaders(ctx, pageURL, base+"/", rule.userAgent(), rule.headerSet())
	if err != nil {
		return Drama{}, nil, err
	}
	document, _ := html.Parse(strings.NewReader(body))
	item := xbpqItem{text: body, doc: document}
	pick := func(patterns ...string) string {
		for _, pattern := range patterns {
			if pattern == "" {
				continue
			}
			if value := xbpqItemField(item, pattern); value != "" {
				return xbpqCleanText(value)
			}
		}
		return ""
	}
	// 详情标题优先用规则「影片名称」（「标题」字段是列表层语义，这里不借用）。
	title := pick(rule.field("影片名称"), rule.field("name"))
	if title == "" {
		title = rustXbpqMaccms.PortMaccmsDetailTitle(body)
	}
	if title == "" {
		for _, name := range []string{"h1", "h2"} {
			nodes := providerHTMLNodes(document, func(node *html.Node) bool { return node.Data == name })
			if len(nodes) > 0 {
				if text := xbpqCleanText(providerHTMLText(nodes[0])); len([]rune(text)) >= 2 && len([]rune(text)) <= 60 {
					title = text
				}
				break
			}
		}
	}
	if title == "" {
		if nodes := providerHTMLNodes(document, func(node *html.Node) bool { return node.Data == "h1" }); len(nodes) > 0 {
			title = xbpqCleanText(providerHTMLText(nodes[0]))
		}
	}
	intro := pick(rule.field("简介"), rustXbpqMaccms.PortMaccmsDetailIntro(body))
	cover := ""
	if pattern := rule.field("封面", "图片"); pattern != "" {
		cover = xbpqJoinLink(pageURL, xbpqItemField(item, pattern))
	}
	if cover == "" {
		cover = rustXbpqMaccms.PortMaccmsDetailCover(body, pageURL)
	}
	category := pick(rule.field("类型"), rustXbpqMaccms.PortMaccmsDetailCategory(body))
	drama := Drama{
		ID: providerDramaID(source, sourceID), Source: source, SourceID: sourceID,
		Title: title, Intro: intro, Cover: cover, Category: category,
		Remark: pick(rule.field("状态", "影片状态")),
		Desc:   intro,
	}
	if director := pick(rule.field("导演")); director != "" {
		drama.Tags = append(drama.Tags, "导演:"+director)
	}
	if actor := pick(rule.field("主演")); actor != "" {
		drama.Tags = append(drama.Tags, "主演:"+actor)
	}
	// MVP 裁剪：本地 Chapter 暂无多线路字段，只保留「集数最多的那条线路」
	// 作为主线路（与 maccmsapi 策略一致），多线路切换待后续版本补齐。
	episodes := xbpqEpisodes(body, pageURL, rule)
	if len(episodes) == 0 {
		return Drama{}, nil, fmt.Errorf("规则未解析到分集")
	}
	var chapters []Chapter
	number := 0
	for _, episode := range episodes {
		number++
		link := xbpqJoinLink(pageURL, episode.url)
		if link == "" {
			continue
		}
		chapters = append(chapters, duanjuChapter(source, sourceID, number, episode.title, link, link, base+"/"))
	}
	if len(chapters) == 0 {
		return Drama{}, nil, fmt.Errorf("规则未解析到可播放分集")
	}
	sortDuanjuChapters(chapters)
	drama.EpisodeCount = json.Number(strconv.Itoa(len(chapters)))
	return drama, chapters, nil
}

type xbpqEpisode struct {
	title string
	url   string
}

// xbpqEpisodes 解析播放串：播放数组→$$$ 线路→# 分集→标题$链接。
// 返回「集数最多的那条线路」作为主线路（与 API 链路同策略）。
// 规则写了「线路数组」时，按该 pattern 循环截取每个线路容器、用 $$$ 拼成多组；
// 未写时退回「播放数组」单次截取（旧行为，完全不变）。
// MVP 裁剪：上游还返回全部线路供播放时切换，本地 Chapter 暂无多线路字段，
// 先只保留主线路，多线路切换待后续版本补齐。
func xbpqEpisodes(body, pageURL string, rule xbpqRule) []xbpqEpisode {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqEpisodes(body, pageURL, xbpqRuleBridgeJSON(rule.fields))
	if out == "" || out == "null" {
		return nil
	}
	var shadow []portXbpqEpisode
	if err := json.Unmarshal([]byte(out), &shadow); err != nil {
		return nil
	}
	episodes := make([]xbpqEpisode, len(shadow))
	for i := range shadow {
		episodes[i] = xbpqEpisode{title: shadow[i].Title, url: shadow[i].URL}
	}
	return episodes
}

// xbpqResolvePage 播放页取直链：跳转播放链接模板 → 标准 player_data → MacCMS 嗅探兜底。
// MVP 裁剪：上游主线路成功后还会并发解析其余线路填入 Variants（播放时可切换）、
// 主线路失败依次尝试其它线路；本地 Chapter 暂无多线路字段，先只走主线路。
// xbpqResolveMedia 取直链。解析失败且规则配了刷新令牌时，自动换新令牌重试一次
// （令牌过期是这类接口源最常见、也最容易自动修复的失败原因）。
func (d *Downloader) xbpqResolveMedia(ctx context.Context, task Task, rule xbpqRule, base, name string) (providerMedia, error) {
	media, err := d.xbpqResolveMediaOnce(ctx, task, rule, base, name)
	if err == nil {
		return media, nil
	}
	refreshed, ok := d.xbpqRefreshAccessToken(ctx, task.Chapter.Source, rule, base)
	if !ok {
		return providerMedia{}, err
	}
	if retried, retryErr := d.xbpqResolveMediaOnce(ctx, task, refreshed, base, name); retryErr == nil {
		return retried, nil
	}
	return providerMedia{}, err
}

func (d *Downloader) xbpqResolveMediaOnce(ctx context.Context, task Task, rule xbpqRule, base, name string) (providerMedia, error) {
	pageURL := strings.TrimSpace(task.Chapter.PageURL)
	address := strings.TrimSpace(task.Chapter.VideoURL)
	referer := firstNonEmpty(task.Chapter.Referer, base+"/")
	// 规则写了 播放请求头/头部集合 的 Referer 时以规则为准：不少站点（如接口型
	// 采集站）要求固定站点 Referer，章节自带的播放页 Referer 反而会被拒。
	referer = xbpqPlayReferer(rule, referer)
	if isProviderHTTPMediaURL(address) && duanjuLooksLikeMedia(address) {
		return d.prepareWebProviderMedia(ctx, providerMedia{URL: address, Referer: referer}, name)
	}
	if pageURL == "" {
		pageURL = address
	}
	return d.xbpqResolveOne(ctx, pageURL, referer, rule, name)
}

// xbpqResolveOne 单个播放页取直链。
func (d *Downloader) xbpqResolveOne(ctx context.Context, pageURL, referer string, rule xbpqRule, name string) (providerMedia, error) {
	playHeaders := rule.playHeaderSet()
	body, err := d.xbpqFetchWithHeaders(ctx, pageURL, referer, rule.userAgent(), playHeaders)
	if err != nil {
		return providerMedia{}, err
	}
	// 交给播放器的 Referer：规则指定优先，否则用播放页地址（CDN 只认有 Referer 的站）。
	mediaReferer := xbpqPlayReferer(rule, pageURL)
	if jump := rule.field("跳转播放链接"); jump != "" {
		for _, candidate := range xbpqJumpCandidates(body, jump) {
			candidate = xbpqJoinLink(pageURL, candidate)
			candidate = maccmsNormalizePlaybackURL(candidate)
			if isProviderHTTPMediaURL(candidate) && duanjuLooksLikeMedia(candidate) {
				return d.prepareWebProviderMedia(ctx, providerMedia{URL: candidate, Referer: mediaReferer}, name)
			}
			if strings.HasPrefix(candidate, "http") && !duanjuLooksLikeMedia(candidate) {
				// 跳转到二级播放页：再取一次
				if second, secondErr := d.xbpqFetchWithHeaders(ctx, candidate, pageURL, rule.userAgent(), playHeaders); secondErr == nil {
					if direct := xbpqJumpValue(second, jump); direct != "" {
						direct = maccmsNormalizePlaybackURL(direct)
						if isProviderHTTPMediaURL(direct) {
							return d.prepareWebProviderMedia(ctx, providerMedia{URL: direct, Referer: candidate}, name)
						}
					}
				}
			}
		}
	}
	if media := maccmsPlayerURL(body); media != "" {
		media = maccmsNormalizePlaybackURL(media)
		if isProviderHTTPMediaURL(media) {
			return d.prepareWebProviderMedia(ctx, providerMedia{URL: media, Referer: mediaReferer}, name)
		}
		if parsed := d.resolveMaccmsCloudParse(ctx, body, media, pageURL); parsed != "" {
			return d.prepareWebProviderMedia(ctx, providerMedia{URL: maccmsNormalizePlaybackURL(parsed), Referer: mediaReferer}, name)
		}
	}
	return providerMedia{}, fmt.Errorf("%s未解析到播放地址", name)
}

func xbpqJumpValue(body, jump string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqJumpValue(body, jump)
}

func xbpqJumpCandidates(body, jump string) []string {
	var out []string
	if value := xbpqJumpValue(body, jump); value != "" {
		out = append(out, value)
	}
	for _, part := range strings.Split(jump, "||") {
		steps := xbpqParseSteps(part)
		if len(steps) == 0 {
			continue
		}
		segment, _, ok := xbpqApplyStepScan(body, steps[0])
		if ok && !strings.Contains(segment, "\n") && !strings.Contains(segment, " ") {
			out = append(out, segment)
		}
	}
	return dedupeStrings(out)
}

func dedupeStrings(values []string) []string {
	seen := map[string]bool{}
	var out []string
	for _, value := range values {
		if value == "" || seen[value] {
			continue
		}
		seen[value] = true
		out = append(out, value)
	}
	return out
}

// ---- 规则存取 ----

// customXBPQRule 读取自定义源携带的 XBPQ 规则；无规则返回 ok=false。
// 规则随 customSources 段下发，存放在进程内规则存储（见 provider_xbpq_source.go）。
func customXBPQRule(id string) (xbpqRule, bool) {
	raw, found := customXBPQRuleGet(id)
	if !found || strings.TrimSpace(raw) == "" {
		return xbpqRule{}, false
	}
	return parseXBPQRule(raw)
}

// xbpqCategories 分类列表（规则驱动）。
func (d *Downloader) xbpqCategories(rule xbpqRule) []nativeCategory {
	return xbpqRuleCategories(rule)
}
