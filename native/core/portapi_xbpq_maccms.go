package core

// 迁移试点导出包装，录制包装，已随仓库入库。MacCMS 模板家族解析纯函数集群
// （provider_xbpq_maccms.go；SourceIDFromURL/NormalizePlaybackURL/DecodeUnicode
// 已随第 16 单元 portapi-xbpq-rs 迁移，不重复）。
// DOM 入口已随第 22 批切换 Rust（整页解析在 Rust 侧完成；Go html.Parse 对
// 字符串输入实际不会失败，原 nil 防御路径不进对拍）。

import (
	"encoding/json"

	rustXbpqMaccms "rust-anything.local/portapi_xbpq_maccms_rs"
)

// PortMaccmsDetailCandidates 包装 maccmsDetailCandidates；nil 切片输出 null。
func PortMaccmsDetailCandidates(source, base, sourceID string) string {
	body, _ := json.Marshal(maccmsDetailCandidates(source, base, sourceID))
	return string(body)
}

// PortMaccmsDetailTitle 包装 maccmsDetailTitle（整页解析）。
func PortMaccmsDetailTitle(page string) string {
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsDetailTitle(page)
}

// PortMaccmsCleanTitle 包装 maccmsCleanTitle（标题清理）。
func PortMaccmsCleanTitle(raw string) string {
	return maccmsCleanTitle(raw)
}

// PortMaccmsTitleTailIsSeo 包装 maccmsTitleTailIsSeo（SEO 尾巴判定）。
func PortMaccmsTitleTailIsSeo(tail string) bool {
	return maccmsTitleTailIsSeo(tail)
}

// PortMaccmsDetailIntro 包装 maccmsDetailIntro（整页解析）。
func PortMaccmsDetailIntro(page string) string {
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsDetailIntro(page)
}

// PortMaccmsDetailCover 包装 maccmsDetailCover（整页解析）。
func PortMaccmsDetailCover(page, pageURL string) string {
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsDetailCover(page, pageURL)
}

// PortMaccmsCardCover 包装 maccmsCardCover（卡片片段解析）。
func PortMaccmsCardCover(page, pageURL string) string {
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsCardCover(page, pageURL)
}

// PortMaccmsStyleCover 包装 maccmsStyleCover（style 文本提取封面）。
func PortMaccmsStyleCover(style, pageURL string) string {
	return maccmsStyleCover(style, pageURL)
}

// PortMaccmsDetailCategory 包装 maccmsDetailCategory（整页解析）。
func PortMaccmsDetailCategory(page string) string {
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsDetailCategory(page)
}

// PortMaccmsPlayerURL 包装 maccmsPlayerURL。
func PortMaccmsPlayerURL(body string) string {
	return maccmsPlayerURL(body)
}

// PortMaccmsIframeBase64URL 包装 maccmsIframeBase64URL。
func PortMaccmsIframeBase64URL(body string) string {
	return maccmsIframeBase64URL(body)
}

// PortMaccmsPlayerFields 包装 maccmsPlayerFields；map 输出键按字节序排序。
func PortMaccmsPlayerFields(body string) string {
	out, _ := json.Marshal(maccmsPlayerFields(body))
	return string(out)
}

// PortMaccmsDecryptPlayerURL 包装 maccmsDecryptPlayerURL。
func PortMaccmsDecryptPlayerURL(raw, encrypt string) string {
	return maccmsDecryptPlayerURL(raw, encrypt)
}

// PortMaccmsUnescapeJS 包装 maccmsUnescapeJS。
func PortMaccmsUnescapeJS(value string) string {
	return maccmsUnescapeJS(value)
}
