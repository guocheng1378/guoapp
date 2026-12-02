package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖 app_playback_routes.go 线路选择纯函数集群：线路去重排序与清晰度
// 过滤（nativePlaybackChoices）、线路显示名（nativeRouteLabels）、官方线
// 标记（nativeRouteOfficial）。引擎会话状态、流服务器与凭证时效按范围跳过；
// choice 的 danmaku/skip/task/index 等字段由调用方持有，不进对拍面。

import (
	"encoding/json"
)

// playbackChoiceOut 是 nativePlaybackChoice 的可序列化投影。
type playbackChoiceOut struct {
	Media     []providerMedia `json:"media"`
	Qualities []int           `json:"qualities"`
}

// PortNativePlaybackChoices 是 nativePlaybackChoices 的录制包装：
// 媒体入参含 Variants（首元素为 media 自身）；返回去重排序后的线路表
// （Variants 已剥离）与清晰度档位（降序）。
func PortNativePlaybackChoices(mediaJSON string, quality int) string {
	var media providerMedia
	if err := json.Unmarshal([]byte(mediaJSON), &media); err != nil {
		return "ERR:" + err.Error()
	}
	choice := nativePlaybackChoices(media, quality)
	body, _ := json.Marshal(playbackChoiceOut{Media: choice.media, Qualities: choice.qualities})
	return string(body)
}

// PortNativeRouteLabels 是 nativeRouteLabels 的录制包装：少于 2 条线路
// 返回 "null"，否则逐条 TrimSpace(Label)。
func PortNativeRouteLabels(mediaJSON string) string {
	var media []providerMedia
	if err := json.Unmarshal([]byte(mediaJSON), &media); err != nil {
		return "ERR:" + err.Error()
	}
	body, _ := json.Marshal(nativeRouteLabels(media))
	return string(body)
}

// PortNativeRouteOfficial 是 nativeRouteOfficial 的录制包装：少于 2 条
// 线路或没有任何官方票据返回 "null"，否则逐条布尔标记。
func PortNativeRouteOfficial(mediaJSON string) string {
	var media []providerMedia
	if err := json.Unmarshal([]byte(mediaJSON), &media); err != nil {
		return "ERR:" + err.Error()
	}
	body, _ := json.Marshal(nativeRouteOfficial(media))
	return string(body)
}
