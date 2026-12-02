package provider

import (
	rustRuntime "rust-anything.local/portapi_runtime_rs"
		rustHelpers "rust-anything.local/portapi_helpers_rs"
	"context"
	"crypto/md5"
	"encoding/hex"
	"encoding/json"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	UserAgent     = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
	MaxBodyBytes  = 8 * 1024 * 1024
	Timeout       = 12 * time.Second
	MaxBodyLimit  = 20 * 1024 * 1024
	plainTextHTML = `<[^>]{1,80}>`
)

var (
	rePlainText  = regexp.MustCompile(plainTextHTML)
	reNumericID  = regexp.MustCompile(`^[1-9][0-9]{0,17}$`)
	rePublicURL  = regexp.MustCompile(`(?i)(?:https?|socks5h?)://[^\s"'<>]+`)
	htmlEntities = strings.NewReplacer("&nbsp;", " ", "&amp;", "&", "&lt;", "<", "&gt;", ">", "&quot;", `"`, "&#39;", "'")
)

func NativeText(value any) string {
	// 已切 Rust（portapi-runtime-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	raw, err := json.Marshal(value)
	if err != nil {
		return ""
	}
	return rustRuntime.PortNativeText(string(raw))
}

func FirstNonEmpty(values ...string) string {
	for _, v := range values {
		if strings.TrimSpace(v) != "" {
			return strings.TrimSpace(v)
		}
	}
	return ""
}

func Truncate(s string, n int) string {
	s = strings.TrimSpace(s)
	r := []rune(s)
	if len(r) <= n {
		return s
	}
	return string(r[:n]) + "..."
}

type RedactedError struct{ cause error }

func (err RedactedError) Error() string { return RedactErrorString(err.cause.Error()) }
func (err RedactedError) Unwrap() error { return err.cause }

func PublicError(err error) error {
	if err == nil {
		return nil
	}
	return RedactedError{cause: err}
}

func RedactErrorString(s string) string {
	return rePublicURL.ReplaceAllStringFunc(s, func(raw string) string {
		u, err := url.Parse(raw)
		if err != nil {
			return "[无效 URL 已隐藏]"
		}
		if u.Host == "" {
			return raw
		}
		if u.User != nil {
			u.User = url.User("redacted")
		}
		if u.RawQuery != "" {
			u.RawQuery = "[redacted]"
		}
		if u.Fragment != "" {
			u.Fragment = "redacted"
		}
		return u.String()
	})
}

// friendlyErrorHints 把 Go 底层的原始网络报错翻译成用户能看懂的中文。
// 顺序即匹配优先级；匹配用大小写敏感的原文包含判断——网络报错的关键词
// 大小写固定（dial 类全小写、EOF/Client.Timeout 带大写），敏感匹配可避免
// 误伤恰好含同形子串的站点自定义文案。
var friendlyErrorHints = []struct {
	hint string
	text string
}{
	{"no such host", "域名无法解析，站点可能已更换地址或下线"},
	{"connection refused", "站点拒绝连接，服务可能已下线"},
	{"connection reset", "连接被站点重置，请稍后重试"},
	{"connection timed out", "连接超时，站点响应缓慢或不可达"},
	{"timeout awaiting response headers", "连接超时，站点响应缓慢或不可达"},
	{"context deadline exceeded", "连接超时，站点响应缓慢或不可达"},
	{"Client.Timeout", "连接超时，站点响应缓慢或不可达"},
	{"i/o timeout", "连接超时，站点响应缓慢或不可达"},
	{"network is unreachable", "网络不可达，请检查设备网络后重试"},
	{"no route to host", "网络不可达，请检查设备网络后重试"},
	{"tls:", "安全连接验证失败，站点证书异常"},
	{"x509:", "安全连接验证失败，站点证书异常"},
	{"EOF", "连接被中断，请稍后重试"},
	{"broken pipe", "连接被中断，请稍后重试"},
}

// FriendlyError 返回面向用户的中文报错文案；识别不了的错误保留脱敏后的
// 原文，便于用户反馈时附带原始信息排查。与 Dart 侧 friendlyError 的分工：
// 这里只覆盖 Go 核心直出的底层报错（检测详情、站源任务失败等）。
func FriendlyError(err error) string {
	if err == nil {
		return ""
	}
	text := RedactErrorString(err.Error())
	for _, item := range friendlyErrorHints {
		if strings.Contains(text, item.hint) {
			return item.text
		}
	}
	return text
}

func FindString(node map[string]any, keys ...string) string {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	nodeJSON, err := json.Marshal(node)
	if err != nil {
		return ""
	}
	return rustHelpers.PortFindString(string(nodeJSON), keys)
}

func FindInt(node map[string]any, keys ...string) int {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	nodeJSON, err := json.Marshal(node)
	if err != nil {
		return 0
	}
	return rustHelpers.PortFindInt(string(nodeJSON), keys)
}

func ParseNumber(value string) (int, error) {
	trimmed := strings.TrimSpace(value)
	if number, err := strconv.Atoi(trimmed); err == nil {
		return number, nil
	}
	trimmed = strings.TrimSuffix(strings.TrimSuffix(trimmed, "集"), "全集")
	trimmed = strings.TrimSpace(trimmed)
	if number, err := strconv.Atoi(trimmed); err == nil {
		return number, nil
	}
	return 0, errNotNumber
}

var errNotNumber = &numberError{}

type numberError struct{}

func (*numberError) Error() string { return "不是数字" }

func FindMap(node map[string]any, keys ...string) map[string]any {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	nodeJSON, err := json.Marshal(node)
	if err != nil {
		return nil
	}
	outJSON := rustHelpers.PortFindMap(string(nodeJSON), keys)
	if outJSON == "" {
		return nil
	}
	var out map[string]any
	if err := json.Unmarshal([]byte(outJSON), &out); err != nil {
		return nil
	}
	return out
}

func FindList(node map[string]any, keys ...string) []any {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	nodeJSON, err := json.Marshal(node)
	if err != nil {
		return nil
	}
	outJSON := rustHelpers.PortFindList(string(nodeJSON), keys)
	if outJSON == "" {
		return nil
	}
	var out []any
	if err := json.Unmarshal([]byte(outJSON), &out); err != nil {
		return nil
	}
	return out
}

func MapList(value any) []map[string]any {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	valueJSON, err := json.Marshal(value)
	if err != nil {
		return nil
	}
	outJSON := rustHelpers.PortMapList(string(valueJSON))
	if outJSON == "" {
		return nil
	}
	var out []map[string]any
	if err := json.Unmarshal([]byte(outJSON), &out); err != nil {
		return nil
	}
	return out
}

func StringList(value any) []string {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	valueJSON, err := json.Marshal(value)
	if err != nil {
		return nil
	}
	return rustHelpers.PortStringList(string(valueJSON))
}

func CSV(values []string) string {
	return strings.Join(values, ", ")
}

func CoverAddress(value any, pageURL string) string {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	valueJSON, err := json.Marshal(value)
	if err != nil {
		return ""
	}
	return rustHelpers.PortCoverAddress(string(valueJSON), pageURL)
}

func ValidCoverURL(address *url.URL) bool {
	return address != nil && (address.Scheme == "https" || address.Scheme == "http") && address.Hostname() != "" && address.User == nil
}

func Cover(base string, node map[string]any, keys ...string) string {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	nodeJSON, err := json.Marshal(node)
	if err != nil {
		return ""
	}
	return rustHelpers.PortCover(base, string(nodeJSON), keys)
}

func ReleaseStatus(raw string, total, current int) string {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustHelpers.PortReleaseStatus(raw, total, current)
}

func PlainText(raw string) string {
	text := strings.TrimSpace(raw)
	if !strings.Contains(text, "<") {
		return text
	}
	text = rePlainText.ReplaceAllString(text, "")
	text = htmlEntities.Replace(text)
	return strings.Join(strings.Fields(text), " ")
}

func DramaID(source, sourceID string) string {
	return source + ":" + strings.TrimSpace(sourceID)
}

func ChapterID(source, sourceID, chapterKey string) string {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustHelpers.PortChapterID(source, sourceID, chapterKey)
}

func SplitDramaID(id string) (source, sourceID string, ok bool) {
	source, sourceID, ok = strings.Cut(strings.TrimSpace(id), ":")
	source = Canonical(source)
	if !ok || strings.TrimSpace(sourceID) == "" || !KnownSource(source) {
		return "", "", false
	}
	return source, strings.TrimSpace(sourceID), true
}

func SourceFromDramaID(id string) string {
	if source, _, ok := SplitDramaID(id); ok {
		return source
	}
	return ""
}

func FindBool(node map[string]any, keys ...string) bool {
	// 已切 Rust（portapi-helpers-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	nodeJSON, err := json.Marshal(node)
	if err != nil {
		return false
	}
	return rustHelpers.PortFindBool(string(nodeJSON), keys)
}

func MD5(value string) string {
	sum := md5.Sum([]byte(value))
	return hex.EncodeToString(sum[:])
}

func ViewsText(count int) string {
	if count <= 0 {
		return ""
	}
	if count >= 10000 {
		return strconv.FormatFloat(float64(count)/10000, 'f', 1, 64) + "万次播放"
	}
	return strconv.Itoa(count) + "次播放"
}

func IsNumericID(value string) bool {
	return reNumericID.MatchString(strings.TrimSpace(value))
}

type tokenEntry struct {
	token     string
	expiresAt time.Time
}

var tokens struct {
	sync.Mutex
	entries map[string]tokenEntry
}

func CachedToken(source string, ttl time.Duration, fetch func(context.Context) (string, error)) (string, error) {
	tokens.Lock()
	entry, found := tokens.entries[source]
	tokens.Unlock()
	if found && entry.token != "" && time.Now().Before(entry.expiresAt) {
		return entry.token, nil
	}
	token, err := fetch(context.Background())
	if err != nil {
		return "", err
	}
	tokens.Lock()
	if tokens.entries == nil {
		tokens.entries = map[string]tokenEntry{}
	}
	tokens.entries[source] = tokenEntry{token: token, expiresAt: time.Now().Add(ttl)}
	tokens.Unlock()
	return token, nil
}

func LooksLikeMedia(address string) bool {
	lower := strings.ToLower(address)
	return strings.Contains(lower, ".m3u8") || strings.Contains(lower, ".mp4") || strings.Contains(lower, ".flv")
}

func RawEpisode(n int) json.RawMessage {
	if n <= 0 {
		n = 1
	}
	return json.RawMessage(strconv.Itoa(n))
}

func SourceName(source string) string {
	if spec, found := SpecOf(source); found && spec.Name != "" {
		return spec.Name
	}
	return Canonical(source)
}

func HTTPMediaURL(raw string) bool {
	parsed, err := url.Parse(strings.TrimSpace(raw))
	return err == nil && (parsed.Scheme == "http" || parsed.Scheme == "https") && parsed.Hostname() != "" && parsed.User == nil
}
