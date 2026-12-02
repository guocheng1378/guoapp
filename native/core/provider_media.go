package core

import (
	rustNetMisc "rust-anything.local/portapi_net_misc_rs"

	"context"
	"duanjuapp/native/provider"
	"errors"
	"fmt"
	"net/url"
	"strings"
	"sync"
	"time"
)

// providerHostsHot 是 providerHosts 的包级热更覆盖表（远程配置 sourceConfig
// 的 providerHosts 键，经 applySourceConfig 校验后由 setProviderHosts 写入）。
// Downloader 实例内的 providerHosts 是运行时状态（候选线路探测成功后核心还会
// 回写实测可用域名，最后写入者获胜），所以热更既写透现有引擎、也播种进包级表，
// 让之后新建的引擎带上最新覆盖。
var (
	providerHostsHotMu sync.RWMutex
	providerHostsHot   map[string]string
)

// setProviderHosts 热更通用源站域名覆盖表（调用方负责校验；nil 表示清空覆盖）。
// 值已由 applySourceConfig 规范化为无尾斜杠根地址。
func setProviderHosts(hosts map[string]string) {
	providerHostsHotMu.Lock()
	providerHostsHot = cloneProviderHosts(hosts)
	snapshot := cloneProviderHosts(providerHostsHot)
	providerHostsHotMu.Unlock()
	persistProviderHosts(snapshot)
	nativeState.Lock()
	engine := nativeState.engine
	nativeState.Unlock()
	if engine == nil || engine.downloader == nil {
		return
	}
	downloader := engine.downloader
	downloader.providerMu.Lock()
	downloader.providerHosts = cloneProviderHosts(hosts)
	downloader.providerMu.Unlock()
}

// providerHostsSeed 快照包级覆盖表，供新建引擎播种。
func providerHostsSeed() map[string]string {
	providerHostsHotMu.RLock()
	defer providerHostsHotMu.RUnlock()
	return cloneProviderHosts(providerHostsHot)
}

// cloneProviderHosts 复制覆盖表，避免包级表与引擎运行时状态共享底层存储。
func cloneProviderHosts(hosts map[string]string) map[string]string {
	if len(hosts) == 0 {
		return map[string]string{}
	}
	out := make(map[string]string, len(hosts))
	for source, host := range hosts {
		out[source] = host
	}
	return out
}

// providerHostOverride 读取指定源的热更/优选域名覆盖（providerMu 保护）。
func (d *Downloader) providerHostOverride(source string) string {
	d.providerMu.Lock()
	host := d.providerHosts[source]
	d.providerMu.Unlock()
	return host
}

type providerMedia struct {
	credentials *providerMediaCredentials
	URL         string
	Label       string
	Referer     string
	Duration    time.Duration
	Playlist    string
	HLSKey      []byte
	CENCKey     []byte
	Quality     int
	Variants    []providerMedia
	// Official 标记该线路来自站源官方票据（目前只有真果·鉴有官方线）。
	// 播放器线路面板按它把官方源与第三方源分开：官方线平铺、第三方折叠。
	Official bool
}

// providerMediaReferer 兜底 Referer：取本次实际命中的 host（媒体地址所在域）。
//
// 站源配置里的 base 只是「默认入口」：优选域名与两跳回退都会让真实请求落到
// 另一个 host 上，沿用 base 当 Referer 会被防盗链判成跨站引用。这里只在
// 兜底路径（章节没有自带 Referer）使用媒体地址自身的来源；自带 Referer 的
// 站源（maccms 族：和合/星果/番茄/猫果/雅果等）行为完全不变。
func providerMediaReferer(mediaURL, fallback string) string {
	// 已切 Rust（portapi-net-misc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetMisc.PortProviderMediaReferer(mediaURL, fallback)
}

func (d *Downloader) providerBaseURL(source string) string {
	source = canonicalProviderSource(source)
	// 远程 providerHosts 与运行时学到的域名对所有源生效。此前只有 default 分支读覆盖，
	// 导致 hongguo/huangdou/huangju/yeguo/huangguoai 的覆盖配置被静默忽略（死配置）。
	if override := d.providerHostOverride(source); override != "" {
		return strings.TrimRight(override, "/")
	}
	var configured, fallback string
	switch source {
	case sourceHuangguoAI:
		configured, fallback = d.cfg.HuangguoAIURL, huangguoAIBaseURL
	case sourceHuangdou:
		configured, fallback = d.cfg.HuangdouURL, ""
	case sourceHongguo:
		configured, fallback = d.cfg.HongguoURL, ""
	case sourceHuangju:
		configured, fallback = d.cfg.HuangjuURL, ""
	case sourceYeguo:
		configured, fallback = d.cfg.YeguoURL, ""
	case sourceHeitao:
		configured, fallback = d.cfg.HeitaoURL, ""
	case sourceJinguoduanju:
		configured, fallback = d.cfg.JinguoDuanjuURL, ""
	case sourceBeabox:
		configured, fallback = d.cfg.BeaboxURL, ""
	default:
		// duanju 族只能在 default 分支识别：这些源同时也注册在 provider 规格表里，
		// 提前判定会把 hongguo/huangdou 等内置源一并当成 duanju 族并绕过 cfg 注入。
		if spec, found := duanjuSourceSpecFor(source); found {
			return d.duanjuBaseURL(spec.ID)
		}
		fallback = "https://d2pypzndaqisk.cloudfront.net"
	}
	return strings.TrimRight(firstNonEmpty(configured, fallback), "/")
}

func providerSourceForURL(raw string) string {
	// 已切 Rust（portapi-net-misc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetMisc.PortProviderSourceForURL(raw)
}

// providerSourceFromOverrides 用热更/学到的覆盖表反查 URL 属于哪个源。
// URL 已是覆盖后的新域时 provider.ForHost 认不出来，而覆盖表本身就是
// 「源 → 新域」的映射，据此仍能定位源，避免丢掉该源的镜像候选链。
func (d *Downloader) providerSourceFromOverrides(raw string) string {
	parsed, err := url.Parse(raw)
	if err != nil {
		return ""
	}
	host := strings.ToLower(parsed.Hostname())
	if host == "" {
		return ""
	}
	d.providerMu.Lock()
	defer d.providerMu.Unlock()
	for source, override := range d.providerHosts {
		overridden, err := url.Parse(override)
		if err != nil || overridden.Host == "" {
			continue
		}
		if strings.ToLower(overridden.Hostname()) == host {
			return canonicalProviderSource(source)
		}
	}
	return ""
}

func (d *Downloader) providerURLCandidates(raw string) []string {
	source := providerSourceForURL(raw)
	if source == "" {
		source = d.providerSourceFromOverrides(raw)
	}
	if source == "" || source == sourceHuangju || source == sourceYeguo || isDuanjuProviderSource(source) {
		return []string{raw}
	}
	parsed, err := url.Parse(raw)
	if err != nil {
		return []string{raw}
	}
	preferred := d.providerHostOverride(source)
	var candidates []string
	seen := map[string]bool{}
	add := func(candidate string) {
		if candidate != "" && !seen[candidate] {
			seen[candidate] = true
			candidates = append(candidates, candidate)
		}
	}
	add(rehostProviderURL(parsed, preferred))
	// 主域排在镜像之后：huangguoai.com 当前半死（间歇超时），
	// 一次超时会拖慢整个 resolve 链路，只在镜像全部失败时兜底。
	add(rehostProviderURL(parsed, d.providerBaseURL(source)))
	return candidates
}

func (d *Downloader) resolveProviderMedia(ctx context.Context, task Task) (providerMedia, error) {
	chapter := task.Chapter
	chapter.Source = canonicalProviderSource(chapter.Source)
	if chapter.Source == "" {
		chapter.Source = sourceFromDramaID(task.DramaID)
	}
	if chapter.Source == sourceCloudFront {
		// 黄果旧版：模块 1.0.25 起自带推广识别/多 CDN 换线/换会话重扫，
		// 内置旧实现没有任何防御，会把站点下发的推广列表照单全收
		// （2361 实测仍播推广的根因：这里直接截胡，模块逻辑全是死代码）。
		// 模块已安装时优先走模块；模块判定推广时不回落（内置实现会照单
		// 收下推广列表，等于白检测）；其余失败回落内置实现保底不黑屏。
		if resolver, ok := duanjuSourceFor(d, sourceCloudFront).(provider.MediaResolver); ok {
			media, err := resolver.ResolveMedia(ctx, d.host(), task)
			if err == nil {
				return providerMediaFromResolved(media), nil
			}
			if strings.Contains(err.Error(), "推广视频") || strings.Contains(err.Error(), "推广特征") {
				return providerMedia{}, err
			}
		}
		return d.resolveLegacyMedia(ctx, task)
	}
	// 红果模块详情返回的是 hongguo-cenc:// 协议地址，必须由模块 resolveMedia
	// 解出真实播放地址（内置 resolveHongguoMedia 已随第 64 单元迁移删除）。
	// 必须放在 duanju 分派之前：红果模块清单没声明 family，注册时默认归入
	// duanju 族，先命中下面的分支就会拿 cenc 地址走网页解析，必然报
	// 「未返回有效播放地址」。模块未安装或取流失败时报可操作错误；
	// 非 cenc 直链（模块直出 http 地址）保持原路径。
	if chapter.Source == sourceHongguo && strings.HasPrefix(chapter.VideoURL, "hongguo-cenc://") {
		if resolver, ok := duanjuSourceFor(d, sourceHongguo).(provider.MediaResolver); ok {
			media, err := resolver.ResolveMedia(ctx, d.host(), task)
			if err != nil {
				return providerMedia{}, fmt.Errorf("红果取流失败: %w", err)
			}
			return providerMediaFromResolved(media), nil
		}
		return providerMedia{}, errors.New("红果需安装在线模块后才能播放，请到模块商店安装或更新")
	}
	if isDuanjuProviderSource(chapter.Source) {
		if chapter.Source == sourceDongpiandi {
			// 真果·鉴：JS 模块接管时优先走模块的 resolveMedia（官方票据兑换/
			// 线路解析全在模块 JS 里）；模块未接管或取流失败时回落内置 Go
			// 实现（存活验证与实测换线），保证核心源永不因模块故障黑屏。
			if resolver, ok := duanjuSourceFor(d, sourceDongpiandi).(provider.MediaResolver); ok {
				if media, err := resolver.ResolveMedia(ctx, d.host(), task); err == nil {
					return providerMediaFromResolved(media), nil
				}
			}
		}
		return d.resolveDuanjuMedia(ctx, task)
	}
	// 2026-10-20：黄果AI 分集页真实形态是 /video/{id}/ep-{N}/（活页，自带
	// 该集地址）；「PageURL 为空」的旧任务才需要整合集刷新重建。
	if chapter.PageURL == "" && chapter.Source == sourceHuangguoAI {
		if source, sourceID, valid := splitProviderDramaID(task.DramaID); valid {
			_, chapters, err := d.GetHuangguoChapters(ctx, source, sourceID)
			if err != nil {
				return providerMedia{}, fmt.Errorf("刷新旧任务播放地址失败: %w", err)
			}
			matched := false
			for _, fresh := range chapters {
				if fresh.ID == chapter.ID {
					chapter = fresh
					matched = true
					break
				}
			}
			if !matched {
				return providerMedia{}, fmt.Errorf("原章节已变化，请更新该合集后重新下载")
			}
		}
	}
	media := providerMedia{URL: chapter.VideoURL, Referer: firstNonEmpty(chapter.Referer, providerMediaReferer(chapter.VideoURL, d.providerBaseURL(chapter.Source)+"/"))}
	// 黄果 AI 播放地址改由 /api/edge/request → POST /api/videos/{id}/episodes/{ep}/playback
	// 按集取（streams.main）；站点 2026-11 起 GET play 的 video_url 恒为空。
	// 地址落在第三方 CDN，Referer 用媒体自身来源，避免沿用站源 base 被防盗链判跨站。
	// （该分支随第 64 单元迁移误删，这里恢复。）
	if chapter.Source == sourceHuangguoAI {
		_, sourceID, valid := splitProviderDramaID(task.DramaID)
		if !valid {
			return providerMedia{}, fmt.Errorf("黄果剧集信息无效")
		}
		address, err := d.fetchHuangguoAIPlayURL(ctx, sourceID, chapterEpisodeNumber(chapter, task.Index))
		if err != nil {
			return providerMedia{}, err
		}
		media.URL = address
		media.Referer = providerMediaReferer(address, d.providerBaseURL(sourceHuangguoAI)+"/")
	}
	if !isProviderHTTPMediaURL(media.URL) {
		return providerMedia{}, fmt.Errorf("%s 未返回有效播放地址，请刷新章节或确认站点访问权限", chapter.Source)
	}
	parsed, _ := url.Parse(media.URL)
	if strings.HasSuffix(strings.ToLower(parsed.Path), ".m3u8") {
		playlist, finalURL, err := d.fetchMediaPlaylist(ctx, media.URL, media.Referer)
		if err != nil {
			return providerMedia{}, fmt.Errorf("获取播放列表失败: %w", err)
		}
		if !strings.HasPrefix(strings.TrimSpace(strings.TrimPrefix(playlist, "\ufeff")), "#EXTM3U") {
			return providerMedia{}, fmt.Errorf("站点未返回有效 M3U8，可能需要登录或链接已失效")
		}
		if duration := m3u8Duration(playlist); duration > 0 {
			media.Duration = duration
		}
		media.Playlist = playlist
		media.URL = finalURL
	}
	return media, nil
}
