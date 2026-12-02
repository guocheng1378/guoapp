package core

import (
	rustCoreMisc "rust-anything.local/portapi_core_misc_rs"

)

// webMediaUserAgent 按地址返回取流 UA：站源特化 UA 随在线模块下发，
// 核心层只保留默认 UA 兜底。
func webMediaUserAgent(address string) string{
	// 已切 Rust（portapi-core-misc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCoreMisc.PortWebMediaUserAgent(address)
}

// 共享上下文键：官方线路旁路（健康诊断）、红果全量重签、剧库已知剧集与续页。
// 原定义随站源实现删除，这里保留核心运行时需要的键。
type officialOnlyBypassKey struct{}
type hongguoFullResolveKey struct{}
type libraryMoreKey struct{}
type libraryKnownKey struct{}

const hongguoWebUserAgent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"

// nativeSuggestion 是搜索联想的通用条目（原定义随动皮地实现删除，模块通道仍用）。
type nativeSuggestion struct {
	Label          string `json:"label"`
	Subtitle       string `json:"subtitle"`
	Intent         string `json:"intent"`
	VariantID      string `json:"variantId"`
	DirectPlayable bool   `json:"directPlayable"`
	Prompt         string `json:"prompt"`
}
