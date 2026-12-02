package core

// 在线激活 → 模块门禁凭证（2026-11-24）。
//
// 服务端（飞牛 guoapp-api）对受限类（黄果/成人）模块默认返回 403/引导模块，
// 带有效 X-Gate-Key 才下发真实模块。token 由 Dart 在在线激活成功后经
// action=module.gateToken 注入本包，模块下载时统一带上。
//
// 模块文件解密（GCM1）由 js_module_crypt.go 的 moduleDecrypt 负责，与激活无关。

import (
	"strings"
	"sync/atomic"
)

var jsModuleGateToken atomic.Value // string

func setJSModuleGateToken(token string) {
	jsModuleGateToken.Store(strings.TrimSpace(token))
}

func currentJSModuleGateToken() string {
	if v := jsModuleGateToken.Load(); v != nil {
		if s, ok := v.(string); ok {
			return s
		}
	}
	return ""
}

// 设备派生密钥（2026-11-28，模块按设备加密）：
//
// 服务端在在线激活响应里下发 enc_key = HMAC(master, device)（base64），
// master 只在服务端，客户端不持有也不参与计算。此后带 token 的模块请求，
// 服务端用该设备密钥加密模块文件——密文离开本机即无法在别处解开，
// 「拉走全库密文」失去批量价值。
//
// 与 gateToken 成对管理：Dart 侧同时注入/清除；解密侧只在 token 在场时
// 启用设备密钥（见 js_module_crypt.go 的 moduleDecryptForRequest），
// token 被吊销清空后设备密钥自动失效，不留旁路。
var jsModuleDeviceKey atomic.Value // []byte

// setJSModuleDeviceKey 注入设备派生密钥；入参为 base64 解码后的 32 字节。
// 长度不符或空输入 = 清除（防呆：坏数据不留半截状态）。
func setJSModuleDeviceKey(key []byte) {
	if len(key) != 32 {
		jsModuleDeviceKey.Store([]byte(nil))
		return
	}
	jsModuleDeviceKey.Store(append([]byte(nil), key...))
}

func currentJSModuleDeviceKey() []byte {
	if v := jsModuleDeviceKey.Load(); v != nil {
		if b, ok := v.([]byte); ok && len(b) == 32 {
			return b
		}
	}
	return nil
}

// 设备凭证（2026-11-28，对齐新版服务端模块鉴权协议）：
//
// 激活响应签发 device_token（64 位 hex，同设备幂等恒定）。模块请求带
// X-Device-Token + X-Device-Id 两个头，服务端按 device 回查账本状态放行；
// 与旧 X-Gate-Key（受限类门禁，token 字段兼容保留）并行不互斥。
// 解密侧只在 device_token 在场时启用设备派生密钥（见 moduleDecryptForRequest）。
var jsModuleDeviceToken atomic.Value // string
var jsModuleDeviceID   atomic.Value // string

// setJSModuleDeviceToken 注入设备凭证与设备码；任一为空 = 整对清除
// （鉴权头必须成对出现，不留单边状态）。
func setJSModuleDeviceToken(token, deviceID string) {
	token = strings.TrimSpace(token)
	deviceID = strings.TrimSpace(deviceID)
	if token == "" || deviceID == "" {
		jsModuleDeviceToken.Store("")
		jsModuleDeviceID.Store("")
		return
	}
	jsModuleDeviceToken.Store(token)
	jsModuleDeviceID.Store(deviceID)
}

func currentJSModuleDeviceToken() string {
	if v := jsModuleDeviceToken.Load(); v != nil {
		if s, ok := v.(string); ok {
			return s
		}
	}
	return ""
}

func currentJSModuleDeviceID() string {
	if v := jsModuleDeviceID.Load(); v != nil {
		if s, ok := v.(string); ok {
			return s
		}
	}
	return ""
}
