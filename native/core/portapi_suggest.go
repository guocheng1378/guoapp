package core

// 迁移试点导出包装：把 app_suggestions.go 的纯函数 nativeParseSuggestions
// 包成导出形式供 rust-anything 识别。录制包装，已随仓库入库。

// PortNativeParseSuggestions 包装 nativeParseSuggestions。
func PortNativeParseSuggestions(body []byte) ([]string, error) {
	return nativeParseSuggestions(body)
}
