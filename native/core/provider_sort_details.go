package core

import (
	rustRankingsHuangdou "rust-anything.local/portapi_rankings_huangdou_rs"
	rustRuntimeNormalize "rust-anything.local/portapi_runtime_normalize_rs"
	rustSort "rust-anything.local/portapi_sort_rs"

	"regexp"

)

// reDateText 匹配文本中的 YYYY-M-D 日期片段（承接自原 provider_huangguo.go）。
var reDateText = regexp.MustCompile(`\d{4}-\d{1,2}-\d{1,2}`)

// normalizeDate 从任意文本中提取首个合法的 YYYY-MM-DD 日期，失败返回空串。
func normalizeDate(s string) string{
	// 已切 Rust（portapi-rankings-huangdou-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustRankingsHuangdou.PortNormalizeDate(s)
}

func providerReleaseDate(value string) string{
	// 已切 Rust（portapi-runtime-normalize-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustRuntimeNormalize.PortProviderReleaseDate(value)
}

func providerTimestampDate(value string) string{
	// 已切 Rust（portapi-sort-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSort.PortProviderTimestampDate(value)
}
