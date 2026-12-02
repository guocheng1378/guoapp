package core

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 与被迁逻辑同包（package core），仅薄封装 Port* 导出。

import "encoding/json"

// PortDrpyPDFH 对应 drpyPDFH(pageHTML, rule) string。
func PortDrpyPDFH(pageHTML, rule string) string { return drpyPDFH(pageHTML, rule) }

// PortDrpyPDFA 对应 drpyPDFA(pageHTML, rule) []string；桥接不支持切片返回，
// 用 JSON 字符串出参（nil 切片序列化为 "null"，与生产 json.Marshal 口径一致）。
func PortDrpyPDFA(pageHTML, rule string) string {
	out := drpyPDFA(pageHTML, rule)
	body, err := json.Marshal(out)
	if err != nil {
		return "null"
	}
	return string(body)
}
