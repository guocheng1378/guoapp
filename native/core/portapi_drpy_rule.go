package core

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 与被迁逻辑同包（package core），仅薄封装 Port* 导出。

import (
	"encoding/json"

	"github.com/dop251/goja"
)

// newGojaVM 创建一个仅用于 evalInt 求值的最小 goja 运行时（无宿主原语注入，
// fypage 算术求值不依赖注入的全局）。
func newGojaVM() *goja.Runtime { return goja.New() }

func PortDrpyIsRuleStyleScript(script string) bool { return drpyIsRuleStyleScript(script) }

func PortDrpyCleanText(text string) string { return drpyCleanText(text) }

func PortDrpyRegexGroup(pattern, value string) string { return drpyRegexGroup(pattern, value) }

// drpyRuleVodsToDramas 的入参 items 是 []any（map[string]any 元素），桥接不支持，
// 用 JSON 字符串入参、Go 侧解码后走真实逻辑（与生产 json.Unmarshal 口径一致）。
func PortDrpyRuleVodsToDramas(source, itemsJSON string) string {
	var items []any
	if err := json.Unmarshal([]byte(itemsJSON), &items); err != nil {
		items = nil
	}
	dramas := drpyRuleVodsToDramas(source, items)
	body, err := json.Marshal(dramas)
	if err != nil {
		return "null"
	}
	return string(body)
}

func PortDrpySplitDetailID(sourceID string) string {
	link, title, pic := drpySplitDetailID(sourceID)
	body, err := json.Marshal([]string{link, title, pic})
	if err != nil {
		return "null"
	}
	return string(body)
}

func PortDrpyIsDirectMedia(address string) bool { return drpyIsDirectMedia(address) }

func PortDrpySniffMedia(pageHTML string) string { return drpySniffMedia(pageHTML) }

// buildPageURL/expandPage 依赖 r.rule（只读）与 r.vm（goja evalInt）。
// expandPage 的算术分支走 goja 求值，无法纯函数化；这里只导出 buildPageURL
// 的无算术路径不可行——它内部调用 expandPage。改为整段导出并在包装内
// 注入一个仅含 vm 的最小运行时（goja 求值与网络无关，可安全实例化）。
func PortDrpyBuildPageURL(template, category string, page int) string {
	r := &drpyRuleRuntime{drpyRuntime: &drpyRuntime{vm: newGojaVM()}}
	return r.buildPageURL(template, category, page)
}

func PortDrpyExpandPage(address string, page int) string {
	r := &drpyRuleRuntime{drpyRuntime: &drpyRuntime{vm: newGojaVM()}}
	return r.expandPage(address, page)
}
