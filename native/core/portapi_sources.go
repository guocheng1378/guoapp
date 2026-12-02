package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖 app_sources.go 站源任务状态机的纯函数集群：记录恢复修复、状态组装、
// 启动校验闸门、任务收尾分类、补齐资料选择、分页推进。
// 引擎互斥锁、goroutine 调度、磁盘读写与 catalogStates 副作用按范围跳过；
// 时间一律由包装层显式注入（now/retryAt/backoffUntil，RFC3339 字符串，
// 空串表示 Go time.Time 零值）。
// 全部录制包装已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；
// 包装层 Go 驱动实现随切换删除（app_sources.go 生产实现有状态，保留 Go）。
// sourcesParseTime 仍被 portapi_misc_small3.go 的 PortSourcesParseTime
// 包装使用，保留。

import (
	"time"

	rustSources "rust-anything.local/portapi_sources_rs"
)

// sourcesParseTime 解析包装层注入的 RFC3339 时间，空串按零值。
func sourcesParseTime(raw string) time.Time {
	if raw == "" {
		return time.Time{}
	}
	parsed, err := time.Parse(time.RFC3339Nano, raw)
	if err != nil {
		return time.Time{}
	}
	return parsed
}

// PortSourceRecordRestore 是 loadSourceRecords 的逐记录修复包装：
// 仅保留黄豆果/短剧族站源的记录；Running 与 NeedsSave 的恢复口径与原函数
// 一致（catalogStates 的 UpdatedAt 重置是引擎状态，按范围跳过）。
// 解码失败返回 "ERR:"+msg（原函数静默忽略，属包装新增路径）。
// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortSourceRecordRestore(recordsJSON string) string {
	// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSources.PortSourceRecordRestore(recordsJSON)
}

// PortSourceStatus 是 sourceStatusLocked 的录制包装：catalogs 计数与
// VIP 未知标记平铺入参（vipFlags 仅黄豆源消费，逐条 drama.VIP == nil）。
// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortSourceStatus(source, recordJSON, stateJSON, vipFlagsJSON, warning string, count int) string {
	// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSources.PortSourceStatus(source, recordJSON, stateJSON, vipFlagsJSON, warning, count)
}

// PortSourceStartGate 是 startSourceTask 的校验前缀录制包装：
// 站源可用性、操作白名单、VIP 资料限制、剧集条目校验与重试冷却闸门。
// 任务已运行与记录重置是引擎状态，按范围跳过。返回 "OK" 表示放行，
// 否则 "ERR:"+文案（与原函数返回的 error 一致）。
// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortSourceStartGate(source, operation, dramaID, dramaSource, retryAtJSON, nowJSON string) string {
	// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSources.PortSourceStartGate(source, operation, dramaID, dramaSource, retryAtJSON, nowJSON)
}

// PortSourceTaskFinish 是 runSourceTask 收尾 defer 的录制包装：
// kind 选择预置错误类型（persistence 系用 errMsg 作 label），按原函数的
// errors.Is/As 顺序落 Stage/Error/NeedsSave/RetryAt；persistenceNeedsSave
// 对应原 engine.catalogSaveError != nil；backoffUntil 注入退避到期时间。
// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortSourceTaskFinish(recordJSON, kind, errMsg, nowJSON, backoffUntilJSON string, persistenceNeedsSave bool) string {
	// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSources.PortSourceTaskFinish(recordJSON, kind, errMsg, nowJSON, backoffUntilJSON, persistenceNeedsSave)
}

// PortSourcePendingMetadata 是 updateSource 补齐资料选择循环的录制包装：
// 环形扫描从游标后一位开始、封顶 8 条；checked/retryAt 平铺入参，
// now 显式注入。pending 为 nil 时输出 "null"。
// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortSourcePendingMetadata(itemsJSON, cursor, checkedJSON, retryAtJSON, operation, source, nowJSON string) string {
	// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSources.PortSourcePendingMetadata(itemsJSON, cursor, checkedJSON, retryAtJSON, operation, source, nowJSON)
}

// PortSourceNextPage 是 loadMoreSourceCatalogPages 单步推进的录制包装：
// 无更多返回 "null"；空目录回退第 1 页；越过接口上限报错（文案与原函数
// 一致）；否则返回下一页页码十进制字面量。
// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortSourceNextPage(page int, hasMore bool, itemCount int) string {
	// 已切 Rust（portapi-sources-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSources.PortSourceNextPage(page, hasMore, itemCount)
}
