package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 网络限流纯函数集群：catalogResponseBlockReason / requestBackoff.Error /
// isolatedBackoff / rateLimitBackoffShared / observeBlock 的退避时长计算与
// 连续失败计数状态机 / observe 与 observeMedia 的记录门槛 / 并发数钳制。
// 依赖真实网络、goroutine 时序与 channel 的 acquire / doPreparedCatalogRequest
// 不在迁移范围（见单元档案跳过项）。
// 全部录制包装已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；
// 包装层 Go 驱动实现随切换删除（network_limiter.go 生产实现有状态，保留 Go）。

import (
	rustNetlimit "rust-anything.local/portapi_netlimit_rs"
)

// PortCatalogResponseBlockReason 是 catalogResponseBlockReason 的录制包装：
// body 走 base64（StdEncoding），解码失败按空 body 处理。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortCatalogResponseBlockReason(cfMitigated string, bodyB64 string) string {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortCatalogResponseBlockReason(cfMitigated, bodyB64)
}

// PortRequestBackoffError 是 requestBackoff.Error 的录制包装：until 以
// 「距当前的秒数」（浮点）传入，避免绝对时间进入录制结果；探针取值须
// 避开小数部分落在 (0.001, 0.002) 区间（真实流逝的微秒级误差会翻转
// int(x+0.999) 截断）。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortRequestBackoffError(host string, status int, reason string, seconds float64) string {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortRequestBackoffError(host, status, reason, seconds)
}

// PortIsolatedBackoff 是 isolatedBackoff 的录制包装：两个 context 布尔值
// 显式传入。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortIsolatedBackoff(backgroundBackoff bool, backgroundCatalog bool) bool {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortIsolatedBackoff(backgroundBackoff, backgroundCatalog)
}

// PortRateLimitBackoffShared 是 rateLimitBackoffShared 的录制包装。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortRateLimitBackoffShared(backgroundBackoff bool, backgroundCatalog bool) bool {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortRateLimitBackoffShared(backgroundBackoff, backgroundCatalog)
}

// PortObserveBlockDelay 复刻 observeBlock 的退避时长计算。原逻辑内联在
// observeBlock 中且依赖 time.Now()，此处以 nowMS 注入时钟使其可确定性录制，
// 逐行对应 network_limiter.go 的 Retry-After 解析与 30 分钟钳制。返回纳秒。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortObserveBlockDelay(retryAfter string, nowMS int64) int64 {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortObserveBlockDelay(retryAfter, nowMS)
}

// PortObserveBlockSequence 驱动真实 observeBlock 回放观察序列，返回每次
// 观察后的确定性状态。覆盖：429/挑战立即冻结、403 连续三次计数、车道
// 隔离（前台表 vs 后台表）、429 共享判定。注意：2 分钟计数窗口的过期
// 分支依赖真实时钟间隔，回放中相邻观察间隔为微秒级，无法触发（见档案）。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortObserveBlockSequence(obsJSON string) string {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortObserveBlockSequence(obsJSON)
}

// PortObserveGate 驱动真实 observe / observeMedia，返回是否记录了任何
// 状态（连续失败计数或退避）。覆盖：探针跳过、状态码门槛、媒体 403
// 非挑战豁免。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortObserveGate(statusCode int, cfMitigated string, probeSkip bool, media bool) bool {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortObserveGate(statusCode, cfMitigated, probeSkip, media)
}

// PortLimiterConcurrencyClamp 是 newRequestLimiter 并发数钳制的录制包装。
// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortLimiterConcurrencyClamp(concurrency int) int {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortLimiterConcurrencyClamp(concurrency)
}
