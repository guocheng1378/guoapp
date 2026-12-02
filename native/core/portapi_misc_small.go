package core

// 迁移导出包装（杂项小函数合并单元，第三批）：app_stream_cenc.go 的
// cencRequestRange、app_lan_http.go 的 lanURLHost/nativeLANPath、
// network_dns_addresses.go 的 protectedCDNHost/validateCDNAddresses、
// provider_legacy_session.go 的 validLegacyToken/parseLegacyProtocol、
// app_requests.go 的 validNativeRead、app_persistence.go 的 joinNativeWarnings、
// js_module_crypt.go 的 moduleDecrypt、provider_duanju_client.go 的
// duanjuEpisodeNumber/duanjuChapter/duanjuChapterKey/duanjuHostOf、
// app_storage.go 的 nativeDownloadLocation。
// 不迁：cencLayout/cencBytes（portapi-cenc-rs 已覆盖）、duanjuDo/duanjuJSON/
// duanjuCachedToken（网络与注册表运行时）、setAppConfigSourceURL
// （portapi-config-source-rs 已覆盖）。
// 录制包装，已随仓库入库。
//
// 桥接口径：
//   - 布尔导出统一输出 "true"/"false" 字符串。
//   - 错误路径输出 "ERR:"+文案（与第 67/69 单元一致）。
//   - moduleDecrypt 入参为 base64.StdEncoding 编码的字节，出参同编码；
//     明文直通与解密成功均按原语义。
//   - nativeDownloadLocation 直接读目录下 download-location.json，
//     探针用临时目录承载；Rust 侧同语义读文件。

import (
	"encoding/base64"
	"encoding/json"
)

// cencRangeOut 是 PortCencRequestRange 的输出信封。
type cencRangeOut struct {
	Start int64 `json:"start"`
	End   int64 `json:"end"`
	OK    bool  `json:"ok"`
}

// PortCencRequestRange 包装 cencRequestRange。
func PortCencRequestRange(header string, total int64) string {
	start, end, ok := cencRequestRange(header, total)
	body, _ := json.Marshal(cencRangeOut{Start: start, End: end, OK: ok})
	return string(body)
}

// PortLanURLHost 包装 lanURLHost。
func PortLanURLHost(address string) string { return lanURLHost(address) }

// PortNativeLANPath 包装 nativeLANPath。
func PortNativeLANPath(path string) string {
	if nativeLANPath(path) {
		return "true"
	}
	return "false"
}

// PortProtectedCDNHost 包装 protectedCDNHost。
func PortProtectedCDNHost(host string) string {
	if protectedCDNHost(host) {
		return "true"
	}
	return "false"
}

// PortValidateCDNAddresses 包装 validateCDNAddresses：入参为地址 JSON 数组；
// 成功输出 ""，失败输出 "ERR:"+文案（生产路径返回 error，文案一致）。
func PortValidateCDNAddresses(raw string) string {
	var addresses []string
	if err := json.Unmarshal([]byte(raw), &addresses); err != nil {
		return "ERR:地址列表解码失败"
	}
	if err := validateCDNAddresses(addresses); err != nil {
		return "ERR:" + err.Error()
	}
	return ""
}

// PortValidLegacyToken 包装 validLegacyToken。
func PortValidLegacyToken(token string) string {
	if validLegacyToken(token) {
		return "true"
	}
	return "false"
}

// PortParseLegacyProtocol 包装 parseLegacyProtocol：成功输出协议字段 JSON，
// 失败输出 "ERR:"+文案。
func PortParseLegacyProtocol(script string) string {
	protocol, err := parseLegacyProtocol(script)
	if err != nil {
		return "ERR:" + err.Error()
	}
	body, _ := json.Marshal(struct {
		InterfaceKey string `json:"interfaceKey"`
		ParamKey     string `json:"parameterKey"`
		ParamIV      string `json:"parameterIv"`
	}{protocol.InterfaceKey, protocol.ParamKey, protocol.ParamIV})
	return string(body)
}

// portReadInput 是 PortValidNativeRead 的入参影子结构（仅取被消费字段）。
type portReadInput struct {
	Sequence int64  `json:"sequence"`
	Session  string `json:"session"`
}

// PortValidNativeRead 包装 validNativeRead。
func PortValidNativeRead(raw string) string {
	var input portReadInput
	if err := json.Unmarshal([]byte(raw), &input); err != nil {
		return "ERR:请求解码失败"
	}
	if validNativeRead(nativeInput{Sequence: input.Sequence, Session: input.Session}) {
		return "true"
	}
	return "false"
}

// PortJoinNativeWarnings 包装 joinNativeWarnings：入参为字符串 JSON 数组。
func PortJoinNativeWarnings(raw string) string {
	var warnings []string
	if err := json.Unmarshal([]byte(raw), &warnings); err != nil {
		return "ERR:警告列表解码失败"
	}
	return joinNativeWarnings(warnings...)
}

// PortModuleDecrypt 包装 moduleDecrypt：入参/出参均为 base64.StdEncoding。
func PortModuleDecrypt(dataB64 string) string {
	data, err := base64.StdEncoding.DecodeString(dataB64)
	if err != nil {
		return "ERR:" + err.Error()
	}
	plain, err := moduleDecrypt(data)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return base64.StdEncoding.EncodeToString(plain)
}

// PortDuanjuEpisodeNumber 包装 duanjuEpisodeNumber。
func PortDuanjuEpisodeNumber(raw string, fallback int) int {
	return duanjuEpisodeNumber(raw, fallback)
}

// PortDuanjuChapter 包装 duanjuChapter：输出 Chapter 的 JSON（声明序）。
func PortDuanjuChapter(source, sourceID string, number int, title, videoURL, pageURL, referer string) string {
	chapter := duanjuChapter(source, sourceID, number, title, videoURL, pageURL, referer)
	body, _ := json.Marshal(chapter)
	return string(body)
}

// PortDuanjuChapterKey 包装 duanjuChapterKey。
func PortDuanjuChapterKey(number int) string { return duanjuChapterKey(number) }

// PortDuanjuHostOf 包装 duanjuHostOf。
func PortDuanjuHostOf(address string) string { return duanjuHostOf(address) }

// PortNativeDownloadLocation 包装 nativeDownloadLocation。
func PortNativeDownloadLocation(directory string) string {
	return nativeDownloadLocation(directory)
}
