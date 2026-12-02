package core

// 迁移导出包装（浏览器指纹与下载校验小函数集群）：network_browser.go /
// app_download_transfer.go / provider_media.go / provider_discovery.go /
// app_recommendations.go 的纯函数包成导出形式供 rust-anything 识别。
// 随 Go 兜底删除落定，包装层与 crate 一并本地入库（第 64 单元口径）。

import (
	"encoding/json"
	"net/http"
)

// PortBrowserTransportMatchesHost 包装 browserTransportMatchesHost。
func PortBrowserTransportMatchesHost(host string) string {
	if browserTransportMatchesHost(host) {
		return "true"
	}
	return "false"
}

// PortNativeDownloadValidator 包装 nativeDownloadValidator：ETag 与
// Last-Modified 头值平铺入参（Header.Get 的规范化键查找发生在调用方）。
func PortNativeDownloadValidator(etag, lastModified string) string {
	header := http.Header{"Etag": {etag}, "Last-Modified": {lastModified}}
	return nativeDownloadValidator(header)
}

// downloadRangeOut 是 PortNativeDownloadRange 的输出信封。
type downloadRangeOut struct {
	Start int64 `json:"start"`
	End   int64 `json:"end"`
	Total int64 `json:"total"`
	OK    bool  `json:"ok"`
}

// PortNativeDownloadRange 包装 nativeDownloadRange。
func PortNativeDownloadRange(value string) string {
	start, end, total, ok := nativeDownloadRange(value)
	body, _ := json.Marshal(downloadRangeOut{Start: start, End: end, Total: total, OK: ok})
	return string(body)
}

// PortProviderMediaReferer 包装 providerMediaReferer。
func PortProviderMediaReferer(mediaURL, fallback string) string {
	return providerMediaReferer(mediaURL, fallback)
}

// PortParseAPIHosts 包装 parseAPIHosts：输出 JSON 数组（nil → null）。
func PortParseAPIHosts(script string) string {
	hosts := parseAPIHosts(script)
	if hosts == nil {
		return "null"
	}
	body, err := json.Marshal(hosts)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(body)
}

// PortNativeRecommendationKey 包装 nativeRecommendationKey。
func PortNativeRecommendationKey(source, genre string) string {
	return nativeRecommendationKey(source, genre)
}

// PortHuangguoBrowserHeaders 包装 huangguoBrowserHeaders：请求头以 JSON 文本
// 传入（map[string][]string 标准解码），requestHost 为 request.URL.Host 原值。
// 输出为 fhttp.Header 的 JSON（map 键排序，HeaderOrderKey 原样保留）。
func PortHuangguoBrowserHeaders(headersJSON, requestHost string) string {
	var decoded http.Header
	if err := json.Unmarshal([]byte(headersJSON), &decoded); err != nil {
		return "ERR:" + err.Error()
	}
	request, _ := http.NewRequest(http.MethodGet, "https://local.test/path", nil)
	request.Host = requestHost
	request.URL.Host = requestHost
	request.Header = decoded
	headers := huangguoBrowserHeaders(request)
	body, err := json.Marshal(map[string][]string(headers))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(body)
}

// PortProviderSourceForURL 包装 providerSourceForURL 的 URL 解析前半段：
// 解析失败返回空串；命中判定走 provider.ForHost（注册表在录制环境为
// 43 条静态 Spec，Rust 侧按同表对齐）。
func PortProviderSourceForURL(raw string) string {
	return providerSourceForURL(raw)
}
