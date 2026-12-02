package core

// 模块文件解密（2026-11-21）：
// 服务端把在线模块文件（manifest.json / main.js）用 AES-256-GCM 加密后下发，
// 只有内置本密钥的新版 App 能解开；对手旧版 App 拿到密文无法执行。
// 不绑激活：所有新版用户都能解密，与授权码体系无关。
//
// 密文格式（二进制）：
//   "GCM1"(4B) || nonce(12B) || ciphertext+tag
// 明文（无 GCM1 头）原样返回，兼容内置模块与过渡期未加密文件。

import (
	"crypto/aes"
	"crypto/cipher"
	"errors"
	"encoding/base64"
	"strings"
	rustMiscSmall "rust-anything.local/portapi_misc_small_rs"
)

// moduleEncKey 是模块文件解密密钥（32 字节 = AES-256）。
// 必须与服务端加密密钥一致；泄露即需换密钥并重新发版。
var moduleEncKey = []byte{
	0x92, 0x91, 0x79, 0x5e, 0x2b, 0x95, 0xa7, 0x1d,
	0x52, 0x41, 0x8f, 0x69, 0xf3, 0x8e, 0x60, 0x14,
	0x3d, 0xee, 0x51, 0x02, 0x4e, 0x04, 0x69, 0xcf,
	0xa3, 0xd0, 0x6e, 0xf0, 0x22, 0x7e, 0x21, 0x96,
}

var moduleEncMagic = []byte("GCM1")

// moduleDecrypt 检测 GCM1 头并解密；非密文原样返回。
func moduleDecrypt(data []byte) (plain []byte, err error) {
	// 已切 Rust（portapi-misc-small-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	// Rust 端错误路径可能以 panic（ERR: 文案）传出，这里恢复成原实现的 error 语义。
	defer func() {
		if r := recover(); r != nil {
			if msg, ok := r.(string); ok && strings.HasPrefix(msg, "ERR:") {
				plain, err = nil, errors.New(strings.TrimPrefix(msg, "ERR:"))
				return
			}
			panic(r)
		}
	}()
	out := rustMiscSmall.PortModuleDecrypt(base64.StdEncoding.EncodeToString(data))
	if strings.HasPrefix(out, "ERR:") {
		return nil, errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	decoded, derr := base64.StdEncoding.DecodeString(out)
	if derr != nil {
		return nil, errors.New("模块解密失败：校验和不匹配")
	}
	return decoded, nil
}

// moduleDecryptWithKey 用显式密钥做 GCM1 解密（Go 标准库实现，与 Rust 端
// gcm_open 同格式："GCM1"(4B) || nonce(12B) || ciphertext+tag，无 AAD）。
// 供设备派生密钥路径使用；非密文（无 GCM1 头）原样返回，语义与 moduleDecrypt 一致。
func moduleDecryptWithKey(data, key []byte) ([]byte, error) {
	if len(data) < len(moduleEncMagic) || string(data[:len(moduleEncMagic)]) != string(moduleEncMagic) {
		// 明文（内置模块、过渡期未加密文件）原样放行。
		return append([]byte(nil), data...), nil
	}
	if len(data) < len(moduleEncMagic)+12 {
		return nil, errors.New("模块密文损坏：缺少 nonce")
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	gcm, err := cipher.NewGCM(block)
	if err != nil {
		return nil, err
	}
	nonce := data[len(moduleEncMagic) : len(moduleEncMagic)+12]
	payload := data[len(moduleEncMagic)+12:]
	plain, err := gcm.Open(nil, nonce, payload, nil)
	if err != nil {
		return nil, errors.New("模块解密失败：密钥不匹配或密文损坏")
	}
	return plain, nil
}

// moduleDecryptForRequest 模块下载的统一解密入口：
// 已注入设备派生密钥且设备凭证（device_token）在场时，优先按设备密钥解
// （服务端按设备加密的新链路）；解不开（服务端尚未切设备加密 / 过渡期
// 全局密文）回落全局密钥。未激活（无设备凭证）走原全局密钥路径，行为与
// 改造前一致。
func moduleDecryptForRequest(data []byte) ([]byte, error) {
	if currentJSModuleDeviceToken() != "" {
		if key := currentJSModuleDeviceKey(); key != nil {
			plain, err := moduleDecryptWithKey(data, key)
			if err == nil {
				return plain, nil
			}
			// 设备密钥解不开 → 落到全局密钥兜底，不吞错误。
		}
	}
	return moduleDecrypt(data)
}
