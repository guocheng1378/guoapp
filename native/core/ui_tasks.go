package core

import (
	rustRankingsHuangdou "rust-anything.local/portapi_rankings_huangdou_rs"

	"regexp"

)

var finishedEpisodeRemark = regexp.MustCompile(`(?:全\s*\d+\s*集|\d+\s*集全|已完结|大结局)`)

func releaseStatusFromRemark(remark string) string{
	// 已切 Rust（portapi-rankings-huangdou-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustRankingsHuangdou.PortReleaseStatusFromRemark(remark)
}
