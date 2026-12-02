package core

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 与被迁逻辑同包（package core），仅薄封装 Port* 导出。
//
// provider_drpy.go 的纯函数仅 AES 加解密集群（drpyAESCBC/drpyAESECB/drpyPad/
// drpyUnpad）与 aesCall 的参数处理路径；其余全是 goja 运行时方法（依赖
// Downloader/锁/上下文），按范围跳过。aesCall 的参数解析（base64 解码、
// mode/padding 默认值）随导出包装逐字转写，AES 核心走真实逻辑。

import "encoding/base64"

// PortDrpyAESCBC 对应 drpyAESCBC(block, iv, data, encrypt, padding)；block
// 密钥经 base64 传入（16/24/32 字节），输出 base64（nil 结果输出 "null"），
// 错误返回空串（与 aesCall 的空值兜底一致，错误细节经 error 字段透出）。
func PortDrpyAESCBC(keyB64, ivB64, dataB64 string, encrypt bool, padding string) string {
	result, err := portDrpyAESRun(keyB64, ivB64, dataB64, encrypt, padding, false)
	if err != nil {
		return "ERR:" + err.Error()
	}
	if result == nil {
		return "null"
	}
	return base64.StdEncoding.EncodeToString(result)
}

// PortDrpyAESECB 对应 drpyAESECB(block, data, encrypt, padding)；iv 仅用于
// 接口对齐（ECB 不用 IV），传空即可。
func PortDrpyAESECB(keyB64, ivB64, dataB64 string, encrypt bool, padding string) string {
	result, err := portDrpyAESRun(keyB64, ivB64, dataB64, encrypt, padding, true)
	if err != nil {
		return "ERR:" + err.Error()
	}
	if result == nil {
		return "null"
	}
	return base64.StdEncoding.EncodeToString(result)
}
