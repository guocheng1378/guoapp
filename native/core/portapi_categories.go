package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖 app_categories.go 纯函数集群：normalizeNativeSort / nativeCatalogKey /
// validNativeCategory / filterDuanjuCategories。
// 录制进程无 JS 模块注册，moduleDeclaresCapability 恒 false（与 Rust 侧一致）。

import (
	"encoding/json"

	rustCategories "rust-anything.local/portapi_categories_rs"
)

// PortNormalizeNativeSort 是 normalizeNativeSort 的录制包装。
func PortNormalizeNativeSort(sortArg string) string {
	return normalizeNativeSort(sortArg)
}

// PortNativeCatalogKey 是 nativeCatalogKey 的录制包装。
func PortNativeCatalogKey(source, category, sortArg string) string {
	return nativeCatalogKey(source, category, sortArg)
}

// PortValidNativeCategory 是 validNativeCategory 的录制包装。
// 已切 Rust（portapi-categories-rs）：行为以迁移期对拍用例为准；包装层 Go
// 驱动实现随切换删除（validNativeCategory 生产实现依赖模块注册运行时状态，
// 保留 Go，录制口径 moduleDeclaresCapability 恒 false 与 Rust 侧一致）。
func PortValidNativeCategory(source, category string) bool {
	// 已切 Rust（portapi-categories-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCategories.PortValidNativeCategory(source, category)
}

// PortFilterDuanjuCategories 是 filterDuanjuCategories 的录制包装：
// 分类列表以 JSON 串入参出参（桥接不支持 slice 直传，先例见 helpers 单元）。
func PortFilterDuanjuCategories(categoriesJSON string) string {
	var categories []nativeCategory
	if err := json.Unmarshal([]byte(categoriesJSON), &categories); err != nil {
		return "ERR:" + err.Error()
	}
	filtered := filterDuanjuCategories(categories)
	out, err := json.Marshal(filtered)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}
