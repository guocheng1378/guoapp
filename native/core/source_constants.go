package core

import (
	rustDuanju "rust-anything.local/portapi_duanju_rs"
	rustMiscSmall3 "rust-anything.local/portapi_misc_small3_rs"

	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"

	"net/url"
	"regexp"
	"strconv"
	"sort"
	"strings"
	"sync"

	"duanjuapp/native/provider"
)

// 站源 ID 常量：站源实现已由在线 JS 模块提供，核心层保留常量供
// 榜单/缓存/模块覆盖等运行时引用。
const (
	sourceHuangguoAI   = provider.SourceHuangguoAI
	sourceHuangdou     = provider.SourceHuangdou
	sourceHongguo      = provider.SourceHongguo
	sourceHuangju      = provider.SourceHuangju
	sourceYeguo        = provider.SourceYeguo
	sourceCloudFront   = provider.SourceCloudFront
	sourceHeitao       = provider.SourceHeitao
	sourceHanxiaoquan  = provider.SourceHanxiaoquan
	sourceJinguoduanju = provider.SourceJinguoduanju
	sourceBeabox       = provider.SourceBeabox

	providerMaxBodyBytes = 20 * 1024 * 1024
	providerTimeout      = provider.Timeout

	// huangguoAIBaseURL 黄果 AI 站点兜底根地址：历史缓存封面 Referer 与
	// 媒体候选链仍引用（实现已删，域名保留为常量）。
	huangguoAIBaseURL = "https://www.agdkczeyx.cc"
)

type duanjuSourceSpec = provider.Spec

const (
	sourceYaguo            = provider.SourceYaguo
	sourceMaoguo           = provider.SourceMaoguo
	sourceFanguo           = provider.SourceFanguo
	sourceHeguo            = provider.SourceHeguo
	sourceXingguo          = provider.SourceXingguo
	sourceHuaguo           = provider.SourceHuaguo
	sourceWangguo          = provider.SourceWangguo
	sourceFaguo            = provider.SourceFaguo
	sourceWuguo            = provider.SourceWuguo
	sourceYingshigongchang = provider.SourceYingshigongchang
	sourceShandian         = provider.SourceShandian
	sourceHongniu          = provider.SourceHongniu
	source360zy            = provider.Source360ZY
	sourceModu             = provider.SourceModu
	sourceDytt             = provider.SourceDytt
	sourceNiuniu           = provider.SourceNiuniuZY
	sourceWsyzy            = provider.SourceWsyzy
	sourceDongpiandi       = provider.SourceDongpiandi

	duanjuMaxBodyBytes = provider.MaxBodyBytes
	duanjuUserAgent    = provider.UserAgent
)

const huangjuNewestCategory = "@new"

type duanjuCategory struct {
	ID   string
	Name string
}

// duanjuStaticCategories：短剧族内置源的静态分类表（界面口径与自定义源引擎用）。
var duanjuStaticCategories = map[string][]duanjuCategory{
	sourceYaguo: {
		{ID: "1", Name: "剧场"},
		{ID: "9", Name: "榜单"},
	},
	sourceMaoguo: {
		{ID: "0", Name: "推荐"},
	},
	sourceFanguo: {
		{ID: "都市", Name: "都市"},
		{ID: "甜宠", Name: "甜宠"},
		{ID: "逆袭", Name: "逆袭"},
		{ID: "战神", Name: "战神"},
		{ID: "古装", Name: "古装"},
		{ID: "穿越", Name: "穿越"},
		{ID: "萌宝", Name: "萌宝"},
	},
	sourceXingguo: {
		{ID: "1287", Name: "推荐一"},
		{ID: "1288", Name: "推荐二"},
		{ID: "1289", Name: "推荐三"},
		{ID: "1290", Name: "推荐四"},
		{ID: "1291", Name: "推荐五"},
	},
	sourceHeguo: {
		{ID: "462", Name: "甜宠"},
		{ID: "1102", Name: "古装仙侠"},
		{ID: "1145", Name: "现代言情"},
		{ID: "1170", Name: "青春"},
		{ID: "585", Name: "豪门恩怨"},
		{ID: "417-464", Name: "逆袭"},
		{ID: "439-465", Name: "重生"},
		{ID: "1159", Name: "系统"},
		{ID: "1147", Name: "总裁"},
		{ID: "943", Name: "职场商战"},
	},
	sourceHuaguo: {
		{ID: "27", Name: "短剧"},
	},
}

func isDuanjuProviderSource(source string) bool {
	return provider.DuanjuSource(source)
}

// 剧集 ID 与源归一的通用包装（原定义随站源实现删除，核心运行时仍使用）。
func splitProviderDramaID(id string) (source, sourceID string, ok bool) {
	return provider.SplitDramaID(id)
}

func canonicalProviderSource(source string) string {
	return provider.Canonical(source)
}

func providerDramaID(source, id string) string {
	return provider.DramaID(source, id)
}

// validDuanjuCategory 校验短剧族分类 id（自定义源引擎与模块覆盖共用）。
func validDuanjuCategory(source, category string) bool {
	if category == "" {
		return true
	}
	if len(category) > 128 || strings.ContainsAny(category, "|/\\\x00\r\n") {
		return false
	}
	switch canonicalProviderSource(source) {
	case sourceHeguo, sourceXingguo, sourceYaguo, sourceMaoguo:
		return webProviderNumericID.MatchString(strings.SplitN(category, "-", 2)[0])
	case sourceFanguo:
		return true
	default:
		return true
	}
}

// fetchDuanjuCategories 走注册表适配器读分类（maccmsapi 自定义源仍可用）。
func (d *Downloader) fetchDuanjuCategories(ctx context.Context, source string) ([]nativeCategory, error) {
	source = canonicalProviderSource(source)
	if !isDuanjuProviderSource(source) {
		return nil, errors.New("该站源不支持分类读取")
	}
	cataloguer, ok := duanjuSourceFor(d, source).(provider.Cataloguer)
	if !ok {
		return nil, errors.New("该站源暂未提供分类")
	}
	return cataloguer.Categories(ctx, d.host())
}

func isProviderHTTPMediaURL(raw string) bool {
	return provider.HTTPMediaURL(raw)
}

func firstNonEmpty(values ...string) string {
	for _, value := range values {
		if value != "" {
			return value
		}
	}
	return ""
}

func isHuangguoProviderSource(source string) bool {
	spec, found := provider.SpecOf(source)
	if !found {
		return false
	}
	return spec.Family == provider.FamilyHuangguo || spec.Family == provider.FamilyDuanju
}

// 站源热更配置：站源实现已删，热更入口保留为空操作（远程配置仍可下发，
// 但不再有内置实现可切换），避免配置链路报未定义。
var (
	huangguoAIMirrorsMu     sync.RWMutex
	huangguoAIBaseMirrors   []string
	huangjuConfigMu         sync.RWMutex
	huangjuAPIBaseURLHot    string
	dongpiandiConfigMu      sync.RWMutex
	dongpiandiBaseURLHotVal string
)

func huangguoAIMirrorList() []string {
	huangguoAIMirrorsMu.RLock()
	defer huangguoAIMirrorsMu.RUnlock()
	out := make([]string, len(huangguoAIBaseMirrors))
	copy(out, huangguoAIBaseMirrors)
	return out
}

func setHuangguoAIMirrors(mirrors []string) {
	huangguoAIMirrorsMu.Lock()
	defer huangguoAIMirrorsMu.Unlock()
	huangguoAIBaseMirrors = mirrors
}

func setHuangjuAPIBase(base string) {
	huangjuConfigMu.Lock()
	defer huangjuConfigMu.Unlock()
	huangjuAPIBaseURLHot = base
}

func dongpiandiBaseURL() string {
	dongpiandiConfigMu.RLock()
	defer dongpiandiConfigMu.RUnlock()
	return dongpiandiBaseURLHotVal
}

func setDongpiandiBaseURL(base string) {
	dongpiandiConfigMu.Lock()
	defer dongpiandiConfigMu.Unlock()
	dongpiandiBaseURLHotVal = base
}

func duanjuSourceSpecFor(source string) (duanjuSourceSpec, bool) {
	return provider.SpecOf(source)
}

func duanjuSourceName(source string) string {
	if spec, found := provider.SpecOf(source); found && spec.Name != "" {
		return spec.Name
	}
	return canonicalProviderSource(source)
}

// GetHuangguoChapters 按源取章节数：站源实现已删，黄果族走注册表适配器
//（maccmsapi 自定义源仍可用），黄果 AI 走 /api/edge/request 接口（已恢复），
// 其余源报不支持。
func (d *Downloader) GetHuangguoChapters(ctx context.Context, source, sourceID string) (string, []Chapter, error) {
	if isDuanjuProviderSource(source) {
		drama, chapters, err := d.fetchDuanjuDetail(ctx, source, sourceID)
		return drama.DisplayTitle(), chapters, err
	}
	if source == sourceHuangguoAI {
		drama, chapters, err := d.fetchHuangguoAIAPIDetail(ctx, sourceID)
		return drama.DisplayTitle(), chapters, err
	}
	return "", nil, errors.New("该站源暂未接入章节数")
}

// fetchProviderText 拉取站源文本（通用 HTTP 客户端包装）。
func (d *Downloader) fetchProviderText(ctx context.Context, rawURL, referer string) (string, error) {
	return d.fetchProviderRequest(ctx, rawURL, referer, nil)
}

// duanjuBaseURL 返回源当前生效根地址（宿主覆盖优先，spec 兜底）。
func (d *Downloader) duanjuBaseURL(source string) string {
	spec, found := duanjuSourceSpecFor(source)
	if !found {
		return ""
	}
	if configured := d.providerHostOverride(canonicalProviderSource(source)); configured != "" {
		return strings.TrimRight(configured, "/")
	}
	return strings.TrimRight(spec.Base, "/")
}

func duanjuAbsolute(base, reference string) string {
	return provider.Absolute(base, reference)
}

func duanjuQueryEscape(value string) string{
	// 已切 Rust（portapi-duanju-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDuanju.PortDuanjuQueryEscape(value)
}

// resolveProviderURL 解析站源返回的相对地址（补协议、转绝对地址）。
func resolveProviderURL(baseURL, ref string) string{
	// 已切 Rust（portapi-misc-small3-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMiscSmall3.PortResolveProviderURL(baseURL, ref)
}

func providerChapterID(source, sourceID, chapterKey string) string {
	return provider.ChapterID(source, sourceID, chapterKey)
}

var reEpisodeNumber = regexp.MustCompile(`(?i)(?:第\s*0*(\d+)\s*(?:集|话|期)|(?:更新至|共|全)\s*0*(\d+)\s*(?:集|话|期)|(?:episode|ep)\s*#?\s*0*(\d+))`)

func episodeIndex(s string, fallback int) int {
	if m := reEpisodeNumber.FindStringSubmatch(s); len(m) > 1 {
		for _, group := range m[1:] {
			if group == "" {
				continue
			}
			if n, err := strconv.Atoi(group); err == nil && n > 0 {
				return n
			}
		}
	}
	return fallback
}

func rawEpisode(n int) json.RawMessage {
	if n <= 0 {
		n = 1
	}
	return json.RawMessage(strconv.Itoa(n))
}

func mapString(m map[string]any, keys ...string) string {
	for _, key := range keys {
		if v, ok := m[key]; ok {
			switch x := v.(type) {
			case string:
				if text := strings.TrimSpace(x); text != "" {
					return text
				}
			case bool:
				return strconv.FormatBool(x)
			case float64:
				if x == float64(int64(x)) {
					return strconv.FormatInt(int64(x), 10)
				}
				return strconv.FormatFloat(x, 'f', -1, 64)
			case int:
				return strconv.Itoa(x)
			case json.Number:
				return x.String()
			}
		}
	}
	return ""
}

func mapStringSlice(m map[string]any, keys ...string) []string {
	seen := map[string]bool{}
	var out []string
	add := func(s string) {
		s = strings.TrimSpace(s)
		if s != "" && !seen[s] {
			seen[s] = true
			out = append(out, s)
		}
	}
	for _, key := range keys {
		v, ok := m[key]
		if !ok {
			continue
		}
		switch x := v.(type) {
		case string:
			for _, part := range strings.FieldsFunc(x, func(r rune) bool { return r == ',' || r == '/' || r == '，' || r == '、' }) {
				add(part)
			}
		case []any:
			for _, item := range x {
				add(fmt.Sprint(item))
			}
		}
	}
	return out
}

func chapterEpisodeNumber(ch Chapter, fallback int) int {
	if len(ch.CurrentEpisode) > 0 && string(ch.CurrentEpisode) != "null" {
		var n int
		if err := json.Unmarshal(ch.CurrentEpisode, &n); err == nil && n > 0 {
			return n
		}
		var s string
		if err := json.Unmarshal(ch.CurrentEpisode, &s); err == nil {
			return episodeIndex(s, fallback)
		}
	}
	return episodeIndex(ch.Title, fallback)
}

func sortProviderChapters(chapters []Chapter) {
	sort.SliceStable(chapters, func(i, j int) bool {
		ei := chapterEpisodeNumber(chapters[i], i+1)
		ej := chapterEpisodeNumber(chapters[j], j+1)
		if ei != ej {
			return ei < ej
		}
		return chapters[i].ID < chapters[j].ID
	})
}

func randomHex(n int) string {
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		return ""
	}
	return hex.EncodeToString(b)
}

func rehostProviderURL(u *url.URL, mirror string) string {
	// 已切 Rust（portapi-misc-small3-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustMiscSmall3.PortRehostProviderURL(u.String(), mirror)
	if strings.HasPrefix(out, "ERR:") {
		return ""
	}
	return out
}
