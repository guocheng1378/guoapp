package provider

import "encoding/json"

// 迁移试点导出包装（provider/helpers.go 纯函数集群）：把 helpers.go 中
// 不依赖注册表运行时状态的纯函数包成导出形式供 rust-anything 识别。
// 录制包装，已随仓库入库。
//
// 依赖说明：
//   - 桥接层不支持 any / map[string]any 参数，凡原始签名含 any 的函数
//     改收 JSON 字符串，Go 侧用 encoding/json 解码（生产路径本就是
//     JSON 解析产物）后再调真实逻辑；返回 map/slice 的函数改回 JSON 字符串
//     （encoding/json 对 map 键排序，输出确定）。
//   - SplitDramaID / SourceFromDramaID / SourceName 依赖注册表
//     （KnownSource / SpecOf / Canonical），属运行时状态，本批不迁；
//     CachedToken 依赖真实网络与时间，同样不迁。

// PortNativeText 包装 NativeText（valueJSON 为任意 JSON 值）。
func PortNativeText(valueJSON string) string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return ""
	}
	return NativeText(value)
}

// PortFirstNonEmpty 包装 FirstNonEmpty。
func PortFirstNonEmpty(values []string) string { return FirstNonEmpty(values...) }

// PortTruncate 包装 Truncate。
func PortTruncate(s string, n int) string { return Truncate(s, n) }

// PortRedactErrorString 包装 RedactErrorString。
func PortRedactErrorString(s string) string { return RedactErrorString(s) }

// PortFindString 包装 FindString（nodeJSON 为 JSON 对象）。
func PortFindString(nodeJSON string, keys []string) string {
	var node map[string]any
	if err := json.Unmarshal([]byte(nodeJSON), &node); err != nil {
		return ""
	}
	return FindString(node, keys...)
}

// PortFindInt 包装 FindInt（nodeJSON 为 JSON 对象）。
func PortFindInt(nodeJSON string, keys []string) int {
	var node map[string]any
	if err := json.Unmarshal([]byte(nodeJSON), &node); err != nil {
		return 0
	}
	return FindInt(node, keys...)
}

// PortParseNumber 包装 ParseNumber。
func PortParseNumber(value string) (int, error) { return ParseNumber(value) }

// PortFindMap 包装 FindMap（nodeJSON 为 JSON 对象，结果回传 JSON）。
func PortFindMap(nodeJSON string, keys []string) string {
	var node map[string]any
	if err := json.Unmarshal([]byte(nodeJSON), &node); err != nil {
		return ""
	}
	found := FindMap(node, keys...)
	if found == nil {
		return ""
	}
	encoded, err := json.Marshal(found)
	if err != nil {
		return ""
	}
	return string(encoded)
}

// PortFindList 包装 FindList（nodeJSON 为 JSON 对象，结果回传 JSON）。
func PortFindList(nodeJSON string, keys []string) string {
	var node map[string]any
	if err := json.Unmarshal([]byte(nodeJSON), &node); err != nil {
		return ""
	}
	found := FindList(node, keys...)
	if found == nil {
		return ""
	}
	encoded, err := json.Marshal(found)
	if err != nil {
		return ""
	}
	return string(encoded)
}

// PortMapList 包装 MapList（valueJSON 为任意 JSON 值，结果回传 JSON）。
func PortMapList(valueJSON string) string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return ""
	}
	rows := MapList(value)
	if rows == nil {
		return ""
	}
	encoded, err := json.Marshal(rows)
	if err != nil {
		return ""
	}
	return string(encoded)
}

// PortStringList 包装 StringList（valueJSON 为任意 JSON 值）。
func PortStringList(valueJSON string) []string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return nil
	}
	return StringList(value)
}

// PortCoverAddress 包装 CoverAddress（valueJSON 为任意 JSON 值）。
func PortCoverAddress(valueJSON string, pageURL string) string {
	var value any
	if err := json.Unmarshal([]byte(valueJSON), &value); err != nil {
		return ""
	}
	return CoverAddress(value, pageURL)
}

// PortCover 包装 Cover（nodeJSON 为 JSON 对象）。
func PortCover(base string, nodeJSON string, keys []string) string {
	var node map[string]any
	if err := json.Unmarshal([]byte(nodeJSON), &node); err != nil {
		return ""
	}
	return Cover(base, node, keys...)
}

// PortReleaseStatus 包装 ReleaseStatus。
func PortReleaseStatus(raw string, total, current int) string {
	return ReleaseStatus(raw, total, current)
}

// PortPlainText 包装 PlainText。
func PortPlainText(raw string) string { return PlainText(raw) }

// PortDramaID 包装 DramaID。
func PortDramaID(source, sourceID string) string { return DramaID(source, sourceID) }

// PortChapterID 包装 ChapterID。
func PortChapterID(source, sourceID, chapterKey string) string {
	return ChapterID(source, sourceID, chapterKey)
}

// PortFindBool 包装 FindBool（nodeJSON 为 JSON 对象）。
func PortFindBool(nodeJSON string, keys []string) bool {
	var node map[string]any
	if err := json.Unmarshal([]byte(nodeJSON), &node); err != nil {
		return false
	}
	return FindBool(node, keys...)
}

// PortMD5 包装 MD5。
func PortMD5(value string) string { return MD5(value) }

// PortViewsText 包装 ViewsText。
func PortViewsText(count int) string { return ViewsText(count) }

// PortIsNumericID 包装 IsNumericID。
func PortIsNumericID(value string) bool { return IsNumericID(value) }

// PortLooksLikeMedia 包装 LooksLikeMedia。
func PortLooksLikeMedia(address string) bool { return LooksLikeMedia(address) }

// PortHTTPMediaURL 包装 HTTPMediaURL。
func PortHTTPMediaURL(raw string) bool { return HTTPMediaURL(raw) }
