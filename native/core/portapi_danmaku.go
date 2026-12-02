package core

// 迁移试点用的导出包装（弹幕表情）：把 danmaku_emoji.go 的两个纯函数
// 包成导出形式供 rust-anything 识别。仅存在于本地工作副本，不入库。

// PortExpandDanmakuEmoji 包装 expandDanmakuEmoji。
func PortExpandDanmakuEmoji(text string) string { return expandDanmakuEmoji(text) }

// PortTrimDanmakuText 包装 trimDanmakuText。
func PortTrimDanmakuText(text string, limit int) string { return trimDanmakuText(text, limit) }
