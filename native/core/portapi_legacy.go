package core

// portapi_legacy.go：provider_legacy.go 纯函数的本地导出包装（录制包装，
// 已随仓库入库）。网络路径 fetchAPI/legacyRequest/legacyAPIError 依赖 Downloader
// 与 HTTP 栈，不在迁移范围。

import (
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"strconv"
)

// PortLegacyTabListUnmarshal 包装 legacyTabList.UnmarshalJSON；输出
// json.Marshal([]Tab)（nil 切片输出 null，空切片输出 []）。
func PortLegacyTabListUnmarshal(raw string) string {
	var tabs legacyTabList
	if err := tabs.UnmarshalJSON([]byte(raw)); err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(tabs)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortLegacyAPIHashEnabled 包装 apiHashEnabled；raw 为原始 JSON 消息文本。
func PortLegacyAPIHashEnabled(raw string) bool {
	return apiHashEnabled(json.RawMessage(raw))
}

// PortLegacyDetailUnmarshal 包装 detailResponse.UnmarshalJSON；输出
// json.Marshal(detailResponse)（内嵌 Drama 的 title/name 被外层同名字段
// 遮蔽，只输出一份）。
func PortLegacyDetailUnmarshal(body string) string {
	var detail detailResponse
	if err := detail.UnmarshalJSON([]byte(body)); err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(detail)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortLegacyPkcs7Pad 包装 pkcs7Pad；入参/出参均 base64。blockSize 非法时
// 以 Go 运行时/bytes.Repeat 的 panic 文案 panic（桥接层逐字对齐）；
// blockSize 过大会触发 bytes.Repeat 巨量分配（录制进程 OOM），同样以
// panic 护栏拦截（生产调用方恒传块大小 16，护栏不影响真实语义）。
func PortLegacyPkcs7Pad(srcB64 string, blockSize int) string {
	src, err := base64.StdEncoding.DecodeString(srcB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	if blockSize == 0 {
		panic("runtime error: integer divide by zero")
	}
	if blockSize < 0 {
		panic("bytes.Repeat: negative count")
	}
	if blockSize > 4096 {
		panic("pkcs7Pad: blockSize too large")
	}
	return base64.StdEncoding.EncodeToString(pkcs7Pad(src, blockSize))
}

// PortLegacyPkcs7Unpad 包装 pkcs7Unpad；入参/出参均 base64。空输入先报
// 长度错误（Go 短路求值），非空且 blockSize 为 0 才触发除零 panic。
func PortLegacyPkcs7Unpad(srcB64 string, blockSize int) string {
	src, err := base64.StdEncoding.DecodeString(srcB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	if blockSize == 0 && len(src) > 0 {
		panic("runtime error: integer divide by zero")
	}
	out, err := pkcs7Unpad(src, blockSize)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return base64.StdEncoding.EncodeToString(out)
}

// PortLegacyEncryptParam 包装 encryptParam；obj 为 JSON 文本（先解码成 any
// 再走原函数的 json.Marshal 路径）。key/iv 为原始字节文本；key 长度非法
// 先报错（原函数顺序），iv 长度非法时 panic（文案与 Go 标准库逐字一致）。
func PortLegacyEncryptParam(obj, key, iv string) string {
	var v any
	if err := json.Unmarshal([]byte(obj), &v); err != nil {
		return "ERR:" + err.Error()
	}
	if len(key) != 16 && len(key) != 24 && len(key) != 32 {
		return "ERR:crypto/aes: invalid key size " + strconv.Itoa(len(key))
	}
	if len(iv) != 16 {
		panic("cipher.NewCBCEncrypter: IV length must equal block size")
	}
	enc, err := encryptParam(v, []byte(key), []byte(iv))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return enc
}

// PortLegacySHA256 包装 sha256Bytes；输出 base64。
func PortLegacySHA256(data string) string {
	sum := sha256.Sum256([]byte(data))
	return base64.StdEncoding.EncodeToString(sum[:])
}

// PortLegacyDecryptResponse 包装 decryptResponse；interfaceKey 为原始字节
// 文本，输出 base64。
func PortLegacyDecryptResponse(dataStr, interfaceKey string) string {
	out, err := decryptResponse(dataStr, []byte(interfaceKey))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return base64.StdEncoding.EncodeToString(out)
}
