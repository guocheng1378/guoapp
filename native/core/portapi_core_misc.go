package core

// 迁移导出包装（核心小函数合并单元）：media_playlist.go / router_data.go /
// recommendation_query.go / web_media_ua.go 的纯函数包成导出形式供
// rust-anything 识别。随 Go 兜底删除落定，包装层与 crate 一并本地入库
// （第 64 单元口径）。

import (
	"encoding/json"
	"sort"
	"strings"
)

// marshalJSONText 是包装层统一的 marshal 出口：失败按 "ERR:" 前缀返回。
func marshalJSONText(v any) string {
	body, err := json.Marshal(v)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(body)
}

// PortM3u8Duration 包装 m3u8Duration：返回总时长（time.Duration 底层 int64 纳秒）。
func PortM3u8Duration(raw string) int64 {
	return int64(m3u8Duration(raw))
}

// PortNestedMap 包装 nestedMap：v 与 keys 以 JSON 文本传入（标准解码，数字 float64）。
func PortNestedMap(v, keys string) string {
	var decoded any
	if err := json.Unmarshal([]byte(v), &decoded); err != nil {
		return "ERR:" + err.Error()
	}
	var keySlice []string
	if err := json.Unmarshal([]byte(keys), &keySlice); err != nil {
		return "ERR:" + err.Error()
	}
	result := nestedMap(decoded, keySlice...)
	if result == nil {
		return "null"
	}
	return marshalJSONText(result)
}

// PortRouterLoaderMap 包装 routerLoaderMap：data 与 names 以 JSON 文本传入。
// 真实实现的前缀回退遍历 map（Go 顺序随机），包装层按排序键取确定性口径，
// Rust 侧同序对齐；精确命中循环保持 names 顺序不变。
func PortRouterLoaderMap(data, names string) string {
	var decoded map[string]any
	if err := json.Unmarshal([]byte(data), &decoded); err != nil {
		return "ERR:" + err.Error()
	}
	var nameSlice []string
	if err := json.Unmarshal([]byte(names), &nameSlice); err != nil {
		return "ERR:" + err.Error()
	}
	loader, _ := decoded["loaderData"].(map[string]any)
	for _, name := range nameSlice {
		if page, _ := loader[name].(map[string]any); len(page) > 0 {
			return marshalJSONText(page)
		}
	}
	keys := make([]string, 0, len(loader))
	for key := range loader {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	for _, key := range keys {
		value := loader[key]
		for _, name := range nameSlice {
			if trimmed := strings.TrimSuffix(name, "$"); trimmed != "" && strings.HasPrefix(key, trimmed) {
				if page, _ := value.(map[string]any); len(page) > 0 {
					return marshalJSONText(page)
				}
			}
		}
	}
	return "null"
}

// PortParseRouterData 包装 parseRouterData：解码用 UseNumber（数字保持字面量），
// 输出重新 marshal（map 键排序、数字字面量直出）。
func PortParseRouterData(raw string) string {
	data := parseRouterData(raw)
	if data == nil {
		return "null"
	}
	return marshalJSONText(data)
}

// PortAnyList 包装 anyList：v 以 JSON 文本传入（标准解码）。
func PortAnyList(v string) string {
	var decoded any
	if err := json.Unmarshal([]byte(v), &decoded); err != nil {
		return "ERR:" + err.Error()
	}
	out := anyList(decoded)
	if out == nil {
		return "null"
	}
	return marshalJSONText(out)
}

// PortRecommendationValidate 包装 recommendationQuery.validate。
func PortRecommendationValidate(genre string) string {
	query := recommendationQuery{Genre: genre}
	if err := query.validate(); err != nil {
		return "ERR:" + err.Error()
	}
	return "OK"
}

// PortWebMediaUserAgent 包装 webMediaUserAgent：恒返回核心层默认 UA 兜底。
func PortWebMediaUserAgent(address string) string {
	return webMediaUserAgent(address)
}
