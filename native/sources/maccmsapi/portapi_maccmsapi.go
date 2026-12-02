package maccmsapi

import (
	rustMaccmsapi "rust-anything.local/portapi_maccmsapi_rs"
	"encoding/json"
	"strings"

	"duanjuapp/native/provider"
)

// 迁移试点导出包装（maccmsapi 纯解析函数集群）：把 maccmsapi.go 中不依赖
// 网络与运行时状态的解析函数包成导出形式供 rust-anything 识别。
// 录制包装，已随仓库入库。
//
// 依赖说明：
//   - dramas 依赖 Source.spec（只取 ID/Name）→ specID 入参；SourceName 依赖
//     注册表 → 包装层注入 channel 名（生产路径即 SourceName(spec.ID)）。
//   - vodTime/vodDuration 为 json.RawMessage → 入参保持原始 JSON 字面量字符串。
//   - vodText/vodIDString 的 any 入参 → JSON 字符串入参，Go 侧解码。
//   - response 结构体（flexInt 自定义解码）→ JSON 字符串入参，Go 解码。

// PortVodActors 包装 vodActors，结果回 JSON 串。
func PortVodActors(raw string) string {
	out, _ := json.Marshal(vodActors(raw))
	return string(out)
}

// PortVodTimeOnlineDate 包装 vodTimeOnlineDate（rawJSON 为原始 JSON 字面量）。
func PortVodTimeOnlineDate(rawJSON string) string {
	return vodTimeOnlineDate(json.RawMessage(rawJSON))
}

// PortVodDurationSeconds 包装 vodDurationSeconds。
func PortVodDurationSeconds(rawJSON string) float64 {
	return vodDurationSeconds(json.RawMessage(rawJSON))
}

// PortVodText 包装 vodText（valueJSON 为任意 JSON 值）。
func PortVodText(valueJSON string) string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return ""
	}
	return vodText(value)
}

// PortVodIDString 包装 vodIDString。
func PortVodIDString(valueJSON string) string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return ""
	}
	return vodIDString(value)
}

// PortStripHTMLTags 包装 stripHTMLTags。
func PortStripHTMLTags(s string) string { return stripHTMLTags(s) }

// PortFirstMediaURL 包装 firstMediaURL。
func PortFirstMediaURL(play string) string { return firstMediaURL(play) }

// PortSearchURL 包装 searchURL。
func PortSearchURL(base, query string, page int) string { return searchURL(base, query, page) }

// PortCatalogURL 包装 catalogURL。
func PortCatalogURL(base, typeID string, page int) string { return catalogURL(base, typeID, page) }

// PortDramas 包装 dramas：decodedJSON 为 response 结构体 JSON，specID 为源 ID，
// channel 为频道名（生产路径 SourceName(specID)，注册表状态由包装层注入）。
// 返回 []provider.Drama 的 JSON 串。
func PortDramas(decodedJSON, specID, channel string) string {
	var decoded response
	if err := json.Unmarshal([]byte(decodedJSON), &decoded); err != nil {
		return "[]"
	}
	spec := provider.Spec{ID: specID}
	out := dramasForSpec(decoded, spec, channel)
	encoded, err := json.Marshal(out)
	if err != nil {
		return "[]"
	}
	return string(encoded)
}

// dramasForSpec 是 dramas 的可注入形态：逻辑与 (s *Source).dramas 一致，
// 仅把 spec/channel 从接收者改为参数，供迁移包装与原方法共用。
func dramasForSpec(decoded response, spec provider.Spec, channel string) []provider.Drama {
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	decodedJSON, err := json.Marshal(decoded)
	if err != nil {
		return []provider.Drama{}
	}
	out := rustMaccmsapi.PortDramas(string(decodedJSON), spec.ID, channel)
	if out == "" || out == "null" || strings.HasPrefix(out, "ERR:") {
		return []provider.Drama{}
	}
	var dramas []provider.Drama
	if err := json.Unmarshal([]byte(out), &dramas); err != nil {
		return []provider.Drama{}
	}
	return dramas
}

