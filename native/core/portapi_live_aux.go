package core

import (
	"encoding/json"
)

// 直播清单辅助纯函数集群（app_live.go）迁移导出包装：
// liveTextHasAny / findLiveListDef / sanitizeLiveHeaders /
// liveSchemeValid / liveValidURL / firstLiveString / liveJSONURLs / liveGroupsFromLists。
// liveHeaderCacheSuffix 已随 liveepg 单元迁移（portapi_liveepg.go）。
// liveChannel 解码与序列化复用 portapi_live_parse.go 的桥接口径。

// PortLiveTextHasAny 包装 liveTextHasAny（子串命中任一词），词表 JSON 串入参。
func PortLiveTextHasAny(text string, wordsJSON string) string {
	var words []string
	if err := json.Unmarshal([]byte(wordsJSON), &words); err != nil {
		return "ERR:" + err.Error()
	}
	if liveTextHasAny(text, words) {
		return "true"
	}
	return "false"
}

// liveListDefOut 是 findLiveListDef 的桥接出参布局：liveListDef 的 Candidates
// 带 json:"-" 不参与 Go marshal，桥接层改用自定义结构透出候选地址。
type liveListDefOut struct {
	ID         string   `json:"id"`
	Name       string   `json:"name"`
	Candidates []string `json:"candidates"`
}

// PortFindLiveListDef 包装 findLiveListDef（内置列表定义查找）。
func PortFindLiveListDef(id string) string {
	def, ok := findLiveListDef(id)
	if !ok {
		return "null"
	}
	out, err := json.Marshal(liveListDefOut{ID: def.ID, Name: def.Name, Candidates: def.Candidates})
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortSanitizeLiveHeaders 包装 sanitizeLiveHeaders（请求头净化），map JSON 串入参出参。
func PortSanitizeLiveHeaders(headersJSON string) string {
	var headers map[string]string
	if err := json.Unmarshal([]byte(headersJSON), &headers); err != nil {
		return "ERR:" + err.Error()
	}
	out := sanitizeLiveHeaders(headers)
	if out == nil {
		return "null"
	}
	data, err := json.Marshal(out)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}

// PortLiveSchemeValid 包装 liveSchemeValid（协议白名单判定）。
func PortLiveSchemeValid(raw string) bool {
	return liveSchemeValid(raw)
}

// PortLiveValidURL 包装 liveValidURL（直播线路 URL 校验）。
func PortLiveValidURL(raw string) bool {
	return liveValidURL(raw)
}

// PortFirstLiveString 包装 firstLiveString（按键序取首个非空字符串），键表 JSON 串入参。
func PortFirstLiveString(entryJSON string, keysJSON string) string {
	var entry map[string]any
	if err := json.Unmarshal([]byte(entryJSON), &entry); err != nil {
		return "ERR:" + err.Error()
	}
	var keys []string
	if err := json.Unmarshal([]byte(keysJSON), &keys); err != nil {
		return "ERR:" + err.Error()
	}
	return firstLiveString(entry, keys...)
}

// PortLiveJSONURLs 包装 liveJSONURLs（JSON 订阅线路提取），any JSON 串入参。
func PortLiveJSONURLs(rawJSON string) string {
	var raw any
	if err := json.Unmarshal([]byte(rawJSON), &raw); err != nil {
		return "ERR:" + err.Error()
	}
	urls := liveJSONURLs(raw)
	data, err := json.Marshal(urls)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}

// liveGroupsOut 是 liveGroupsFromLists 的桥接出参布局：多返回值打包为单对象。
type liveGroupsOut struct {
	Groups []liveGroup `json:"groups"`
	Total  int         `json:"total"`
}

// PortLiveGroupsFromLists 包装 liveGroupsFromLists（多列表合并分组），[][]liveChannel JSON 串入参。
func PortLiveGroupsFromLists(listsJSON string) string {
	var lists [][]liveChannel
	if err := json.Unmarshal([]byte(listsJSON), &lists); err != nil {
		return "ERR:" + err.Error()
	}
	groups, total := liveGroupsFromLists(lists...)
	out, err := json.Marshal(liveGroupsOut{Groups: groups, Total: total})
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}
