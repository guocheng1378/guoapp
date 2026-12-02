package core

// 第 76 单元包装层：封面地址族与杂项工具第五批。原函数分散在
// app_covers.go（validNativeCoverURL/nativeCoverReferer）、provider_legacy_cover.go
// （legacyCoverURL/repairLegacyCoverURL）、source_constants.go（resolveProviderURL/
// rehostProviderURL/sortProviderChapters）、library_fetch.go（uniqueChapters）、
// js_module_bundled.go（newerModuleVersion）、app_config_source.go
// （setAppConfigSourceURL）、diagnostics.go（redactConfiguredString）、
// portapi_sources.go（sourcesParseTime）、network_cdn.go（nativeDNSSuspect）、
// js_module_index.go（effectiveJSModuleIndexAddresses/FileAddresses）。
// 依赖注入口径：downloader.providerBaseURL / providerHosts 由调用方平铺传入。

import (
	rustMiscSmall3 "rust-anything.local/portapi_misc_small3_rs"
	"encoding/json"
	"errors"
	"net/url"
)

// PortLegacyCoverURL 包装 legacyCoverURL：任意 JSON 值 → 旧版封面地址推导。
// 解码失败走 "ERR:"（原函数无此路径，包装新增）。
func PortLegacyCoverURL(valueJSON string) string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return "ERR:" + err.Error()
	}
	return legacyCoverURL(value)
}

// PortRepairLegacyCoverURL 包装 repairLegacyCoverURL：drama 只消费 ID/Source/Cover
// 三个字段，平铺传入（整结构体解码会引入无关字段的错型路径）。
func PortRepairLegacyCoverURL(id, source, cover string) string {
	return repairLegacyCoverURL(nativeDrama{ID: id, Source: source, Cover: cover})
}

// PortNativeCoverReferer 包装 nativeCoverReferer：豆瓣/百度/黄果 AI/黄豆
// 分支的基准地址由调用方注入（生产路径仍走原函数）。
func PortNativeCoverReferer(source, address, cloudfrontBase, huangdouHost, sourceBase string) string {
	return nativeCoverRefererBases(source, address, cloudfrontBase, huangdouHost, sourceBase)
}

// PortNewerModuleVersion 包装 newerModuleVersion：三段版本号比较。
func PortNewerModuleVersion(candidate, current string) string {
	if newerModuleVersion(candidate, current) {
		return "true"
	}
	return "false"
}

// PortResolveProviderURL 包装 resolveProviderURL：相对地址补协议转绝对。
func PortResolveProviderURL(baseURL, ref string) string {
	return resolveProviderURL(baseURL, ref)
}

// PortRehostProviderURL 包装 rehostProviderURL：镜像换域。地址解析失败报
// 固定 "ERR:invalid URL"（原函数收 *url.URL，nil 由调用方保证非空；
// Go url.Parse 错误文案不进契约，包装层固定化以便对齐）。
func PortRehostProviderURL(rawURL, mirror string) string {
	parsed, err := url.Parse(rawURL)
	if err != nil {
		return "ERR:invalid URL"
	}
	return rehostProviderURL(parsed, mirror)
}

// PortUniqueChapters 包装 uniqueChapters：按 ID/VideoURL/下标去重，保序。
func PortUniqueChapters(chaptersJSON string) string {
	var chapters []Chapter
	if err := json.Unmarshal([]byte(chaptersJSON), &chapters); err != nil {
		return "ERR:" + err.Error()
	}
	data, err := json.Marshal(uniqueChapters(chapters))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}

// PortSortProviderChapters 包装 sortProviderChapters：集数稳定排序（原地语义，
// 包装按值传递后整体回出）。
func PortSortProviderChapters(chaptersJSON string) string {
	var chapters []Chapter
	if err := json.Unmarshal([]byte(chaptersJSON), &chapters); err != nil {
		return "ERR:" + err.Error()
	}
	sortProviderChapters(chapters)
	data, err := json.Marshal(chapters)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}

// PortRedactConfiguredString 包装 redactConfiguredString：五个配置密钥平铺传入，
// 逐个 ReplaceAll 后走 redactErrorString。
func PortRedactConfiguredString(text, token, aesKeyHex, interfaceKey, paramKey, paramIV string) string {
	cfg := &Config{Token: token, AESKeyHex: aesKeyHex, InterfaceKey: interfaceKey, ParamKey: paramKey, ParamIV: paramIV}
	return redactConfiguredString(cfg, text)
}

// PortSourcesParseTime 包装 sourcesParseTime：RFC3339Nano 解析，出参为
// time.Time 的 JSON 序列化（零值 "0001-01-01T00:00:00Z"）。
func PortSourcesParseTime(raw string) string {
	data, err := json.Marshal(sourcesParseTime(raw))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}

// PortNativeDNSSuspect 包装 nativeDNSSuspect：按错误文本判定是否值得换 DoH
// 地址重试。*net.DNSError 分支经字符串注入不可达（errors.As 不命中），
// 实际口径为小写包含关键词表。
func PortNativeDNSSuspect(errText string) string {
	if nativeDNSSuspect(errors.New(errText)) {
		return "true"
	}
	return "false"
}

// PortEffectiveJSModuleIndexAddresses 包装 effectiveJSModuleIndexAddresses：
// 热更覆盖由包装写入全局状态后读取生效链（测试口径，生产由 applySourceConfig 写入）。
func PortEffectiveJSModuleIndexAddresses(override string) string {
	jsModuleSourceMu.Lock()
	jsModuleIndexOverride = override
	jsModuleSourceMu.Unlock()
	data, err := json.Marshal(effectiveJSModuleIndexAddresses())
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}

// PortEffectiveJSModuleFileAddresses 同上，文件模板链。
func PortEffectiveJSModuleFileAddresses(override string) string {
	jsModuleSourceMu.Lock()
	jsModuleFileOverride = override
	jsModuleSourceMu.Unlock()
	data, err := json.Marshal(effectiveJSModuleFileAddresses())
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}

// nativeCoverRefererBases 是 nativeCoverReferer 的纯函数主体：基准地址由
// 调用方注入（原函数只做 downloader 查询后转调这里，逻辑单份维护）。
func nativeCoverRefererBases(source, address, cloudfrontBase, huangdouHost, sourceBase string) string {
	// 已切 Rust（portapi-misc-small3-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMiscSmall3.PortNativeCoverReferer(source, address, cloudfrontBase, huangdouHost, sourceBase)
}
