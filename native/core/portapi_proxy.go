package core

import (
	"encoding/json"

	rustProxy "rust-anything.local/portapi_proxy_rs"
)

// 迁移导出包装（代理设置与系统代理解析集群）：app_settings.go 的
// nativeResourceSettings.validate，以及 http.ProxyFromEnvironment
// （golang.org/x/net/http/httpproxy 语义移植）与 nativeSystemProxy.resolve
// 的桥接导出。
// 不迁：proxyRouter 状态机（锁与 30s 缓存）、engine 设置加载/落盘（文件 IO）、
// platformSystemProxy 平台探测、updateSystemProxy 的注册表副作用。
// 录制包装，已随仓库入库。
//
// 桥接口径（Rust 侧录制实现，行为以迁移期对拍用例为准）：
//   - settings/proxy/request/env/aux 以 JSON 文本传入；解码失败属生产不可达
//     路径（调用方已解码），统一输出固定文案：validate → ERR:设置解码失败、
//     resolve/fromEnv → ERR:系统代理解码失败 等。
//   - env 注入进程环境（HTTP_PROXY/HTTPS_PROXY/NO_PROXY/REQUEST_METHOD 的
//     FromEnvironment 口径）、aux 注入 idna 与静态地址解析结果（Rust 侧不
//     移植外部依赖，与 scriptValid 同口径），保证录制与 fuzz 可复现；生产
//     读真实环境。
//   - request 的 scheme/host 视为已解析的 URL 字段（生产中来自 url.Parse，
//     scheme 已小写），桥接不再归一化。

// PortResourceSettingsValidate 包装 nativeResourceSettings.validate（JSON 文本入参）。
func PortResourceSettingsValidate(settings string) string {
	var stored nativeResourceSettings
	if err := json.Unmarshal([]byte(settings), &stored); err != nil {
		return "ERR:设置解码失败"
	}
	if err := stored.validate(); err != nil {
		return "ERR:" + err.Error()
	}
	return "OK"
}

// PortProxyFromEnvironment 包装 http.ProxyFromEnvironment（env/aux 注入口径）。
// 已切 Rust（portapi-proxy-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortProxyFromEnvironment(requestJSON string, envJSON string, auxJSON string) string {
	// 已切 Rust（portapi-proxy-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustProxy.PortProxyFromEnvironment(requestJSON, envJSON, auxJSON)
}

// PortSystemProxyResolve 包装 nativeSystemProxy.resolve：排除列表与 PAC 分支
// 走原实现，环境变量分支走代理选择，静态地址解析结果由 aux 注入。
// 已切 Rust（portapi-proxy-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortSystemProxyResolve(proxyJSON string, requestJSON string, envJSON string, auxJSON string) string {
	// 已切 Rust（portapi-proxy-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustProxy.PortSystemProxyResolve(proxyJSON, requestJSON, envJSON, auxJSON)
}
