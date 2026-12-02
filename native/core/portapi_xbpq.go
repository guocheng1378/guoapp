package core

import (
	rustXbpq "rust-anything.local/portapi_xbpq_rs"

	"encoding/json"
	"sort"
	"strings"
)

// 迁移导出包装（XBPQ 规则引擎纯函数集群）：provider_xbpq.go 的规则解析、
// 请求头、截取引擎、URL 组装，provider_xbpq_json.go 的 JSON 路径取值，
// provider_xbpq_template.go 的模板家族，以及 provider_xbpq_maccms.go 的
// maccmsSourceIDFromURL / maccmsNormalizePlaybackURL / maccmsDecodeUnicode。
// 不迁：p:/jsoup: 选择器（依赖 x/net/html）、网络抓取、令牌刷新、站源包装。
// 录制包装，已随仓库入库。
//
// 桥接口径：
//   - xbpqRule → JSON {"fields":{...}}。order 只用于导入导出保真与令牌刷新
//     （均不在本单元），不参与桥接。
//   - parseXBPQRule 的 collect 遍历 Go map（无序）。桥接层改为按键排序后
//     遍历：非冲突键行为完全一致；归一化后同键冲突时「排序末位胜出」，
//     与生产随机序同为合法行为，桥接取确定序保证 diff/fuzz 可复现。
//   - xbpqHeaderValue / xbpqJSONField / xbpqJSONLookupFold 同理按键排序遍历。
//   - xbpqStep 未导出字段 → 影子结构 portXbpqStep（null 与缺失等价）。
//   - p:/jsoup: 前缀的截取依赖 DOM，包装层直接返回空串（生产路径该分支
//     由选择器引擎负责，本单元不覆盖）。
//   - xbpqMatchStart/MatchEnd 对空 pattern 生产路径不可达（步骤链早退），
//     包装层返回 -1 防御空锚点 panic。

// portXbpqStep 是 xbpqStep 的桥接影子结构。
type portXbpqStep struct {
	Start       string      `json:"start"`
	End         string      `json:"end"`
	Contains    []string    `json:"contains"`
	NotContains []string    `json:"notContains"`
	Replaces    [][2]string `json:"replaces"`
	Order       []string    `json:"order"`
	Index       int         `json:"index"`
}

func portXbpqStepFrom(s xbpqStep) portXbpqStep {
	return portXbpqStep{
		Start: s.start, End: s.end, Contains: s.contains, NotContains: s.notContains,
		Replaces: s.replaces, Order: s.order, Index: s.index,
	}
}

func (p portXbpqStep) toStep() xbpqStep {
	return xbpqStep{
		start: p.Start, end: p.End, contains: p.Contains, notContains: p.NotContains,
		replaces: p.Replaces, order: p.Order, index: p.Index,
	}
}

func portXbpqStepsJSON(steps []xbpqStep) string {
	if steps == nil {
		return "null"
	}
	out := make([]portXbpqStep, len(steps))
	for i := range steps {
		out[i] = portXbpqStepFrom(steps[i])
	}
	encoded, err := json.Marshal(out)
	if err != nil {
		return "null"
	}
	return string(encoded)
}

func portXbpqDecodeSteps(stepsJSON string) []xbpqStep {
	var shadow []portXbpqStep
	if err := json.Unmarshal([]byte(stepsJSON), &shadow); err != nil {
		return nil
	}
	steps := make([]xbpqStep, len(shadow))
	for i := range shadow {
		steps[i] = shadow[i].toStep()
	}
	return steps
}

// portXbpqFields 从规则 JSON 解出 fields map；解析失败返回 ok=false。
func portXbpqFields(ruleJSON string) (map[string]string, bool) {
	var shadow struct {
		Fields map[string]string `json:"fields"`
	}
	if err := json.Unmarshal([]byte(ruleJSON), &shadow); err != nil {
		return nil, false
	}
	return shadow.Fields, true
}

// portXbpqRuleFromFields 组装规则（order 不参与桥接）。
func portXbpqRuleFromFields(fields map[string]string) xbpqRule {
	return xbpqRule{fields: fields}
}

// portXbpqCollectSorted 按键排序收集（桥接确定序，见文件头说明）。
func portXbpqCollectSorted(node map[string]any, fields map[string]string) {
	keys := make([]string, 0, len(node))
	for key := range node {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	for _, key := range keys {
		nk := xbpqNormalizeKey(key)
		if nk == "" {
			continue
		}
		fields[nk] = xbpqNormalizeValue(xbpqStringValue(node[key]))
	}
}

// PortParseXBPQRule 包装 parseXBPQRule，返回 {"ok":bool,"fields":{...}|null}。
func PortParseXBPQRule(text string) string {
	text = strings.TrimSpace(text)
	ok := false
	fields := map[string]string{}
	if text != "" && len(text) <= customSourceMaxBytes {
		// @long-text:"{...}" 形态：把引用段拼回主 JSON（只做结构合并）。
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
				decoded = nil
			}
		}
		switch typed := decoded.(type) {
		case map[string]any:
			portXbpqCollectSorted(typed, fields)
		case []any:
			for _, entry := range typed {
				if node, isNode := entry.(map[string]any); isNode {
					portXbpqCollectSorted(node, fields)
				}
			}
		}
		if fields["主页url"] != "" || fields["首页url"] != "" || fields["请求"] != "" ||
			fields["分类url"] != "" || fields["分类Url"] != "" {
			ok = true
		}
	}
	if ok {
		rule := xbpqRule{fields: fields}
		rule.xbpqApplyTemplate()
	} else {
		fields = nil
	}
	payload, err := json.Marshal(struct {
		OK     bool              `json:"ok"`
		Fields map[string]string `json:"fields"`
	}{OK: ok, Fields: fields})
	if err != nil {
		return `{"ok":false,"fields":null}`
	}
	return string(payload)
}

// PortXbpqNormalizeKey 包装 xbpqNormalizeKey。
func PortXbpqNormalizeKey(key string) string { return xbpqNormalizeKey(key) }

// PortXbpqNormalizeValue 包装 xbpqNormalizeValue。
func PortXbpqNormalizeValue(value string) string { return xbpqNormalizeValue(value) }

// PortXbpqStringValue 包装 xbpqStringValue（valueJSON 为任意 JSON 值）。
func PortXbpqStringValue(valueJSON string) string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return ""
	}
	return xbpqStringValue(value)
}

// PortXbpqExtractLongText 包装 xbpqExtractLongText。
func PortXbpqExtractLongText(tail string) string { return xbpqExtractLongText(tail) }

// PortXbpqTrimTrailingComma 包装 xbpqTrimTrailingComma。
func PortXbpqTrimTrailingComma(text string) string { return xbpqTrimTrailingComma(text) }

// PortXbpqMergeLongText 包装 xbpqMergeLongText。
func PortXbpqMergeLongText(head, embedded string) string { return xbpqMergeLongText(head, embedded) }

// PortXbpqField 包装 xbpqRule.field（namesJSON 为字段名数组）。
func PortXbpqField(ruleJSON, namesJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	var names []string
	if err := json.Unmarshal([]byte(namesJSON), &names); err != nil {
		return ""
	}
	return portXbpqRuleFromFields(fields).field(names...)
}

// PortXbpqHomeURL 包装 xbpqRule.homeURL。
func PortXbpqHomeURL(ruleJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	return portXbpqRuleFromFields(fields).homeURL()
}

// PortXbpqUserAgent 包装 xbpqRule.userAgent。
func PortXbpqUserAgent(ruleJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	return portXbpqRuleFromFields(fields).userAgent()
}

// PortXbpqValidHeaderName 包装 xbpqValidHeaderName。
func PortXbpqValidHeaderName(name string) bool { return xbpqValidHeaderName(name) }

// PortXbpqParseHeaderSet 包装 xbpqParseHeaderSet，返回对象或 null。
func PortXbpqParseHeaderSet(raw string) string {
	headers := xbpqParseHeaderSet(raw)
	if headers == nil {
		return "null"
	}
	encoded, err := json.Marshal(headers)
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqHeaderValue 包装 xbpqHeaderValue（headersJSON 为对象；按键排序
// 遍历取 EqualFold 首个命中，桥接确定序）。
func PortXbpqHeaderValue(headersJSON, name string) string {
	var headers map[string]string
	if err := json.Unmarshal([]byte(headersJSON), &headers); err != nil {
		return ""
	}
	keys := make([]string, 0, len(headers))
	for key := range headers {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	for _, key := range keys {
		if strings.EqualFold(key, name) {
			return headers[key]
		}
	}
	return ""
}

// PortXbpqPlayReferer 包装 xbpqPlayReferer。
func PortXbpqPlayReferer(ruleJSON, fallback string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return fallback
	}
	return xbpqPlayReferer(portXbpqRuleFromFields(fields), fallback)
}

// PortXbpqSplitUnescaped 包装 xbpqSplitUnescaped。
func PortXbpqSplitUnescaped(s, sep string) string {
	encoded, err := json.Marshal(xbpqSplitUnescaped(s, sep))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqUnescape 包装 xbpqUnescape。
func PortXbpqUnescape(s string) string { return xbpqUnescape(s) }

// PortXbpqMatchStart 包装 xbpqMatchStart（pattern 先编译成锚点；空 pattern
// 生产不可达，防御性返回 -1）。
func PortXbpqMatchStart(pattern, source string) int {
	// 已切 Rust（portapi-xbpq-rs）：锚点编译随迁入 Rust；空 pattern 生产不可达，防御性返回 -1。
	if pattern == "" {
		return -1
	}
	return rustXbpq.PortXbpqMatchStart(pattern, source)
}

// PortXbpqMatchEnd 包装 xbpqMatchEnd。
func PortXbpqMatchEnd(pattern, source string) int {
	// 已切 Rust（portapi-xbpq-rs）：锚点编译随迁入 Rust；空 pattern 生产不可达，防御性返回 -1。
	if pattern == "" {
		return -1
	}
	return rustXbpq.PortXbpqMatchEnd(pattern, source)
}

// PortXbpqTrimModifier 包装 xbpqTrimModifier，返回 {"rest":...,"mods":[...]|null}。
func PortXbpqTrimModifier(token string) string {
	rest, mods := xbpqTrimModifier(token)
	payload, err := json.Marshal(struct {
		Rest string         `json:"rest"`
		Mods []portXbpqStep `json:"mods"`
	}{Rest: rest, Mods: portXbpqStepSlice(mods)})
	if err != nil {
		return `{"rest":"","mods":null}`
	}
	return string(payload)
}

func portXbpqStepSlice(mods []xbpqStep) []portXbpqStep {
	if mods == nil {
		return nil
	}
	out := make([]portXbpqStep, len(mods))
	for i := range mods {
		out[i] = portXbpqStepFrom(mods[i])
	}
	return out
}

// PortXbpqSplitList 包装 xbpqSplitList。
func PortXbpqSplitList(payload string) string {
	encoded, err := json.Marshal(xbpqSplitList(payload))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqParseSteps 包装 xbpqParseSteps。
func PortXbpqParseSteps(pattern string) string {
	return portXbpqStepsJSON(xbpqParseSteps(pattern))
}

// PortXbpqSplitTopLevelPlus 包装 xbpqSplitTopLevelPlus。
func PortXbpqSplitTopLevelPlus(pattern string) string {
	encoded, err := json.Marshal(xbpqSplitTopLevelPlus(pattern))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqConcatCut 包装 xbpqConcatCut，返回 {"ok":bool,"value":string}。
func PortXbpqConcatCut(source, pattern string) string {
	value, ok := xbpqConcatCut(source, pattern)
	payload, err := json.Marshal(struct {
		OK    bool   `json:"ok"`
		Value string `json:"value"`
	}{OK: ok, Value: value})
	if err != nil {
		return `{"ok":false,"value":""}`
	}
	return string(payload)
}

// PortXbpqCutOnce 包装 xbpqCutOnce；p:/jsoup: 前缀依赖 DOM，返回空串。
func PortXbpqCutOnce(source, pattern string) string {
	if strings.HasPrefix(pattern, "p:") || strings.HasPrefix(pattern, "jsoup:") {
		return ""
	}
	return xbpqCutOnce(source, pattern)
}

// PortXbpqFinishSegment 包装 xbpqFinishSegment。
func PortXbpqFinishSegment(segment, stepJSON string) string {
	steps := portXbpqDecodeSteps(stepJSON)
	if len(steps) != 1 {
		return ""
	}
	return xbpqFinishSegment(segment, steps[0])
}

// PortXbpqApplyStepOnce 包装 xbpqApplyStepOnce，返回 {"ok":bool,"value":string}。
func PortXbpqApplyStepOnce(source, stepJSON string) string {
	steps := portXbpqDecodeSteps(stepJSON)
	value, ok := "", false
	if len(steps) == 1 {
		value, ok = xbpqApplyStepOnce(source, steps[0])
	}
	payload, err := json.Marshal(struct {
		OK    bool   `json:"ok"`
		Value string `json:"value"`
	}{OK: ok, Value: value})
	if err != nil {
		return `{"ok":false,"value":""}`
	}
	return string(payload)
}

// PortXbpqApplyStepScan 包装 xbpqApplyStepScan，
// 返回 {"ok":bool,"segment":string,"consumed":int}。
func PortXbpqApplyStepScan(source, stepJSON string) string {
	steps := portXbpqDecodeSteps(stepJSON)
	segment, consumed, ok := "", 0, false
	if len(steps) == 1 {
		segment, consumed, ok = xbpqApplyStepScan(source, steps[0])
	}
	payload, err := json.Marshal(struct {
		OK       bool   `json:"ok"`
		Segment  string `json:"segment"`
		Consumed int    `json:"consumed"`
	}{OK: ok, Segment: segment, Consumed: consumed})
	if err != nil {
		return `{"ok":false,"segment":"","consumed":0}`
	}
	return string(payload)
}

// PortXbpqList 包装 xbpqList。
func PortXbpqList(source, pattern string) string {
	encoded, err := json.Marshal(xbpqList(source, pattern))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqOrderItems 包装 xbpqOrderItems（空输入返回 []，对齐 Go 非 nil 空切片）。
func PortXbpqOrderItems(itemsJSON, orderJSON string) string {
	var items []string
	_ = json.Unmarshal([]byte(itemsJSON), &items)
	var order []string
	_ = json.Unmarshal([]byte(orderJSON), &order)
	out := append([]string{}, items...)
	out = xbpqOrderItems(out, order)
	encoded, err := json.Marshal(out)
	if err != nil {
		return "[]"
	}
	return string(encoded)
}

// PortXbpqRenderURL 包装 xbpqRenderURL（valuesJSON 为对象，解码失败按空表）。
func PortXbpqRenderURL(template, base, valuesJSON string) string {
	values := map[string]string{}
	_ = json.Unmarshal([]byte(valuesJSON), &values)
	return xbpqRenderURL(template, base, values)
}

// PortXbpqJoinLink 包装 xbpqJoinLink。
func PortXbpqJoinLink(pageURL, raw string) string { return xbpqJoinLink(pageURL, raw) }

// PortXbpqIDFromLink 包装 xbpqIDFromLink。
func PortXbpqIDFromLink(link string, numeric bool) string {
	return xbpqIDFromLink(link, numeric)
}

// PortXbpqLinkFromID 包装 xbpqLinkFromID。
func PortXbpqLinkFromID(base, id string) string { return xbpqLinkFromID(base, id) }

// PortXbpqCleanText 包装 xbpqCleanText。
func PortXbpqCleanText(value string) string { return xbpqCleanText(value) }

// PortXbpqRuleCategories 包装 xbpqRuleCategories，返回 [{"id","name"}]|null。
func PortXbpqRuleCategories(ruleJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return "null"
	}
	categories := xbpqRuleCategories(portXbpqRuleFromFields(fields))
	if categories == nil {
		return "null"
	}
	encoded, err := json.Marshal(categories)
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqCategoryURL 包装 xbpqCategoryURL。
func PortXbpqCategoryURL(ruleJSON, base, categoryID string, page int) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	return xbpqCategoryURL(portXbpqRuleFromFields(fields), base, categoryID, page)
}

// PortXbpqArrayMismatchHint 包装 xbpqArrayMismatchHint。
func PortXbpqArrayMismatchHint(ruleJSON, prefix string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		// 规则解不出时等价于空规则：数组字段缺失走同一提示。
		return "规则没有「" + prefix + "数组」字段"
	}
	return xbpqArrayMismatchHint(portXbpqRuleFromFields(fields), prefix)
}

// PortXbpqComposeSpec 包装 xbpqComposeSpec。
func PortXbpqComposeSpec(address, method, body string) string {
	return xbpqComposeSpec(address, method, body)
}

// PortXbpqJumpValue 包装 xbpqJumpValue。
func PortXbpqJumpValue(body, jump string) string { return xbpqJumpValue(body, jump) }

// PortXbpqJumpCandidates 包装 xbpqJumpCandidates。
func PortXbpqJumpCandidates(body, jump string) string {
	encoded, err := json.Marshal(xbpqJumpCandidates(body, jump))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortDedupeStrings 包装 dedupeStrings。
func PortDedupeStrings(valuesJSON string) string {
	var values []string
	if err := json.Unmarshal([]byte(valuesJSON), &values); err != nil {
		return "null"
	}
	encoded, err := json.Marshal(dedupeStrings(values))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqJSONField 包装 xbpqJSONField（按键排序遍历，桥接确定序）。
func PortXbpqJSONField(itemJSON, pattern string) string {
	var node map[string]any
	if err := json.Unmarshal([]byte(itemJSON), &node); err != nil {
		return ""
	}
	key := xbpqCutOnce(pattern, `"&&"`)
	if key == "" {
		key = strings.NewReplacer(`"`, "", ":", "", "&&", "", "+", "").Replace(pattern)
		key = strings.TrimSpace(key)
	}
	keys := make([]string, 0, len(node))
	for name := range node {
		keys = append(keys, name)
	}
	sort.Strings(keys)
	for _, name := range keys {
		if strings.EqualFold(strings.TrimSpace(name), key) {
			return xbpqStringValue(node[name])
		}
	}
	return ""
}

// PortXbpqAgent 包装 xbpqAgent。
func PortXbpqAgent(agent string) string { return xbpqAgent(agent) }

// PortXbpqMergeHeaders 包装 xbpqMergeHeaders（groupsJSON 为对象数组）。
func PortXbpqMergeHeaders(groupsJSON string) string {
	var groups []map[string]string
	if err := json.Unmarshal([]byte(groupsJSON), &groups); err != nil {
		return "null"
	}
	merged := xbpqMergeHeaders(groups...)
	if merged == nil {
		return "null"
	}
	encoded, err := json.Marshal(merged)
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqSplitSpec 包装 xbpqSplitSpec。
func PortXbpqSplitSpec(raw string) string {
	address, method, body := xbpqSplitSpec(raw)
	payload, err := json.Marshal(struct {
		Address string `json:"address"`
		Method  string `json:"method"`
		Body    string `json:"body"`
	}{Address: address, Method: method, Body: body})
	if err != nil {
		return `{"address":"","method":"","body":""}`
	}
	return string(payload)
}

// PortXbpqHostOrigin 包装 xbpqHostOrigin。
func PortXbpqHostOrigin(address string) string { return xbpqHostOrigin(address) }

// PortXbpqCleanEmptySegments 包装 xbpqCleanEmptySegments。
func PortXbpqCleanEmptySegments(address string) string { return xbpqCleanEmptySegments(address) }

// PortXbpqEpisodes 包装 xbpqEpisodes，返回 [{"title","url"}]|null。
func PortXbpqEpisodes(body, pageURL, ruleJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return "null"
	}
	episodes := xbpqEpisodes(body, pageURL, portXbpqRuleFromFields(fields))
	if episodes == nil {
		return "null"
	}
	shadow := make([]portXbpqEpisode, len(episodes))
	for i := range episodes {
		shadow[i] = portXbpqEpisode{Title: episodes[i].title, URL: episodes[i].url}
	}
	encoded, err := json.Marshal(shadow)
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// portXbpqEpisode 是 xbpqEpisode 的桥接影子结构。
type portXbpqEpisode struct {
	Title string `json:"title"`
	URL   string `json:"url"`
}

// ---- JSON 路径（provider_xbpq_json.go）----

// PortXbpqJSONPathValue 包装 xbpqJSONPathValue，返回 {"ok":bool,"value":any}。
func PortXbpqJSONPathValue(source, path string) string {
	value, ok := xbpqJSONPathValue(source, path)
	payload, err := json.Marshal(struct {
		OK    bool `json:"ok"`
		Value any  `json:"value"`
	}{OK: ok, Value: value})
	if err != nil {
		return `{"ok":false,"value":null}`
	}
	return string(payload)
}

// PortXbpqJSONStringValue 包装 xbpqJSONStringValue。
func PortXbpqJSONStringValue(source, path string) string {
	return xbpqJSONStringValue(source, path)
}

// PortXbpqJSONPathRaw 包装 xbpqJSONPathRaw。
func PortXbpqJSONPathRaw(source, path string) string { return xbpqJSONPathRaw(source, path) }

// PortXbpqJSONArrayItems 包装 xbpqJSONArrayItems。
func PortXbpqJSONArrayItems(source, path string) string {
	encoded, err := json.Marshal(xbpqJSONArrayItems(source, path))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortXbpqJSONLikely 包装 xbpqJSONLikely。
func PortXbpqJSONLikely(source string) bool { return xbpqJSONLikely(source) }

// PortXbpqIsJSONPattern 包装 xbpqIsJSONPattern。
func PortXbpqIsJSONPattern(pattern string) bool { return xbpqIsJSONPattern(pattern) }

// PortXbpqDecodeBase64Segment 包装 xbpqDecodeBase64Segment。
func PortXbpqDecodeBase64Segment(s string) string { return xbpqDecodeBase64Segment(s) }

// PortXbpqBase64Wrapper 包装 xbpqBase64Wrapper，返回 {"ok":bool,"inner":string}。
func PortXbpqBase64Wrapper(pattern string) string {
	inner, ok := xbpqBase64Wrapper(pattern)
	payload, err := json.Marshal(struct {
		OK    bool   `json:"ok"`
		Inner string `json:"inner"`
	}{OK: ok, Inner: inner})
	if err != nil {
		return `{"ok":false,"inner":""}`
	}
	return string(payload)
}

// ---- MacCMS 兜底（provider_xbpq_maccms.go 纯函数）----

// PortMaccmsSourceIDFromURL 包装 maccmsSourceIDFromURL。
func PortMaccmsSourceIDFromURL(link string) string { return maccmsSourceIDFromURL(link) }

// PortMaccmsNormalizePlaybackURL 包装 maccmsNormalizePlaybackURL。
func PortMaccmsNormalizePlaybackURL(raw string) string { return maccmsNormalizePlaybackURL(raw) }

// PortMaccmsDecodeUnicode 包装 maccmsDecodeUnicode。
func PortMaccmsDecodeUnicode(value string) string { return maccmsDecodeUnicode(value) }

// ---- 令牌续期族（provider_xbpq_token.go 纯函数；网络刷新与缓存按范围跳过）----

// PortXbpqTokenRefreshEndpoint 包装 xbpqRule.tokenRefreshEndpoint。
func PortXbpqTokenRefreshEndpoint(ruleJSON, base string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	return portXbpqRuleFromFields(fields).tokenRefreshEndpoint(base)
}

// PortXbpqTokenRefreshValue 包装 xbpqRule.tokenRefreshValue。
func PortXbpqTokenRefreshValue(ruleJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	return portXbpqRuleFromFields(fields).tokenRefreshValue()
}

// PortXbpqTokenAccessPath 包装 xbpqRule.tokenAccessPath。
func PortXbpqTokenAccessPath(ruleJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	return portXbpqRuleFromFields(fields).tokenAccessPath()
}

// PortXbpqTokenRefreshPath 包装 xbpqRule.tokenRefreshPath。
func PortXbpqTokenRefreshPath(ruleJSON string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ""
	}
	return portXbpqRuleFromFields(fields).tokenRefreshPath()
}

// PortXbpqFormatHeaderSet 包装 xbpqFormatHeaderSet，入参为头部对象 JSON。
func PortXbpqFormatHeaderSet(headersJSON string) string {
	headers := map[string]string{}
	if err := json.Unmarshal([]byte(headersJSON), &headers); err != nil {
		return ""
	}
	return xbpqFormatHeaderSet(headers)
}

// PortXbpqHeaderSetWithToken 包装 xbpqHeaderSetWithToken。
func PortXbpqHeaderSetWithToken(raw, access string) string {
	return xbpqHeaderSetWithToken(raw, access)
}

// PortXbpqRuleWithToken 包装 xbpqRuleWithToken，规则以 {"fields":{...}} 跨桥
// （order 不参与桥接，与 PortXbpqField 同约定），返回同构 JSON。
func PortXbpqRuleWithToken(ruleJSON, access, refresh string) string {
	fields, ok := portXbpqFields(ruleJSON)
	if !ok {
		return ruleJSON
	}
	next := xbpqRuleWithToken(portXbpqRuleFromFields(fields), access, refresh)
	payload, err := json.Marshal(struct {
		Fields map[string]string `json:"fields"`
	}{Fields: next.fields})
	if err != nil {
		return ruleJSON
	}
	return string(payload)
}

// PortXbpqMediaToProvider 包装 xbpqMediaToProvider，入参出参均为媒体对象 JSON
// （providerMedia 无标签字段名，provider.Media 同）。
func PortXbpqMediaToProvider(mediaJSON string) string {
	var media providerMedia
	if err := json.Unmarshal([]byte(mediaJSON), &media); err != nil {
		return ""
	}
	converted, err := json.Marshal(xbpqMediaToProvider(media))
	if err != nil {
		return ""
	}
	return string(converted)
}
