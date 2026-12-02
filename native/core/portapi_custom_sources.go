package core

import (
	rustCustomSources "rust-anything.local/portapi_custom_sources_rs"
)

// 迁移导出包装（自定义站源校验集群）：custom_sources.go 的
// parseCustomSourceSpec / parseCustomSourceHeaders / sanitizeCustomSourceName /
// normalizeCustomSourceBase / applyCustomSources 的校验与差量计算。
// 不迁：provider.Register/UnregisterCustom 注册副作用（差量以 unregister
// 列表交回调用方执行）；goja.Compile 脚本语法校验（JS 引擎独立评估项，
// 桥接层校验后经 scriptValid 注入结果，Rust 侧不解析 JS）。
// 录制包装，已随仓库入库。
//
// 桥接口径（Rust 侧录制实现，行为以迁移期对拍用例为准）：
//   - raw/list 以 JSON 文本传入。解码失败属生产不可达路径（调用方已解码），
//     统一按「非 map / 非 []any」语义输出：spec → {"ok":false}、headers →
//     {"ok":false,"headers":null}、apply → ERR:自定义源列表解码失败。
//   - builtinIDs 为内置源 ID 的 JSON 数组，替代 SpecOf 注册表查询做防御性
//     复检（生产中内置源均非 custom- 前缀，命中即拒绝）。
//   - scriptValid：spec 单条为 "true"/"false" 字符串（精确比较）；apply 为
//     与 list 等长的 JSON 布尔数组（越界按 false），承载 goja.Compile 结果。
//   - parseCustomSourceHeaders 的 map 遍历无序，归一化同键冲突时「排序末位
//     胜出」，与生产随机序同为合法行为，桥接取确定序保证 diff/fuzz 可复现。

// PortSanitizeCustomSourceName 包装 sanitizeCustomSourceName。
func PortSanitizeCustomSourceName(text string) string {
	return sanitizeCustomSourceName(text)
}

// PortNormalizeCustomSourceBase 包装 normalizeCustomSourceBase。
func PortNormalizeCustomSourceBase(raw string) string {
	return normalizeCustomSourceBase(raw)
}

// PortParseCustomSourceHeaders 包装 parseCustomSourceHeaders（JSON 文本入参）。
// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortParseCustomSourceHeaders(raw string) string {
	// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCustomSources.PortParseCustomSourceHeaders(raw)
}

// PortParseCustomSourceSpec 包装 portParseCustomSourceSpec（JSON 文本入参）。
// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortParseCustomSourceSpec(raw string, builtinIDs string, scriptValid string) string {
	// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCustomSources.PortParseCustomSourceSpec(raw, builtinIDs, scriptValid)
}

// PortApplyCustomSources 包装 applyCustomSources 的校验与差量计算：
// 返回生效 ID 列表（保持输入顺序）与需注销的已注册 ID（保持注册序）。
// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortApplyCustomSources(list string, registeredIDs string, builtinIDs string, scriptValid string) string {
	// 已切 Rust（portapi-custom-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCustomSources.PortApplyCustomSources(list, registeredIDs, builtinIDs, scriptValid)
}
