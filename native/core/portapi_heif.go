package core

// HEIC 封面解析集群的导出包装（录制包装，已随仓库入库）：
// 输入一律 hex 编码，输出 data 为 hex、filters 为 JSON 数组；
// 错误原样透出（harness 记为错误用例，Rust 侧返回 Err 对齐）。

import (
	"encoding/hex"
	"encoding/json"
)

// PortHeicIsImage 复刻 isHEICImage：判断字节是否为 HEIC/HEVC 封面。
func PortHeicIsImage(dataHex string) bool {
	return isHEICImage(portHeifDecodeHex(dataHex))
}

// PortHeicExtract 复刻 extractHEICImage：返回 JSON {"data": hex, "filters": [...]}。
func PortHeicExtract(dataHex string) (string, error) {
	image, err := extractHEICImage(portHeifDecodeHex(dataHex))
	if err != nil {
		return "", err
	}
	filters := image.filters
	if filters == nil {
		filters = []string{}
	}
	out, err := json.Marshal(map[string]any{"data": hex.EncodeToString(image.data), "filters": filters})
	if err != nil {
		return "", err
	}
	return string(out), nil
}

// portHeifDecodeHex 按 Go hex.DecodeString 前缀语义解码（非法字符截断，错误忽略）。
func portHeifDecodeHex(s string) []byte {
	out, _ := hex.DecodeString(s)
	return out
}
