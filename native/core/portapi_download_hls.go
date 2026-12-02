package core

// 迁移试点导出包装，录制包装，已随仓库入库。HLS 清单选择纯函数集群（app_download_hls.go）。

import "encoding/json"

// PortNativeHLSAttributes 包装 nativeHLSAttributes；map 输出走 JSON
// （键按字节序排序，与 Go json.Marshal 一致）。
func PortNativeHLSAttributes(line string) string {
	body, _ := json.Marshal(nativeHLSAttributes(line))
	return string(body)
}

// PortNativeHLSSelect 包装 nativeHLSSelect；三元组平铺为 JSON
// {"lines":[...],"height":n,"ok":bool}。
func PortNativeHLSSelect(lines []string, quality int) string {
	selected, height, ok := nativeHLSSelect(lines, quality)
	body, _ := json.Marshal(struct {
		Lines  []string `json:"lines"`
		Height int      `json:"height"`
		OK     bool     `json:"ok"`
	}{selected, height, ok})
	return string(body)
}

// PortNativeDownloadAssetName 包装 nativeDownloadAssetName（资产文件名）。
func PortNativeDownloadAssetName(address, extension string) string {
	return nativeDownloadAssetName(address, extension)
}
