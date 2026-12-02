package core

import (
	rustDanmaku "rust-anything.local/portapi_danmaku_rs"

	"regexp"

)

var danmakuEmoji = map[string]string{
	"[笑哭]":   "😂",
	"[大笑]":   "😆",
	"[微笑]":   "🙂",
	"[呲牙]":   "😁",
	"[偷笑]":   "🤭",
	"[捂脸]":   "🤦",
	"[害羞]":   "😊",
	"[调皮]":   "😜",
	"[爱慕]":   "😍",
	"[色]":    "😍",
	"[酷]":    "😎",
	"[白眼]":   "🙄",
	"[抠鼻]":   "🤨",
	"[鄙视]":   "😒",
	"[思考]":   "🤔",
	"[什么]":   "🤔",
	"[惊讶]":   "😲",
	"[尴尬]":   "😅",
	"[汗]":    "😅",
	"[闭嘴]":   "🤐",
	"[嘘]":    "🤫",
	"[困]":    "😴",
	"[睡]":    "😴",
	"[哈欠]":   "🥱",
	"[流泪]":   "😢",
	"[大哭]":   "😭",
	"[委屈]":   "🥺",
	"[可怜]":   "🥺",
	"[没看够]":  "🥺",
	"[抓狂]":   "😫",
	"[发怒]":   "😡",
	"[吐]":    "🤮",
	"[打脸]":   "🤦",
	"[灵光一闪]": "💡",
	"[赞]":    "👍",
	"[强]":    "👍",
	"[给力]":   "👍",
	"[弱]":    "👎",
	"[鼓掌]":   "👏",
	"[ok]":   "👌",
	"[胜利]":   "✌️",
	"[耶]":    "✌️",
	"[奋斗]":   "💪",
	"[加油]":   "💪",
	"[威武]":   "💪",
	"[抱抱]":   "🤗",
	"[比心]":   "🫰",
	"[心]":    "❤️",
	"[爱心]":   "❤️",
	"[送花]":   "🌹",
	"[玫瑰]":   "🌹",
	"[鲜花]":   "💐",
	"[钱]":    "💰",
	"[狗头]":   "🐶",
	"[doge]": "🐶",
}

var danmakuShortcode = regexp.MustCompile(`\[[^\[\]\s]{1,10}\]`)

func expandDanmakuEmoji(text string) string{
	// 已切 Rust（portapi-danmaku-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDanmaku.PortExpandDanmakuEmoji(text)
}

func trimDanmakuText(text string, limit int) string{
	// 已切 Rust（portapi-danmaku-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDanmaku.PortTrimDanmakuText(text, limit)
}

func danmakuEmojiModifier(r rune) bool {
	return r == '\ufe0f' || r == '\ufe0e'
}

func danmakuEmojiJoiner(r rune) bool {
	return r == '\u200d'
}
