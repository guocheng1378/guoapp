package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖 app_lan.go 局域网地址纯函数集群。
// 范围说明：nativeLANRandom 输出非确定（crypto/rand），无法参与录制 diff，
// Rust 侧已实现但不导出；nativeLANCertificate/newNativeLANServer/nativeLAN
// 及服务器方法依赖 x509/tls/http，按范围跳过。

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net"
)

// PortLANPrivate 是 nativeLANPrivate 的录制包装。
func PortLANPrivate(host string) bool {
	return nativeLANPrivate(host)
}

// PortLANShareableAddress 是 nativeLANShareableAddress 的录制包装（入参为 IP 文本，
// 解析失败时 Go 侧 nil IP 的 To4/IsLinkLocalUnicast 均为零值行为，返回 true）。
func PortLANShareableAddress(host string) bool {
	return nativeLANShareableAddress(net.ParseIP(host))
}

// PortLANAddress 是 nativeLANAddress 的录制包装：成功返回 JoinHostPort 结果，
// 失败返回固定错误文案。
func PortLANAddress(address string) string {
	out, err := nativeLANAddress(address)
	if err != nil {
		return err.Error()
	}
	return out
}

// PortLANFingerprint 是 nativeLANFingerprint 的录制包装（入参为证书 DER 的 hex 文本）。
// 指纹只消费 cert.Raw，解析失败时同样按 Raw 摘要口径返回，与 Rust 侧对齐。
func PortLANFingerprint(certHex string) string {
	raw, err := hex.DecodeString(certHex)
	if err != nil {
		return "ERR:hex"
	}
	sum := sha256.Sum256(raw)
	return hex.EncodeToString(sum[:])
}

// PortLANValidateConfig 是 nativeLANValidateConfig 的录制包装（入参为配置 JSON 文本）：
// 返回 "OK"、错误文案或 "ERR:json"（解码失败）。
func PortLANValidateConfig(configJSON string) string {
	var config nativeLANConfig
	if err := json.Unmarshal([]byte(configJSON), &config); err != nil {
		return "ERR:json"
	}
	if err := nativeLANValidateConfig(config); err != nil {
		return err.Error()
	}
	return "OK"
}
