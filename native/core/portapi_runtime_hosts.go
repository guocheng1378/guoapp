package core

import (
	"encoding/json"
)

// 迁移试点导出包装，录制包装，已随仓库入库。app_runtime.go 纯函数集群第三批：
// sanitizeProviderHosts（远程下发源域名覆盖表清洗）与
// nativeResolveCacheKey（解析缓存键）。

// PortSanitizeProviderHosts 包装 sanitizeProviderHosts，JSON 串入参出参；
// 失败时出参为 nil 的 marshal 结果（"null"）。解码错误以 "ERR:"+msg 普通
// 返回（非 Rust error）。
func PortSanitizeProviderHosts(tableJSON string) (string, bool) {
	var table map[string]any
	if err := json.Unmarshal([]byte(tableJSON), &table); err != nil {
		return "ERR:" + err.Error(), false
	}
	out, ok := sanitizeProviderHosts(table)
	data, err := json.Marshal(out)
	if err != nil {
		return "ERR:" + err.Error(), false
	}
	return string(data), ok
}

// PortNativeResolveCacheKey 包装 nativeResolveCacheKey，Task JSON 串入参；
// quality 从 nativeInput 平铺为独立参数（第 45 单元先例）。解码错误以
// "ERR:"+msg 普通返回。
func PortNativeResolveCacheKey(taskJSON string, quality int) string {
	var task Task
	if err := json.Unmarshal([]byte(taskJSON), &task); err != nil {
		return "ERR:" + err.Error()
	}
	return nativeResolveCacheKey(task, nativeInput{Quality: quality})
}
