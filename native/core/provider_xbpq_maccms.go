package core

import (
	rustXbpq "rust-anything.local/portapi_xbpq_rs"
	rustXbpqMaccms "rust-anything.local/portapi_xbpq_maccms_rs"

	"context"

	"encoding/json"
	"fmt"
	"net/url"
	"regexp"
	"strconv"
	"strings"
)

// 本文件移植自上游 guoappxxx 的 provider_duanju_maccms.go / provider_web.go，
// 为 XBPQ 自定义源提供 MacCMS 模板家族的详情页解析与播放地址规整兜底：
// 规则没写全字段时（61% 的规则不写主页url、55% 只写分类url+分类），
// 靠这些通用解析把目录、详情、播放链接补齐。

// maccmsDetailPath 匹配标准详情形态：/voddetail/N.html、/detail/N.html、
// /vod/show/id/N 等，关键词与 ID 之间有斜杠或点号分隔。
var maccmsDetailPath = regexp.MustCompile(`(?i)/(?:voddetail|detail|show|vod|drama|movie|tv)/([0-9]+)(?:[-./]|$)`)

// maccmsDetailGlued 匹配「关键词与 ID 之间没有斜杠」的粘连详情形态，
// 如 mxone poster-items 混合变体（qqys01.com 式）的 /voddetail12543.html。
// 不带这条，maccmsSourceIDFromURL 对粘连链接取不到 ID，maccmsCards 会因
// SourceID 为空把每张海报卡都丢弃、整站目录塌成 0 条。vodplay 不在关键词表内，
// 播放页 {id}-{sid}-{nid} 不会被误提取。
var maccmsDetailGlued = regexp.MustCompile(`(?i)/(?:voddetail|detail|show|vod|drama|movie|tv|xs|vs)([1-9][0-9]{0,17})(?:[-./]|$)`)

// maccmsSourceIDFromURL 从详情链接提取稳定数字 ID：
// 依次尝试标准形态、粘连形态、末段纯数字、末段连字符尾部、查询参数 id。
func maccmsSourceIDFromURL(link string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortMaccmsSourceIDFromURL(link)
}

// maccmsDetailCandidates 返回详情页候选地址。内置四站各有专属形态；
// 自定义站点（XBPQ 规则源）详情页候选由模板探测决定，返回 nil 由调用方兜底。
func maccmsDetailCandidates(source, base, sourceID string) []string {
	switch {
	case source == sourceFaguo:
		return []string{
			fmt.Sprintf("%s/xzyxvd/%s.html", base, sourceID),
			fmt.Sprintf("%s/detail/%s.html", base, sourceID),
			fmt.Sprintf("%s/voddetail/%s.html", base, sourceID),
		}
	case source == sourceWuguo:
		return []string{
			fmt.Sprintf("%s/index.php/vod/detail/id/%s.html", base, sourceID),
			fmt.Sprintf("%s/dramaDetail/%s.html", base, sourceID),
			fmt.Sprintf("%s/detail/%s.html", base, sourceID),
		}
	case source == sourceWangguo:
		return []string{
			fmt.Sprintf("%s/vod/%s.html", base, sourceID),
			fmt.Sprintf("%s/index.php/vod/detail/id/%s.html", base, sourceID),
			fmt.Sprintf("%s/detail/%s.html", base, sourceID),
		}
	case source == sourceHuaguo:
		return []string{
			fmt.Sprintf("%s/zywview/%s.html", base, sourceID),
			fmt.Sprintf("%s/zywdetail/%s.html", base, sourceID),
			fmt.Sprintf("%s/detail/%s.html", base, sourceID),
		}
	default:
		return nil
	}
}

// maccmsCleanTitle 清理标题：去掉站名分隔符尾巴与 SEO 后缀，保留正题。
func maccmsCleanTitle(raw string) string{
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsCleanTitle(raw)
}

// maccmsTitleTailIsSeo 判定分隔符后的尾巴是否是 SEO 词（站名/剧场等），
// 只有尾巴像 SEO 词才把正题一起截掉，避免误伤带连字符的片名。
func maccmsTitleTailIsSeo(tail string) bool{
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsTitleTailIsSeo(tail)
}

// maccmsStyleCover 从 style 文本提取封面地址，无匹配返回空。
func maccmsStyleCover(style, pageURL string) string{
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsStyleCover(style, pageURL)
}

// maccmsNormalizePlaybackURL 规整播放地址：反转义 \/、去尾部标点；
// 「p./c1. 开头的相对路径」是部分站点的 Unicode 编码目录形态，
// 解码目录段后补上 index.m3u8 才是真实直链。
func maccmsNormalizePlaybackURL(raw string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortMaccmsNormalizePlaybackURL(raw)
}

// maccmsUnicodeEscape 匹配 \uXXXX / uXXXX 形态的 Unicode 转义。
var maccmsUnicodeEscape = regexp.MustCompile(`\\?u([0-9a-fA-F]{4})`)

// maccmsDecodeUnicode 把播放地址里的 Unicode 转义还原成中文目录名。
func maccmsDecodeUnicode(value string) string{
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortMaccmsDecodeUnicode(value)
}

// ---- 播放页 player_data 提取（MacCMS 标准播放器数据块）----

// maccmsPlayerData 匹配 player_aaaa / player_data（macplus 模板用后者）对象。
var maccmsPlayerData = regexp.MustCompile(`(?is)player_(?:aaaa|data)\s*=\s*(\{.*?\})\s*(?:</script>|;|$)`)

// maccmsPlayerURLField 宽松匹配 JSON 里的 "url" 字段（player_data 解析失败时兜底）。
var maccmsPlayerURLField = regexp.MustCompile(`(?i)"url"\s*:\s*"([^"]+)"`)

// maccmsPlayerURL 从播放页提取直链：player_data.url（含 encrypt 0/1/2 解密）
// → 常见 JS 变量/JSON/裸 m3u8 正则 → mxone 皮肤 iframe base64 参数。
func maccmsPlayerURL(body string) string{
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsPlayerURL(body)
}

// maccmsIframeBase64Pattern 匹配 iframe src 里的 base64 直链参数。
var maccmsIframeBase64Pattern = regexp.MustCompile(`(?is)<iframe[^>]*?[?&]url=([A-Za-z0-9+/]{20,}={0,2})`)

// maccmsIframeBase64URL 从 iframe src 的 base64 参数解出真实直链
// （解码后逗号分隔多源取第一个 http 形态）。
func maccmsIframeBase64URL(body string) string{
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsIframeBase64URL(body)
}

// maccmsPlayerFields 解析播放页中的 player_aaaa / player_data 对象。
func maccmsPlayerFields(body string) map[string]string {
	fields := map[string]string{}
	matches := maccmsPlayerData.FindStringSubmatch(body)
	if len(matches) < 2 {
		return fields
	}
	blob := strings.ReplaceAll(matches[1], `\/`, "/")
	var payload map[string]any
	if json.Unmarshal([]byte(blob), &payload) == nil {
		for _, key := range []string{"url", "encrypt", "from"} {
			switch value := payload[key].(type) {
			case string:
				fields[key] = strings.TrimSpace(value)
			case float64:
				fields[key] = strconv.Itoa(int(value))
			}
		}
	}
	if fields["url"] == "" {
		if inner := maccmsPlayerURLField.FindStringSubmatch(matches[1]); len(inner) > 1 {
			fields["url"] = strings.ReplaceAll(inner[1], `\/`, `/`)
		}
	}
	if fields["encrypt"] == "" {
		if inner := regexp.MustCompile(`(?i)"encrypt"\s*:\s*"?([0-9])"?`).FindStringSubmatch(matches[1]); len(inner) > 1 {
			fields["encrypt"] = inner[1]
		}
	}
	return fields
}

// maccmsDecryptPlayerURL 复刻 player.js 的 encrypt 0/1/2 处理：原样、escape 编码、base64。
func maccmsDecryptPlayerURL(raw, encrypt string) string{
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsDecryptPlayerURL(raw, encrypt)
}

var maccmsJSEscapeHex = regexp.MustCompile(`%([0-9a-fA-F]{2})`)

// maccmsJSUnicodeEscape 匹配 JS escape() 产出的 %uXXXX（url.QueryUnescape 不认这种写法）。
var maccmsJSUnicodeEscape = regexp.MustCompile(`(?i)%u([0-9a-f]{4})`)

// maccmsUnescapeJS 还原 JS escape() 编码的播放地址：先解 %uXXXX 再解 %XX，
// 否则路径里的中文（如 /video/剧名/第01集/index.m3u8）会残留 %u7B2C 之类的转义导致 404。
func maccmsUnescapeJS(value string) string{
	// 已切 Rust（portapi-xbpq-maccms-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpqMaccms.PortMaccmsUnescapeJS(value)
}

// ---- macplus / player_data 加密资源的云解析链路（如 MGMGTV 的 mgtv_ 密文）----

var (
	maccmsPlayerScriptPath = regexp.MustCompile(`(?i)maccms\.path\s*\+\s*['"](/[^'"]*player[^'"]*)['"]`)
	maccmsMaccmsVar        = regexp.MustCompile(`(?i)var\s+maccms\s*=\s*(\{.*?\})\s*;`)
	maccmsPathField        = regexp.MustCompile(`(?i)"path"\s*:\s*"([^"]*)"`)
	maccmsIframeSrc        = regexp.MustCompile(`(?i)iframe[^>]*src=["'](https?://[^"'\s]+)["']`)
	maccmsVideoURLVar      = regexp.MustCompile(`(?i)var\s+video_url\s*=\s*['"]([^'"]+)['"]`)
	maccmsPlayerFrom       = regexp.MustCompile(`(?i)"from"\s*:\s*"([A-Za-z0-9_]+)"`)
)

// resolveMaccmsCloudParse 处理播放页给出非 http 加密 url 的场景：
// 按 from 字段定位 /static/player/<from>.js，取出 iframe 解析接口地址，
// 请求后从返回页面提取 m3u8。XBPQ 规则源播放页命中密文时兜底调用。
func (d *Downloader) resolveMaccmsCloudParse(ctx context.Context, body, encrypted, pageURL string) string {
	if encrypted == "" || !strings.Contains(pageURL, "http") {
		return ""
	}
	parsed, err := url.Parse(pageURL)
	if err != nil || parsed.Host == "" {
		return ""
	}
	siteBase := parsed.Scheme + "://" + parsed.Host
	from := ""
	if matches := maccmsPlayerFrom.FindStringSubmatch(body); len(matches) > 1 {
		from = matches[1]
	}
	playerDir := "/static/player/"
	if matches := maccmsPlayerScriptPath.FindStringSubmatch(body); len(matches) > 1 {
		playerDir = matches[1]
	} else if matches := maccmsMaccmsVar.FindStringSubmatch(body); len(matches) > 1 {
		if inner := maccmsPathField.FindStringSubmatch(matches[1]); len(inner) > 1 && strings.TrimSpace(inner[1]) != "" {
			playerDir = strings.TrimRight(inner[1], "/") + "/static/player/"
		}
	}
	var scripts []string
	if from != "" {
		scripts = append(scripts, siteBase+playerDir+from+".js")
	}
	scripts = append(scripts, siteBase+"/static/player/m3u8.js", siteBase+"/static/player/mac.js")
	referer := pageURL
	var parseBase string
	for _, script := range scripts {
		content, err := d.fetchProviderText(ctx, script, referer)
		if err != nil || content == "" || len(content) > 512*1024 {
			continue
		}
		if matches := maccmsIframeSrc.FindStringSubmatch(content); len(matches) > 1 {
			candidate := strings.TrimSpace(matches[1])
			if strings.Contains(candidate, "?") {
				parseBase = candidate
			} else {
				parseBase = candidate + "?url="
			}
			break
		}
	}
	if parseBase == "" {
		return ""
	}
	endpoint := parseBase + encrypted
	if !strings.HasPrefix(endpoint, "http") {
		return ""
	}
	response, err := d.fetchProviderText(ctx, endpoint, referer)
	if err != nil {
		return ""
	}
	if matches := maccmsVideoURLVar.FindStringSubmatch(response); len(matches) > 1 {
		if strings.HasPrefix(strings.ToLower(matches[1]), "http") {
			return matches[1]
		}
	}
	if matches := regexp.MustCompile(`(?i)(https?://[^\s"'<>]+\.m3u8[^\s"'<>]*)`).FindStringSubmatch(response); len(matches) > 1 {
		return matches[1]
	}
	return ""
}
