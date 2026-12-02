package core

import (
	rustCustomSources "rust-anything.local/portapi_custom_sources_rs"

	"fmt"

	"regexp"
	"strings"

	"github.com/dop251/goja"

	"duanjuapp/native/provider"
	"duanjuapp/native/sources/maccmsapi"
)

// 自定义 maccms 点播源（用户在本机添加，经 config.source 的 customSources
// 段下发动态注册）。Go 侧是权威校验：ID 必须是 custom- 前缀（由 Dart 依
// URL 摘要生成，天然不与内置源冲突，仍防御性复检）、名称非空、地址为合法
// 根地址、分类限定三枚举、typeID 为可选安全短串、总数上限 16。任一条目
// 非法即整体拒绝（保持现状），与 sourceConfig 其它段的整段语义一致。
// 空列表合法，语义为清空全部自定义源。自定义源只存在于进程内，Dart 每次
// 启动都会重发全量，无需落盘。

const customSourceLimit = 16

// customSourceMaxBytes 限制自定义源携带的 XBPQ 爬虫规则 JSON 大小，
// 与上游 guoappxxx 实现保持一致（256KB），防止异常配置撑爆内存。
const customSourceMaxBytes = 256 * 1024

var customSourceIDPattern = regexp.MustCompile(`^custom-[a-z0-9]{4,40}$`)

var customSourceTypeIDPattern = regexp.MustCompile(`^[0-9A-Za-z_-]{0,32}$`)

type customSourceSpec struct {
	id       string
	name     string
	base     string
	category provider.Category
	typeID   string
	headers  map[string]string
	rule     string // XBPQ 爬虫规则 JSON（可选；非空时注册 xbpqSource 而非 maccmsapi）
	script   string // drpy JS 爬虫脚本（可选；非空时注册 drpySource，与 rule 互斥）
}

// applyCustomSources 校验并注册自定义源，返回生效 ID 列表（保持输入顺序）。
// 相对当前已注册的自定义源做差量：新增/变更 Register（同 ID 覆盖），
// 消失的 UnregisterCustom。
func applyCustomSources(list []any) ([]string, error) {
	if len(list) > customSourceLimit {
		return nil, fmt.Errorf("自定义源超过上限 %d", customSourceLimit)
	}
	specs := make([]customSourceSpec, 0, len(list))
	seen := map[string]bool{}
	for _, raw := range list {
		spec, ok := parseCustomSourceSpec(raw)
		if !ok {
			return nil, fmt.Errorf("自定义源条目非法")
		}
		if seen[spec.id] {
			return nil, fmt.Errorf("自定义源 ID 重复: %s", spec.id)
		}
		seen[spec.id] = true
		specs = append(specs, spec)
	}
	desired := make(map[string]customSourceSpec, len(specs))
	for _, spec := range specs {
		desired[spec.id] = spec
	}
	for _, id := range registeredCustomSourceIDs() {
		if _, keep := desired[id]; !keep {
			provider.UnregisterCustom(id)
			customXBPQRuleSet(id, "") // 站源移除时同步清掉规则副本
		}
	}
	ids := make([]string, 0, len(specs))
	for _, spec := range specs {
		switch {
		case spec.script != "":
			// drpy 脚本源：注册 goja 驱动的站源包装器。
			provider.Register(&drpySource{spec: spec.providerSpec(), script: spec.script})
		case spec.rule != "":
			// XBPQ 规则源：规则存进程内，注册规则驱动的站源包装器。
			customXBPQRuleSet(spec.id, spec.rule)
			provider.Register(&xbpqSource{spec: spec.providerSpec(), rule: spec.rule})
		default:
			provider.Register(maccmsapi.New(spec.providerSpec(), spec.typeID))
		}
		ids = append(ids, spec.id)
	}
	return ids, nil
}

// registeredCustomSourceIDs 列出当前已注册的自定义源 ID。
func registeredCustomSourceIDs() []string {
	var out []string
	for _, p := range provider.All() {
		if provider.IsCustomSourceID(p.Spec().ID) {
			out = append(out, p.Spec().ID)
		}
	}
	return out
}

// customSourceSpecToProviderSpec 把校验后的自定义源转成 maccms Spec：
// Kind 沿用内置 maccms 族；Family 走短剧族（isHuangguoProviderSource 等
// 门控按 Family 放行）。
func (spec customSourceSpec) providerSpec() provider.Spec {
	return provider.Spec{
		ID:       spec.id,
		Name:     spec.name,
		Base:     spec.base,
		Kind:     "maccms",
		Category: spec.category,
		Headers:  spec.headers,
		Family:   provider.FamilyDuanju,
		Searcher: true,
		Paged:    true,
	}
}

// 自定义源名称关键词（编译一次复用）：字段认不出时按名称猜分类。
var (
	customAdultNamePattern = regexp.MustCompile(`成人|福利|私密|情色`)
	customVideoNamePattern = regexp.MustCompile(`影视|电影|视频|影院|剧场`)
)

// normalizeCustomCategory 自定义源分类自动归一：标准值直接认；常见别名
// （movie/电影/影视/duanju/成人…）映射到三枚举；字段缺失或认不出时按
// 名称关键词猜，仍判不了回落短剧。与 Dart 端
// CustomSourceSpec.normalizeCategory 同规则，界面分组与核心内容类型
// 两边口径保持一致。
func normalizeCustomCategory(raw any, name string) provider.Category {
	text := ""
	if rawText, ok := raw.(string); ok {
		text = strings.ToLower(strings.TrimSpace(rawText))
	}
	switch text {
	case "video", "movie", "movies", "film", "tv", "dianying",
		"电影", "影视", "视频", "电视剧", "长剧":
		return provider.CategoryVideo
	case "shortdrama", "duanju", "短剧":
		return provider.CategoryShortDrama
	case "adult", "r18", "18+", "av", "chengren", "成人", "福利":
		return provider.CategoryAdult
	}
	if strings.Contains(name, "短剧") {
		return provider.CategoryShortDrama
	}
	if customAdultNamePattern.MatchString(name) {
		return provider.CategoryAdult
	}
	if customVideoNamePattern.MatchString(name) {
		return provider.CategoryVideo
	}
	return provider.CategoryShortDrama
}

// parseCustomSourceSpec 解析并校验单条自定义源。字段：
//
//	{"id": "custom-xxxx", "name": "我的源", "url": "https://host",
//	 "category": "shortDrama|video|adult", "typeId": "1"}
//
// category 可省略（默认 shortDrama）；typeId 可省略（拉源站分类）。
func parseCustomSourceSpec(raw any) (customSourceSpec, bool) {
	entry, ok := raw.(map[string]any)
	if !ok {
		return customSourceSpec{}, false
	}
	id, ok := entry["id"].(string)
	if !ok {
		return customSourceSpec{}, false
	}
	id = strings.ToLower(strings.TrimSpace(id))
	if !customSourceIDPattern.MatchString(id) {
		return customSourceSpec{}, false
	}
	// 防御性复检：即使 ID 模式匹配，也不允许覆盖非 custom- 前缀的内置源。
	if existing, found := provider.SpecOf(id); found && !provider.IsCustomSourceID(existing.ID) {
		return customSourceSpec{}, false
	}
	name, ok := entry["name"].(string)
	if !ok {
		return customSourceSpec{}, false
	}
	name = sanitizeCustomSourceName(name)
	if name == "" || len([]rune(name)) > 32 {
		return customSourceSpec{}, false
	}
	base, ok := entry["url"].(string)
	if !ok {
		return customSourceSpec{}, false
	}
	base = normalizeCustomSourceBase(base)
	if !validSourceBaseURL(base) {
		return customSourceSpec{}, false
	}
	// 分类自动归一：字段缺失或写法不标准（movie/电影/duanju…）不再拒绝
	// 整条源——category 只影响分组，宽松处理无风险，且与 Dart 端
	// CustomSourceSpec.normalizeCategory 同规则，两边口径保持一致。
	category := normalizeCustomCategory(entry["category"], name)
	typeID := ""
	if rawTypeID, present := entry["typeId"]; present && rawTypeID != nil {
		text, ok := rawTypeID.(string)
		if !ok {
			return customSourceSpec{}, false
		}
		typeID = strings.TrimSpace(text)
		if !customSourceTypeIDPattern.MatchString(typeID) {
			return customSourceSpec{}, false
		}
	}
	headers, ok := parseCustomSourceHeaders(entry["headers"])
	if !ok {
		return customSourceSpec{}, false
	}
	// rule 可选：XBPQ 爬虫规则 JSON。非空时必须是可解析的规则且不超大小上限，
	// 防止把任意长文本塞进来当规则用。
	rule := ""
	if rawRule, present := entry["rule"]; present && rawRule != nil {
		text, ok := rawRule.(string)
		if !ok {
			return customSourceSpec{}, false
		}
		text = strings.TrimSpace(text)
		if text != "" {
			if len(text) > customSourceMaxBytes {
				return customSourceSpec{}, false
			}
			if _, ok := parseXBPQRule(text); !ok {
				return customSourceSpec{}, false
			}
			rule = text
		}
	}
	// script 可选：drpy JS 爬虫脚本。非空时做大小上限与语法校验
	// （goja.Compile 只查语法，不执行），防止把任意长文本塞进来当脚本用。
	script := ""
	if rawScript, present := entry["script"]; present && rawScript != nil {
		text, ok := rawScript.(string)
		if !ok {
			return customSourceSpec{}, false
		}
		text = strings.TrimSpace(text)
		if text != "" {
			if len(text) > customSourceMaxBytes {
				return customSourceSpec{}, false
			}
			if _, err := goja.Compile("drpy-script", text, false); err != nil {
				return customSourceSpec{}, false
			}
			script = text
		}
	}
	// rule 与 script 互斥：同时给出无法判定意图，整条拒绝。
	if rule != "" && script != "" {
		return customSourceSpec{}, false
	}
	return customSourceSpec{
		id:       id,
		name:     name,
		base:     base,
		category: category,
		typeID:   typeID,
		headers:  headers,
		rule:     rule,
		script:   script,
	}, true
}

// parseCustomSourceHeaders 校验自定义站源的请求头表：最多 8 条、键只含
// 字母数字与短横线、值不含 CRLF（防头注入）、禁止覆盖 Host/Content-Length。
// 非法条目整段拒绝，与 sourceConfig 其它段的语义一致。
func parseCustomSourceHeaders(raw any) (map[string]string, bool) {
	if raw == nil {
		return nil, true
	}
	entries, ok := raw.(map[string]any)
	if !ok || len(entries) > 8 {
		return nil, false
	}
	out := make(map[string]string, len(entries))
	for key, value := range entries {
		name := strings.TrimSpace(key)
		text, ok := value.(string)
		if !ok {
			return nil, false
		}
		text = strings.TrimSpace(text)
		if name == "" || text == "" || len(name) > 64 || len(text) > 512 ||
			strings.ContainsAny(name, "\r\n") || strings.ContainsAny(text, "\r\n") {
			return nil, false
		}
		for _, r := range name {
			valid := r >= 'A' && r <= 'Z' || r >= 'a' && r <= 'z' ||
				r >= '0' && r <= '9' || r == '-'
			if !valid {
				return nil, false
			}
		}
		lower := strings.ToLower(name)
		if lower == "host" || lower == "content-length" {
			return nil, false
		}
		out[name] = text
	}
	if len(out) == 0 {
		return nil, true
	}
	return out, true
}

// sanitizeCustomSourceName 清理名称里的控制字符与首尾空白。
func sanitizeCustomSourceName(text string) string{
	// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCustomSources.PortSanitizeCustomSourceName(text)
}

// normalizeCustomSourceBase 把 TVBox 等配置里常见的完整 CMS 接口地址
// （https://host/api.php/provide/vod/?ac=videolist）归一化为站点根地址。
// maccmsapi 会自行拼接 /api.php/provide/vod/?ac=list，若不归一化会拼出
// 双段路径；子目录部署的站点根（如 /maccms）需要保留。
// 规则与 Dart 侧 CustomSourceSpec.normalizeUrl 保持一致。
func normalizeCustomSourceBase(raw string) string{
	// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCustomSources.PortNormalizeCustomSourceBase(raw)
}
