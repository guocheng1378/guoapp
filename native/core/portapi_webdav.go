package core

import (
	"crypto/pbkdf2"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
)

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// WebDAV 备份纯函数集群：webdavLoopbackHost / webdavParentDirs /
// webdavSeal（确定性变体）/ webdavOpen / webdavEnvelopeHead。
// webdavSeal 原函数用 crypto/rand 生成盐与 nonce，录制 diff 需要确定性，
// 包装改为显式注入盐与 nonce，其余步骤（PBKDF2 参数、GCM、信封布局、AAD）
// 与原函数逐行一致；nativeWebDAV/webdavTest/webdavUpload/webdavDownload/
// webdavRequest/webdavPut/webdavMkdirAll 依赖 http client，按范围跳过。

// PortWebdavLoopbackHost 是 webdavLoopbackHost 的录制包装。
func PortWebdavLoopbackHost(host string) bool {
	return webdavLoopbackHost(host)
}

// PortWebdavParentDirs 是 webdavParentDirs 的录制包装：nil 切片序列化为
// JSON null，非空为字符串数组。
func PortWebdavParentDirs(rawURL string) string {
	dirs := webdavParentDirs(rawURL)
	out, err := json.Marshal(dirs)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortWebdavSeal 是 webdavSeal 的确定性录制包装：盐与 nonce 由入参注入
// （hex 编码，长度须为 webdavSaltLen/webdavNonceLen），其余与原函数一致。
func PortWebdavSeal(plainB64, password, saltHex, nonceHex string) string {
	plain, err := base64.StdEncoding.DecodeString(plainB64)
	if err != nil {
		return "ERR:illegal base64 data"
	}
	salt, err := hex.DecodeString(saltHex)
	if err != nil {
		return "ERR:illegal hex data"
	}
	nonce, err := hex.DecodeString(nonceHex)
	if err != nil {
		return "ERR:illegal hex data"
	}
	if len(salt) != webdavSaltLen {
		return "ERR:salt must be 16 bytes"
	}
	if len(nonce) != webdavNonceLen {
		return "ERR:nonce must be 12 bytes"
	}
	key, err := pbkdf2.Key(sha256.New, password, salt, webdavIterations, 32)
	if err != nil {
		return "ERR:" + err.Error()
	}
	gcm, err := webdavCipher(key)
	if err != nil {
		return "ERR:" + err.Error()
	}
	head := webdavEnvelopeHead()
	out := make([]byte, 0, len(head)+len(salt)+len(nonce)+len(plain)+16)
	out = append(out, head...)
	out = append(out, salt...)
	out = append(out, nonce...)
	out = gcm.Seal(out, nonce, plain, head)
	return base64.StdEncoding.EncodeToString(out)
}

// PortWebdavOpen 是 webdavOpen 的录制包装：封套 base64 解码失败为包装层
// 约定，原函数错误原样以 "ERR:"+err 返回供错误路径对齐。
func PortWebdavOpen(envelopeB64, password string) string {
	envelope, err := base64.StdEncoding.DecodeString(envelopeB64)
	if err != nil {
		return "ERR:illegal base64 data"
	}
	plain, err := webdavOpen(envelope, password)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return base64.StdEncoding.EncodeToString(plain)
}

// PortWebdavEnvelopeHead 是 webdavEnvelopeHead 的录制包装。
func PortWebdavEnvelopeHead() string {
	return base64.StdEncoding.EncodeToString(webdavEnvelopeHead())
}
