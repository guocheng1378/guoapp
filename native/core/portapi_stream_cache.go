package core

import "net/http"

// 迁移试点导出包装，录制包装，已随仓库入库。流缓存纯函数集群（app_stream_cache.go）。

// PortNativeCacheableAsset 包装 nativeCacheableAsset（整集预读资格判断）。
func PortNativeCacheableAsset(data []byte, contentType string, address string) bool {
	return nativeCacheableAsset(nativeStreamAsset{data: data, contentType: contentType, address: address})
}

// PortNativeCacheTotal 包装 nativeCacheTotal（从上游响应取整集总长度）。
// 入参拆成 Content-Range 头原值与 ContentLength，包装层还原 http.Response。
func PortNativeCacheTotal(contentRange string, contentLength int64) int64 {
	response := &http.Response{Header: http.Header{}, ContentLength: contentLength}
	if contentRange != "" {
		response.Header.Set("Content-Range", contentRange)
	}
	return nativeCacheTotal(response)
}

// PortParseNativeRange 包装 parseNativeRange（Range 头解析）。
func PortParseNativeRange(header string) (int64, int64, bool, bool) {
	return parseNativeRange(header)
}
