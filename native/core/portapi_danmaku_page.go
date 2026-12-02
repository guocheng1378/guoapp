package core

// 迁移导出包装（弹幕页解析与播放身份提取）：把 ui_playback_danmaku.go 的
// 纯函数包成导出形式供 rust-anything 识别。随 Go 兜底删除落定，包装层
// 与 crate 一并本地入库（第 64 单元口径）。

import (
	"encoding/json"
)

// danmakuPlaybackIDsOut 是 PortDanmakuPlaybackIDs 的输出信封。
type danmakuPlaybackIDsOut struct {
	Source string `json:"source"`
	Series string `json:"series"`
	Video  string `json:"video"`
	OK     bool   `json:"ok"`
}

// dongpiandiPlaybackIDsOut 是 PortDongpiandiPlaybackIDs 的输出信封。
type dongpiandiPlaybackIDsOut struct {
	Series string `json:"series"`
	Video  string `json:"video"`
	OK     bool   `json:"ok"`
}

// PortDanmakuPlaybackIDs 包装 danmakuPlaybackIDs：任务字段平铺入参。
func PortDanmakuPlaybackIDs(dramaID, chapterSource, chapterID string) string {
	task := Task{DramaID: dramaID, Chapter: Chapter{Source: chapterSource, ID: chapterID}}
	source, series, video, ok := danmakuPlaybackIDs(task)
	body, _ := json.Marshal(danmakuPlaybackIDsOut{Source: source, Series: series, Video: video, OK: ok})
	return string(body)
}

// PortDongpiandiPlaybackIDs 包装 dongpiandiPlaybackIDs：任务字段平铺入参。
func PortDongpiandiPlaybackIDs(dramaID, chapterSource, chapterID string) string {
	task := Task{DramaID: dramaID, Chapter: Chapter{Source: chapterSource, ID: chapterID}}
	series, video, ok := dongpiandiPlaybackIDs(task)
	body, _ := json.Marshal(dongpiandiPlaybackIDsOut{Series: series, Video: video, OK: ok})
	return string(body)
}

// PortParseHongguoDanmaku 包装 parseHongguoDanmaku：result 以 JSON 文本传入，
// 包装层按 encoding/json 标准语义解码（数字落 float64，与真实调用方一致）。
// 解码失败与业务错误统一 "ERR:" 前缀返回。
func PortParseHongguoDanmaku(result, videoID string, start, duration int64) string {
	var decoded any
	if err := json.Unmarshal([]byte(result), &decoded); err != nil {
		return "ERR:" + err.Error()
	}
	decodedMap, _ := decoded.(map[string]any)
	page, err := parseHongguoDanmaku(decodedMap, videoID, start, duration)
	if err != nil {
		return "ERR:" + err.Error()
	}
	body, err := json.Marshal(page)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(body)
}
