package core

import (
	"encoding/base64"
	"encoding/json"
	"errors"

	"duanjuapp/native/provider"
)

// 杂项小函数合并单元（第四批）：js_module.go 的模块 base64/AES 主机原语与
// fetchText 地址改写、provider/helpers.go 的 CSV/SourceFromDramaID/SourceName/
// FriendlyError、app_runtime.go 的解析缓存键。均为纯函数；gzip 主机原语依赖
// DEFLATE 编解码，随 JS 运行时层单独评估。

// PortDecodeModuleBase64 包装 decodeModuleBase64：模块侧 base64 宽容解码
//（-_ 归一、补齐 padding），出参 base64.StdEncoding；解码失败报 "ERR:" + 文案。
func PortDecodeModuleBase64(text string) string {
	data, err := decodeModuleBase64(text)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return base64.StdEncoding.EncodeToString(data)
}

// PortJsAESCBCEncrypt 包装 jsAESCBCEncrypt：入参/出参均为 base64.StdEncoding；
// 密钥长度非法或 IV 非 16 字节返回 null。
func PortJsAESCBCEncrypt(keyB64, ivB64, dataB64 string) string {
	key, err := base64.StdEncoding.DecodeString(keyB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	iv, err := base64.StdEncoding.DecodeString(ivB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	data, err := base64.StdEncoding.DecodeString(dataB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	out := jsAESCBCEncrypt(key, iv, data)
	if out == nil {
		return "null"
	}
	return base64.StdEncoding.EncodeToString(out)
}

// PortJsAESCBCDecrypt 包装 jsAESCBCDecrypt：入参/出参均为 base64.StdEncoding；
// 密钥长度非法、IV 非 16 字节或数据长度非块对齐返回 null。
func PortJsAESCBCDecrypt(keyB64, ivB64, dataB64 string) string {
	key, err := base64.StdEncoding.DecodeString(keyB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	iv, err := base64.StdEncoding.DecodeString(ivB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	data, err := base64.StdEncoding.DecodeString(dataB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	out := jsAESCBCDecrypt(key, iv, data)
	if out == nil {
		return "null"
	}
	return base64.StdEncoding.EncodeToString(out)
}

// PortRewriteFetchTextURL 包装 rewriteFetchTextURL：出参 JSON [地址, 是否改写]。
func PortRewriteFetchTextURL(address, mirror string) string {
	rewritten, ok := rewriteFetchTextURL(address, mirror)
	out, err := json.Marshal([]any{rewritten, ok})
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortCSV 包装 provider.CSV。
func PortCSV(valuesJSON string) string {
	var values []string
	if err := json.Unmarshal([]byte(valuesJSON), &values); err != nil {
		return "ERR:" + err.Error()
	}
	return provider.CSV(values)
}

// PortSourceFromDramaID 包装 provider.SourceFromDramaID。
func PortSourceFromDramaID(id string) string {
	return provider.SourceFromDramaID(id)
}

// PortSourceName 包装 provider.SourceName：规格表命中且名称非空返回名称，
// 否则返回 Canonical。
func PortSourceName(source string) string {
	return provider.SourceName(source)
}

// PortFriendlyError 包装 provider.FriendlyError：入参为 err.Error() 原文，
// 先脱敏再按关键词表翻译成中文文案。
func PortFriendlyError(errText string) string {
	return provider.FriendlyError(errors.New(errText))
}

// cacheKeyTaskView / cacheKeyInputView 已由第 45 单元 portapi_runtime_hosts.go
// 的 PortNativeResolveCacheKey 覆盖，本单元不重复导出。
