package core

import (
	rustJsmanifest "rust-anything.local/portapi_jsmanifest_rs"
	"strconv"

	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"regexp"

	"strings"
)

// JS 模块清单与索引解析集群（第 70 单元迁移单元文件）：js_module_manifest.go 的
// JSModuleManifest 解码/normalize/validate、js_module_install.go 的
// parseJSModule/moduleInfoOf/jsModuleHostClaimed/parseModuleAddress、
// js_module_index.go 的 parseModuleIndex/jsModulePrepend、js_module_host.go
// 的 preserveIntegers/jsModuleLaneOf、setJSModuleSourceURL 的纯推导部分。
// 不迁：zipJSModuleFiles/modulePackageFiles（zip 编解码，Go archive/zip 字节
// 级对齐成本高）、isBundledJSModule（读内置模块目录）、网络下载与安装落盘。
//
// 桥接口径：
//   - manifest/raw 以 JSON 文本传入；解码失败属生产不可达路径（调用方已持
//     有结构体或已解码字节），统一按固定信封输出。
//   - parseJSModule 的 code 参数在本函数体内未使用（仅 manifest 参与校验），
//     桥接省略 code 入参。
//   - setJSModuleSourceURL 的全局覆盖状态不入桥接：导出其纯推导部分
//     jsModuleSourceOverride(raw) → (indexOverride, fileOverride)，
//     调用方自行落全局变量。

const (
	// jsModuleAPIVersion 是本运行时支持的模块接口版本，与上游一致。
	jsModuleAPIVersion = 1
	// jsModuleRuntimeJS 是当前唯一支持的模块运行时。
	jsModuleRuntimeJS = "js"
	// jsModuleManifestFile 是上游模块包的清单文件名。
	jsModuleManifestFile = "manifest.json"
	// jsModuleEntryFile 是模块入口脚本文件名。
	jsModuleEntryFile = "main.js"
	// jsModuleManifestBytes 是清单的体积上限。
	jsModuleManifestBytes = 64 << 10
)

// jsModuleIDPattern 约束模块标识：只允许小写字母、数字、下划线与连字符，最长 32 位。
var jsModuleIDPattern = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,31}$`)

// JSModuleRanking 是模块声明的榜单（上游 ModuleRanking）。
type JSModuleRanking struct {
	ID          string `json:"id"`
	Name        string `json:"name"`
	Description string `json:"description"`
}

// JSModuleManifest 是一个模块包的清单。
type JSModuleManifest struct {
	ID          string `json:"id"`
	Name        string `json:"name"`
	Version     string `json:"version"`
	Description string `json:"description"`

	// API 是模块接口版本，必须等于 jsModuleAPIVersion。
	API int `json:"api"`
	// Runtime 是模块运行时，当前只支持 "js"。
	Runtime string `json:"runtime"`

	Hosts        []string `json:"hosts"`
	HostSuffixes []string `json:"hostSuffixes"`
	Capabilities []string `json:"capabilities"`
	// Adult 声明模块是否属于限制级站源。
	Adult *bool `json:"adult"`

	Main     string `json:"main"`
	Category string `json:"category"`
	Base     string `json:"base"`
	// BaseURL 是上游字段名（baseUrl），与 Base 等价，二者取其一。
	BaseURL string `json:"baseUrl"`
	Referer string `json:"referer"`

	Aliases   []string `json:"aliases"`
	Group     string   `json:"group"`
	GroupName string   `json:"groupName"`
	EntryName string   `json:"entryName"`
	// Family 声明模块覆盖内置 spec 时保留的站源族。留空=默认 FamilyDuanju；
	// 核心有状态源（如红果）须显式写 "huangguo" 保留 FamilyHuangguo，否则被
	// 改写成 Duanju 后会绕过 provider_media.go 的 hongguo-cenc:// 解密取流分支。
	Family string `json:"family,omitempty"`
	// SkipVIPPrompt 跳过播放前的 VIP 确认弹窗（上游同名字段）。
	SkipVIPPrompt bool `json:"skipVipPrompt"`
	// Rankings 让模块自己声明榜单（上游 ModuleRanking）：商店与榜单页据此展示。
	Rankings []JSModuleRanking `json:"rankings,omitempty"`
	// MediaAuthPaths 是模块要签发的媒体路径前缀（mediaAuth 能力）：媒体请求的
	// 路径命中任一前缀时由模块给出额外请求头；须与 capabilities 的 mediaAuth 同时声明。
	MediaAuthPaths []string `json:"mediaAuthPaths,omitempty"`
	// BrowserFingerprint 声明模块的请求需要浏览器 TLS 指纹（JA3）：
	// 部分站点对 Go 原生指纹判爬虫直接 403。命中范围含 baseUrl/referer/hosts。
	BrowserFingerprint bool `json:"browserFingerprint"`

	// RequiresAllSources 是清单格式里的历史字段（旧红果鉴变体的门控标记）。
	// 单源变体已删除、所有源恒可用，这里仅保留解析兼容，不再参与任何过滤。
	RequiresAllSources bool `json:"requiresAllSources"`
	// DisableSearch / DisablePaging 关闭模块的搜索与分页能力（默认开启）。
	DisableSearch bool `json:"disableSearch"`
	DisablePaging bool `json:"disablePaging"`
	// AllowEmptyCatalog 允许目录为空（上游同名字段）。
	AllowEmptyCatalog bool `json:"allowEmptyCatalog"`
	// Implementation 指向内置共享实现（bundled/impl/<name>.js），
	// 用于「一份实现 + 多站点清单」的模块族。
	Implementation string `json:"implementation"`
	// Config 是模块自定义参数（模块族用它承载站点差异：基址、type_id 等）。
	Config map[string]any `json:"config,omitempty"`
}

// mainFile 返回模块入口脚本文件名。
func (manifest JSModuleManifest) mainFile() string {
	if strings.TrimSpace(manifest.Main) != "" {
		return strings.TrimSpace(manifest.Main)
	}
	return jsModuleEntryFile
}

// displayName 返回模块展示名。
func (manifest JSModuleManifest) displayName() string {
	if strings.TrimSpace(manifest.Name) != "" {
		return manifest.Name
	}
	return manifest.ID
}

// baseURL 返回模块请求基址。
func (manifest JSModuleManifest) baseURL() string {
	if base := strings.TrimSpace(manifest.Base); base != "" {
		return base
	}
	return strings.TrimSpace(manifest.BaseURL)
}

// adult 返回模块是否限制级。
func (manifest JSModuleManifest) adult() bool {
	return manifest.Adult != nil && *manifest.Adult
}

// capability 报告模块是否声明了某项能力。
func (manifest JSModuleManifest) capability(name string) bool {
	for _, item := range manifest.Capabilities {
		if strings.EqualFold(strings.TrimSpace(item), name) {
			return true
		}
	}
	return false
}

// validate 校验清单。规则对齐上游：标识受限、接口版本必须匹配、运行时只支持 js。
func (manifest JSModuleManifest) validate() error {
	if !jsModuleIDPattern.MatchString(manifest.ID) {
		return errors.New("模块标识只能用小写字母、数字、下划线和连字符，最长 32 个字符")
	}
	if strings.TrimSpace(manifest.Name) == "" {
		return errors.New("模块缺少名称")
	}
	if manifest.API != 0 && manifest.API != jsModuleAPIVersion {
		return fmt.Errorf("模块接口版本为 %d，当前应用支持 %d", manifest.API, jsModuleAPIVersion)
	}
	if runtime := strings.TrimSpace(manifest.Runtime); runtime != "" && runtime != jsModuleRuntimeJS {
		return fmt.Errorf("不支持的模块运行时 %q", runtime)
	}
	return nil
}

// normalize 补齐清单的派生字段（标识为空时以目录名兜底）。
func (manifest *JSModuleManifest) normalize(id string) {
	manifest.ID = strings.TrimSpace(manifest.ID)
	if manifest.ID == "" {
		manifest.ID = strings.TrimSpace(id)
	}
	if manifest.API == 0 {
		manifest.API = jsModuleAPIVersion
	}
	if strings.TrimSpace(manifest.Runtime) == "" {
		manifest.Runtime = jsModuleRuntimeJS
	}
	if manifest.Adult == nil {
		adult := false
		manifest.Adult = &adult
	}
}

// nativeModuleInfo 是模块管理页的一条模块信息。
type nativeModuleInfo struct {
	ID           string            `json:"id"`
	Name         string            `json:"name"`
	Version      string            `json:"version"`
	Description  string            `json:"description"`
	Hosts        []string          `json:"hosts,omitempty"`
	Capabilities []string          `json:"capabilities,omitempty"`
	Rankings     []JSModuleRanking `json:"rankings,omitempty"`
	Adult        bool              `json:"adult"`
	// Category 是模块登记的站源分类（shortDrama/video/adult），Dart 侧据此把
	// 模块归入首页对应的分组；缺了它非官方表模块会被一律当成短剧类。
	Category  string `json:"category,omitempty"`
	Bundled   bool   `json:"bundled,omitempty"`
	Installed bool   `json:"installed"`
	Previous  string `json:"previous,omitempty"`
	UpdateTo  string `json:"updateTo,omitempty"`
	Token     string `json:"token,omitempty"`
	Error     string `json:"error,omitempty"`
}

// moduleInfoOf 从清单生成模块信息。
func moduleInfoOf(manifest JSModuleManifest) nativeModuleInfo {
	return nativeModuleInfo{
		ID: manifest.ID, Name: manifest.displayName(), Version: manifest.Version,
		Description: manifest.Description, Hosts: manifest.Hosts,
		Capabilities: manifest.Capabilities, Rankings: manifest.Rankings, Adult: manifest.adult(),
		Category: strings.TrimSpace(manifest.Category),
	}
}

// jsModuleHostClaimed 判断某域名/后缀是否属于该模块。
func jsModuleHostClaimed(manifest JSModuleManifest, host string) bool {
	host = strings.ToLower(strings.TrimSpace(host))
	for _, owned := range manifest.Hosts {
		if strings.EqualFold(strings.TrimSpace(owned), host) {
			return true
		}
	}
	for _, suffix := range manifest.HostSuffixes {
		if strings.EqualFold(strings.TrimSpace(suffix), host) {
			return true
		}
	}
	return false
}

// parseModuleAddress 校验模块直链地址。
func parseModuleAddress(address string) (string, error) {
	// 已切 Rust（portapi-jsmanifest-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustJsmanifest.PortParseModuleAddress(address)
	var envelope struct {
		OK      bool   `json:"ok"`
		Error   string `json:"error"`
		Address string `json:"address"`
	}
	if err := json.Unmarshal([]byte(out), &envelope); err != nil {
		return "", errors.New("模块地址无效")
	}
	if !envelope.OK {
		return "", errors.New(envelope.Error)
	}
	return envelope.Address, nil
}

const (
	// jsModuleIndexFormat 是在线索引的格式版本。
	jsModuleIndexFormat = 1
)

var (
	// 索引条目的仓库、tag 与校验和格式（usable 逐项校验）。
	jsModuleIndexRepo = regexp.MustCompile(`^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$`)
	jsModuleIndexTag  = regexp.MustCompile(`^v\d+\.\d+\.\d+$`)
	jsModuleIndexHash = regexp.MustCompile(`^[0-9a-f]{64}$`)
)

// moduleIndexEntry 是在线商店里的一个模块条目。
type moduleIndexEntry struct {
	ID          string            `json:"id"`
	Name        string            `json:"name"`
	Version     string            `json:"version"`
	Description string            `json:"description"`
	API         int               `json:"api"`
	Adult       bool              `json:"adult"`
	// Category 与 manifest 同名字段：商店条目也要带分类，Dart 侧分组才有依据。
	Category string            `json:"category,omitempty"`
	Repo     string            `json:"repo"`
	Tag      string            `json:"tag"`
	SHA256   map[string]string `json:"sha256"`
	Bundled  bool              `json:"bundled,omitempty"`
}

// usable 校验条目是否可用：接口版本匹配、标识合法、仓库与 tag 合法、校验和齐全。
func (entry moduleIndexEntry) usable() bool {
	return entry.API == jsModuleAPIVersion && jsModuleIDPattern.MatchString(entry.ID) &&
		strings.TrimSpace(entry.Name) != "" &&
		jsModuleIndexRepo.MatchString(entry.Repo) && jsModuleIndexTag.MatchString(entry.Tag) &&
		jsModuleIndexHash.MatchString(entry.SHA256[jsModuleManifestFile]) &&
		jsModuleIndexHash.MatchString(entry.SHA256[jsModuleEntryFile])
}

// parseModuleIndex 解析索引文件并过滤掉不可用条目。
func parseModuleIndex(raw []byte) ([]moduleIndexEntry, error) {
	// 已切 Rust（portapi-jsmanifest-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustJsmanifest.PortParseModuleIndex(string(raw))
	var envelope struct {
		OK      bool               `json:"ok"`
		Error   string             `json:"error"`
		Entries []moduleIndexEntry `json:"entries"`
	}
	if err := json.Unmarshal([]byte(out), &envelope); err != nil {
		return nil, errors.New("索引格式无效")
	}
	if !envelope.OK {
		return nil, errors.New(envelope.Error)
	}
	return envelope.Entries, nil
}

// jsModulePrepend 把覆盖地址置顶到地址链前面（去重，保持其余顺序）。
func jsModulePrepend(base []string, override string) []string {
	if override == "" {
		return base
	}
	out := make([]string, 0, len(base)+1)
	out = append(out, override)
	for _, addr := range base {
		if addr != override {
			out = append(out, addr)
		}
	}
	return out
}

// preserveIntegers 把超过 2^53 的整数字面量改成字符串，避免 JS 侧精度丢失。
// 站点返回的剧集 ID、签名串常有 19 位数字，JSON.parse 后会被截断。
func preserveIntegers(text string) string {
	var out strings.Builder
	out.Grow(len(text) + 64)
	inString, escaped := false, false
	for index := 0; index < len(text); {
		char := text[index]
		switch {
		case inString:
			if escaped {
				escaped = false
			} else if char == '\\' {
				escaped = true
			} else if char == '"' {
				inString = false
			}
		case char == '"':
			inString = true
		case char == '-' || char >= '0' && char <= '9':
			end := index + 1
			for end < len(text) && strings.IndexByte("0123456789+-.eE", text[end]) >= 0 {
				end++
			}
			token := text[index:end]
			value, err := strconv.ParseInt(token, 10, 64)
			if !strings.ContainsAny(token, ".eE+") && (err != nil || value > 1<<53-1 || value < -(1<<53-1)) {
				out.WriteByte('"')
				out.WriteString(token)
				out.WriteByte('"')
			} else {
				out.WriteString(token)
			}
			index = end
			continue
		}
		out.WriteByte(char)
		index++
	}
	return out.String()
}

// jsModuleLaneOf 取请求的车道名：域名。
func jsModuleLaneOf(address string) string {
	parsed, err := url.Parse(strings.TrimSpace(address))
	if err != nil || parsed.Host == "" {
		return strings.TrimSpace(address)
	}
	return parsed.Host
}

// jsModuleSourceOverride 推导热更覆盖值：raw 为合法 http(s) URL 时返回
// (索引地址, 文件模板)，文件模板从索引 URL 的目录推导
// （https://x/p/index.json → https://x/p/%[2]s/%[3]s），保证换域后
// 索引与模块文件同源；raw 无效时返回双空串（清空覆盖回落内置链）。
func jsModuleSourceOverride(raw string) (string, string) {
	// 已切 Rust（portapi-jsmanifest-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustJsmanifest.PortJsModuleSourceOverride(raw)
	var parsed struct {
		Index string `json:"index"`
		File  string `json:"file"`
	}
	if err := json.Unmarshal([]byte(out), &parsed); err != nil {
		return "", ""
	}
	return parsed.Index, parsed.File
}

// portJSONString 输出 JSON 字符串字面量（错误时按 null 处理，仅防御）。
func portJSONString(text string) string {
	encoded, err := json.Marshal(text)
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortParseJSModule 包装 parseJSModule（manifest 为 JSON 文本）。
func PortParseJSModule(manifest string) string {
	parsed, err := parseJSModule([]byte(manifest), nil)
	if err != nil {
		return `{"ok":false,"error":` + portJSONString(err.Error()) + `}`
	}
	encoded, merr := json.Marshal(parsed)
	if merr != nil {
		return `{"ok":false,"error":` + portJSONString(merr.Error()) + `}`
	}
	return `{"ok":true,"manifest":` + string(encoded) + `}`
}

// PortModuleInfoOf 包装 moduleInfoOf（manifest 为 JSON 文本）。
func PortModuleInfoOf(manifest string) string {
	var parsed JSModuleManifest
	if err := json.Unmarshal([]byte(manifest), &parsed); err != nil {
		return `{"ok":false}`
	}
	encoded, err := json.Marshal(moduleInfoOf(parsed))
	if err != nil {
		return `{"ok":false}`
	}
	return `{"ok":true,"info":` + string(encoded) + `}`
}

// PortJsModuleHostClaimed 包装 jsModuleHostClaimed。
func PortJsModuleHostClaimed(manifest string, host string) string {
	var parsed JSModuleManifest
	if err := json.Unmarshal([]byte(manifest), &parsed); err != nil {
		return `{"ok":false}`
	}
	return `{"ok":true,"claimed":` + boolJSON(jsModuleHostClaimed(parsed, host)) + `}`
}

// boolJSON 输出 JSON 布尔字面量。
func boolJSON(value bool) string {
	if value {
		return "true"
	}
	return "false"
}

// PortParseModuleAddress 包装 parseModuleAddress。
func PortParseModuleAddress(address string) string {
	kept, err := parseModuleAddress(address)
	if err != nil {
		return `{"ok":false,"error":` + portJSONString(err.Error()) + `}`
	}
	return `{"ok":true,"address":` + portJSONString(kept) + `}`
}

// PortParseModuleIndex 包装 parseModuleIndex（raw 为索引 JSON 文本）。
func PortParseModuleIndex(raw string) string {
	entries, err := parseModuleIndex([]byte(raw))
	if err != nil {
		return `{"ok":false,"error":` + portJSONString(err.Error()) + `}`
	}
	encoded, merr := json.Marshal(entries)
	if merr != nil {
		return `{"ok":false,"error":` + portJSONString(merr.Error()) + `}`
	}
	return `{"ok":true,"entries":` + string(encoded) + `}`
}

// PortJsModulePrepend 包装 jsModulePrepend（base 为 JSON 字符串数组）。
func PortJsModulePrepend(base string, override string) string {
	var addresses []string
	if err := json.Unmarshal([]byte(base), &addresses); err != nil {
		return "null"
	}
	encoded, err := json.Marshal(jsModulePrepend(addresses, override))
	if err != nil {
		return "null"
	}
	return string(encoded)
}

// PortPreserveIntegers 包装 preserveIntegers（输出 JSON 字符串字面量）。
func PortPreserveIntegers(text string) string {
	return portJSONString(preserveIntegers(text))
}

// PortJsModuleLaneOf 包装 jsModuleLaneOf（输出 JSON 字符串字面量）。
func PortJsModuleLaneOf(address string) string {
	return portJSONString(jsModuleLaneOf(address))
}

// PortJsModuleSourceOverride 导出 setJSModuleSourceURL 的纯推导部分：
// 返回 (索引覆盖, 文件模板覆盖)，全局变量由调用方落。
func PortJsModuleSourceOverride(raw string) string {
	indexOverride, fileOverride := jsModuleSourceOverride(raw)
	return `{"index":` + portJSONString(indexOverride) + `,"file":` + portJSONString(fileOverride) + `}`
}
