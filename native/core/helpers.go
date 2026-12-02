package core

import (
	"duanjuapp/native/provider"
	"regexp"
)

var (
	badNameChars = regexp.MustCompile(`[\\/\?%\*:|"<>\x00-\x1f]+`)
	spaceChars   = regexp.MustCompile(`\s+`)
)

type redactedError = provider.RedactedError

func publicError(err error) error {
	return provider.PublicError(err)
}

// friendlyErrorText 把底层报错翻译成用户能看懂的中文（识别不了保留脱敏原文）。
func friendlyErrorText(err error) string {
	return provider.FriendlyError(err)
}

func redactErrorString(s string) string {
	return provider.RedactErrorString(s)
}

func truncate(s string, n int) string {
	return provider.Truncate(s, n)
}
