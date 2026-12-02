package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖 app_config_source.go 配置源覆盖集群（44 行 Go）。
// setAppConfigSourceURL/appConfigSourceURL 是进程级全局状态（sync.RWMutex
// 保护），录制按「set 后读回」的状态机语义展开：包装提供 set+get 复合探针，
// Rust 侧用同序状态机对齐。nativeHomeCalendar/nativeHomeFeed/nativeHomeSection
// 依赖模块能力注册表与网络，按范围跳过；dongpiandiHomeExpiryUnix 恒 0 一并导出。

import "encoding/json"

// PortSetAppConfigSourceURL 是 setAppConfigSourceURL 的录制包装：
// 入参 JSON {"set": "...", "get": true}——先 set 再 get，返回读回值；
// 仅 get（set 缺省）时只读。全局状态在录制进程内跨用例保留（Go map 语义），
// Rust 侧用静态状态机对齐（录制驱动按用例顺序回放，状态序列一致）。
func PortSetAppConfigSourceURL(opJSON string) string {
	var op struct {
		Set string `json:"set"`
		Get bool   `json:"get"`
	}
	if err := json.Unmarshal([]byte(opJSON), &op); err != nil {
		return "ERR:json"
	}
	if op.Set != "" || op.Get {
		// set 字段存在才调用（空串也是合法 set 值 = 清空）
		if _, hasSet := jsonOpHasSet(opJSON); hasSet {
			setAppConfigSourceURL(op.Set)
		}
	}
	if !op.Get {
		return "OK"
	}
	return appConfigSourceURL()
}

// jsonOpHasSet 判断操作 JSON 是否含 "set" 键（区分「未传」与「传空串」）。
func jsonOpHasSet(opJSON string) (bool, bool) {
	var raw map[string]json.RawMessage
	if err := json.Unmarshal([]byte(opJSON), &raw); err != nil {
		return false, false
	}
	val, ok := raw["set"]
	if !ok {
		return false, false
	}
	var s string
	if err := json.Unmarshal(val, &s); err != nil {
		return false, false
	}
	return true, s == ""
}

// PortDongpiandiHomeExpiryUnix 是 dongpiandiHomeExpiryUnix 的录制包装（恒 0）。
func PortDongpiandiHomeExpiryUnix() int64 {
	return dongpiandiHomeExpiryUnix()
}
