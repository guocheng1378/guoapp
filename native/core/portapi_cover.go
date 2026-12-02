package core

import (
	"encoding/base64"
	"encoding/json"
	"net/url"
)

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖封面纯函数集群：validNativeCoverURL / nativeDecodeCover /
// decodeBeaboxDataURLCover / nativeIsCoverImage / hongguoCoverAddress。
// 二进制入参/出参走 base64（StdEncoding）；解码失败为包装层约定，
// 返回固定 "ERR:illegal base64 data"（原函数直接收 []byte，无此路径）。

// PortValidNativeCoverURL 是 validNativeCoverURL 的录制包装：入参为 URL
// 字符串，解析失败按 nil 处理返回 false。
func PortValidNativeCoverURL(rawURL string) bool {
	parsed, err := url.Parse(rawURL)
	if err != nil {
		return validNativeCoverURL(nil)
	}
	return validNativeCoverURL(parsed)
}

// PortNativeDecodeCover 是 nativeDecodeCover 的录制包装。
func PortNativeDecodeCover(dataB64 string) string {
	data, err := base64.StdEncoding.DecodeString(dataB64)
	if err != nil {
		return "ERR:illegal base64 data"
	}
	return base64.StdEncoding.EncodeToString(nativeDecodeCover(data))
}

// PortDecodeBeaboxDataURLCover 是 decodeBeaboxDataURLCover 的录制包装：
// nil 返回空串。
func PortDecodeBeaboxDataURLCover(dataB64 string) string {
	data, err := base64.StdEncoding.DecodeString(dataB64)
	if err != nil {
		return "ERR:illegal base64 data"
	}
	decoded := decodeBeaboxDataURLCover(data)
	if decoded == nil {
		return ""
	}
	return base64.StdEncoding.EncodeToString(decoded)
}

// PortNativeIsCoverImage 是 nativeIsCoverImage 的录制包装。
func PortNativeIsCoverImage(dataB64 string) bool {
	data, err := base64.StdEncoding.DecodeString(dataB64)
	if err != nil {
		return false
	}
	return nativeIsCoverImage(data)
}

// PortHongguoCoverAddress 是 hongguoCoverAddress 的录制包装：入参 JSON
// 字符串数组。
func PortHongguoCoverAddress(valuesJSON string) string {
	var values []string
	if err := json.Unmarshal([]byte(valuesJSON), &values); err != nil {
		return "ERR:" + err.Error()
	}
	return hongguoCoverAddress(values...)
}
