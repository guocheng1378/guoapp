package core

import (
	rustRankings "rust-anything.local/portapi_rankings_hongguo_rs"
	rustHongguo "rust-anything.local/portapi_hongguo_rs"
	"encoding/json"
	"regexp"
	"strings"
)

// 通用 JSON 辅助：路由数据解析与嵌套取值。原实现随站源兜底删除，
// 榜单/元数据/弹幕等核心运行时仍依赖，这里保留为共享辅助。

func nestedMap(v any, keys ...string) map[string]any {
	// 已切 Rust（portapi-hongguo-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	if keys == nil {
		keys = []string{}
	}
	vJSON, err := json.Marshal(v)
	if err != nil {
		return nil
	}
	keysJSON, err := json.Marshal(keys)
	if err != nil {
		return nil
	}
	out := rustHongguo.PortNestedMap(string(vJSON), string(keysJSON))
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil
	}
	var result map[string]any
	if err := json.Unmarshal([]byte(out), &result); err != nil {
		return nil
	}
	return result
}

func routerLoaderMap(data map[string]any, names ...string) map[string]any {
	loader, _ := data["loaderData"].(map[string]any)
	for _, name := range names {
		if page, _ := loader[name].(map[string]any); len(page) > 0 {
			return page
		}
	}
	for key, value := range loader {
		for _, name := range names {
			if strings.TrimSuffix(name, "$") != "" && strings.HasPrefix(key, strings.TrimSuffix(name, "$")) {
				if page, _ := value.(map[string]any); len(page) > 0 {
					return page
				}
			}
		}
	}
	return nil
}

var reRouterData = regexp.MustCompile(`(?s)(?:window\.)?_ROUTER_DATA\s*=\s*`)

func parseRouterData(raw string) map[string]any {
	// 已切 Rust（portapi-rankings-hongguo-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustRankings.PortParseRouterData(raw)
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil
	}
	var data map[string]any
	dec := json.NewDecoder(strings.NewReader(out))
	dec.UseNumber()
	if err := dec.Decode(&data); err != nil {
		return nil
	}
	return data
}


func anyList(v any) []any {
	// 已切 Rust（portapi-hongguo-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	vJSON, err := json.Marshal(v)
	if err != nil {
		return nil
	}
	out := rustHongguo.PortAnyList(string(vJSON))
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil
	}
	var result []any
	if err := json.Unmarshal([]byte(out), &result); err != nil {
		return nil
	}
	return result
}
