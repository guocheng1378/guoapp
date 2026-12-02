package core

// 榜单解析：黄豆榜单解析已切 Rust（portapi-rankings-huangdou-rs），经桥接调用；
// 错误哨兵 errHongguoRanking* 从第 64 单元迁移前的 provider_rankings_parse.go 恢复。

import (
	"encoding/json"
	"errors"

	rustRankingsHuangdou "rust-anything.local/portapi_rankings_huangdou_rs"
)

var errHongguoRankingIncomplete = errors.New("红果榜单数据尚未完整返回，请稍后重试")
var errHongguoRankingFormat = errors.New("红果榜单格式或分页已变化，请稍后重试")

// parseHuangdouRanking 解析黄豆 /drama/rank 响应：纯函数已切 Rust，
// 这里把解码后的信封 marshal 成 JSON 过桥，再解回 rankingPage。
func parseHuangdouRanking(decoded any, page int) (rankingPage, error) {
	raw, err := json.Marshal(decoded)
	if err != nil {
		return rankingPage{}, errors.New("黄豆未返回有效榜单")
	}
	out := rustRankingsHuangdou.PortParseHuangdouRanking(string(raw), page)
	var bridge struct {
		Found bool        `json:"found"`
		Error string      `json:"error"`
		Page  rankingPage `json:"page"`
	}
	if err := json.Unmarshal([]byte(out), &bridge); err != nil || !bridge.Found {
		return rankingPage{}, errors.New("黄豆未返回有效榜单")
	}
	if bridge.Error != "" {
		return rankingPage{}, errors.New(bridge.Error)
	}
	result := bridge.Page
	result.Page = page
	return result, nil
}
