package core

import (
	"context"
	"encoding/base64"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"
)

type nativeHealthStep struct {
	Name       string `json:"name"`
	State      string `json:"state"`
	Message    string `json:"message"`
	Host       string `json:"host,omitempty"`
	HTTPStatus int    `json:"httpStatus,omitempty"`
	ElapsedMS  int64  `json:"elapsedMs"`
	CFRay      string `json:"cfRay,omitempty"`
}

type nativeSourceHealth struct {
	CheckedAt time.Time          `json:"checkedAt"`
	State     string             `json:"state"`
	Sample    string             `json:"sample"`
	Steps     []nativeHealthStep `json:"steps"`
}

type sourceResponseTrace struct {
	mu   sync.Mutex
	last nativeHealthStep
	// sentCount 记录已进入发送阶段的请求个数；lastSentHost 与
	// awaitingResponse 描述最近一次发送——诊断靠它们区分「请求没发出去」
	// 和「发出去了但没等到响应」（2026-11-30 检测永久转圈排查补的盲区）。
	sentCount        int
	lastSentHost     string
	awaitingResponse bool
}

type sourceTraceKey struct{}

func observeSourceResponse(ctx context.Context, response *http.Response) {
	trace, _ := ctx.Value(sourceTraceKey{}).(*sourceResponseTrace)
	if trace == nil || response == nil {
		return
	}
	step := nativeHealthStep{HTTPStatus: response.StatusCode, CFRay: truncate(response.Header.Get("Cf-Ray"), 128)}
	if response.Request != nil && response.Request.URL != nil {
		step.Host = response.Request.URL.Hostname()
	}
	trace.mu.Lock()
	trace.last = step
	trace.awaitingResponse = false
	trace.mu.Unlock()
}

// traceRequestSent 在请求真正进入发送阶段前登记：只有走到 client.Do
// 前才算「已发出」，排队与锁等待不算。
func traceRequestSent(ctx context.Context, request *http.Request) {
	trace, _ := ctx.Value(sourceTraceKey{}).(*sourceResponseTrace)
	if trace == nil || request == nil || request.URL == nil {
		return
	}
	trace.mu.Lock()
	trace.sentCount++
	trace.lastSentHost = request.URL.Hostname()
	trace.awaitingResponse = true
	trace.mu.Unlock()
}

func (engine *nativeEngine) checkSource(ctx context.Context, source string, selected nativeDrama, playback bool) error {
	report := nativeSourceHealth{CheckedAt: time.Now(), State: "checking", Steps: []nativeHealthStep{}}
	trace := &sourceResponseTrace{}
	ctx = context.WithValue(ctx, sourceTraceKey{}, trace)
	// 健康诊断不受「仅官方线路」播放偏好影响：诊断要反映站源本身是否可达，
	// 样本剧恰好没有官方线（或票据兑换失败）时，不能把健康的站源误判成
	// 失败——用户看到的正是站源管理页「未返回有效播放地址」。
	ctx = context.WithValue(ctx, officialOnlyBypassKey{}, true)
	publish := func() {
		copy := report
		copy.Steps = append([]nativeHealthStep{}, report.Steps...)
		engine.changeSourceRecord(source, func(record *nativeSourceRecord) { record.Health = &copy })
	}
	var failure error
	defer func() {
		report.CheckedAt = time.Now()
		if failure != nil {
			report.State = "failed"
		} else if playback {
			report.State = "ok"
		} else {
			report.State = "catalogOnly"
		}
		publish()
	}()
	// recordStep 记录一步诊断。gating=true 的步骤失败会把整个检测判失败
	// （播放链路）；gating=false 的观察步骤只展示失败原因，不影响整体判定
	// ——弹幕等附加能力挂了，播放本身仍是健康的，不该让站源显示「检测未通过」。
	// 检测总步数按站源形态动态计算：模块站源多「模块能力/设备身份」两步，
	// 接了弹幕再加「弹幕」一步；所有站源都有「传输指纹/下载链路」两个观察项。
	// 进度条按这个数展示，步数与实际执行保持一致。
	healthTotalSteps := 7 // 入口/分集/播放地址/密钥/媒体 + 传输指纹 + 下载链路
	healthManifest := moduleManifestForSource(source)
	if healthManifest != nil {
		healthTotalSteps += 2
		if moduleSupportsDanmaku(source) {
			healthTotalSteps++
		}
	}
	recordStep := func(name string, action func() (string, error), gating bool) bool {
		engine.changeSourceRecord(source, func(record *nativeSourceRecord) {
			record.Stage, record.Completed = name, len(report.Steps)
			record.Total = 1
			if playback {
				record.Total = healthTotalSteps
			}
		})
		trace.mu.Lock()
		trace.last = nativeHealthStep{}
		sentAtStepStart := trace.sentCount
		trace.mu.Unlock()
		start := time.Now()
		message, err := action()
		trace.mu.Lock()
		step := trace.last
		sentInStep, lastHost, awaiting := trace.sentCount-sentAtStepStart, trace.lastSentHost, trace.awaitingResponse
		trace.mu.Unlock()
		step.Name, step.State, step.Message, step.ElapsedMS = name, "ok", message, time.Since(start).Milliseconds()
		if err != nil {
			if gating {
				failure = err
			}
			// 检测详情直接展示给用户：底层网络报错（Get "…": dial tcp: …）
			// 直出英文没有指导意义，翻译成可操作的中文；识别不了的保留原文。
			step.State, step.Message = "failed", friendlyErrorText(err)
			// 补「请求发没发出去」的判据：没发出去说明卡在本应用内部
			// （排队/锁等待）；发了没响应说明卡在站点侧。
			switch {
			case sentInStep == 0:
				step.Message += "（没有发出任何请求，卡在本应用内部）"
			case awaiting:
				step.Message += fmt.Sprintf("（请求已发往 %s，但未收到响应）", lastHost)
			}
			var backoff *requestBackoff
			if errors.As(err, &backoff) {
				step.HTTPStatus, step.Host = backoff.status, backoff.host
			}
		}
		report.Steps = append(report.Steps, step)
		publish()
		return err == nil
	}
	run := func(name string, action func() (string, error)) bool {
		return recordStep(name, action, true)
	}
	// observe 观察步骤：只记录与展示，失败不改变整体检测状态。
	observe := func(name string, action func() (string, error)) {
		recordStep(name, action, false)
	}
	var page nativeCatalogResult
	if !run("入口与目录", func() (string, error) {
		var err error
		page, err = engine.nativeCatalog(ctx, nativeInput{Source: source, Page: 1, Force: true})
		// 目录拿到剧集但附带警告（部分请求失败、发现页照常展示内容）时，
		// 检测不该整体判失败——那会让「检测未通过」与「发现页能刷」看似
		// 矛盾。警告附在成功文案里提示；一条剧集都拿不到才判失败。
		if err == nil && page.Warning != "" && len(page.Items) > 0 {
			return fmt.Sprintf("已解析 %d 部剧；站点提示：%s", len(page.Items), truncate(page.Warning, 120)), nil
		}
		if err == nil && page.Warning != "" {
			err = errors.New(page.Warning)
		}
		if err == nil && len(page.Items) == 0 {
			err = errors.New("入口可达，但没有解析到有效剧集")
		}
		return fmt.Sprintf("已解析 %d 部剧", len(page.Items)), err
	}) || !playback {
		return failure
	}
	drama := selected
	if drama.ID == "" {
		drama = page.Items[0]
		for _, item := range page.Items {
			if item.VIP == nil || !*item.VIP {
				drama = item
				break
			}
		}
	}
	report.Sample = drama.Title
	var chapter Chapter
	if !run("分集目录", func() (string, error) {
		_, id, _ := splitProviderDramaID(drama.ID)
		_, chapters, err := engine.downloader.GetHuangguoChapters(ctx, source, id)
		if err != nil {
			return "", err
		}
		for _, item := range chapters {
			if !item.VIP {
				chapter = item
				return fmt.Sprintf("%d 集，检测第 %s 集", len(chapters), item.EpisodeString(1)), nil
			}
		}
		return "", errors.New("没有可用于检测的免费分集")
	}) {
		return failure
	}
	var media providerMedia
	var keyURL, segmentURL string
	if !run("播放地址与播放列表", func() (string, error) {
		var err error
		media, err = engine.downloader.resolveProviderMedia(ctx, Task{DramaID: drama.ID, Chapter: chapter, Index: 1})
		if err != nil {
			return "", err
		}
		ctx = providerMediaContext(ctx, media.credentials)
		keyURL, segmentURL, err = engine.downloader.sourceProbeResources(ctx, media)
		return "已取得可识别的播放地址", err
	}) {
		return failure
	}
	if !run("播放密钥", func() (string, error) {
		if len(media.CENCKey) == 16 || len(media.HLSKey) == 16 {
			return "密钥长度有效", nil
		}
		if keyURL == "" {
			return "当前媒体无需额外密钥", nil
		}
		if strings.HasPrefix(keyURL, "data:") {
			_, encoded, found := strings.Cut(keyURL, ",")
			decoded, err := base64.StdEncoding.DecodeString(encoded)
			if !found || err != nil || len(decoded) != 16 {
				return "", errors.New("内嵌密钥格式无效")
			}
			return "内嵌密钥有效", nil
		}
		body, err := engine.downloader.sourceProbeBytes(ctx, keyURL, media.Referer, true)
		if err == nil && len(body) != 16 {
			err = errors.New("返回的播放密钥不是 16 字节")
		}
		return "密钥可达且长度有效", err
	}) {
		return failure
	}
	run("媒体连接", func() (string, error) {
		body, err := engine.downloader.sourceProbeBytes(ctx, segmentURL, media.Referer, false)
		if err == nil && len(body) == 0 {
			err = errors.New("媒体服务器返回空内容")
		}
		return "已读取媒体开头；实际播放效果请在播放器确认", err
	})
	// 弹幕是观察步骤：播放链路全绿但弹幕不显示时，这里单独亮出真实失败
	// 原因（接口被拒、模块未返回标识等），避免「诊断全过却没弹幕」无从排查。
	if moduleSupportsDanmaku(source) {
		observe("弹幕", func() (string, error) {
			provider, ok := moduleCapabilityProvider(canonicalProviderSource(chapter.Source)).(moduleDanmakuProvider)
			if !ok {
				// 章节未携带站源标记时回退入口站源。
				provider, ok = moduleCapabilityProvider(canonicalProviderSource(source)).(moduleDanmakuProvider)
			}
			if !ok {
				return "", errors.New("该站源未接入弹幕能力")
			}
			task := Task{DramaID: drama.ID, Chapter: chapter, Index: 1}
			series, video, ok := provider.ModuleDanmakuIDs(ctx, engine.downloader.host(), task)
			if !ok {
				return "", errors.New("模块未返回弹幕标识（本集可能不支持弹幕）")
			}
			page, err := provider.ModuleDanmaku(ctx, engine.downloader.host(), series, video, 0, 60_000)
			if err != nil {
				return "", err
			}
			if page.Total > 0 {
				return fmt.Sprintf("弹幕接口正常，本集共 %d 条", page.Total), nil
			}
			if len(page.Items) > 0 {
				return fmt.Sprintf("弹幕接口正常，返回 %d 条", len(page.Items)), nil
			}
			return "弹幕接口正常，但本集暂无弹幕", nil
		})
	}
	// 模块侧观察项：能力声明与设备身份只对模块站源有意义，内置直连站源跳过。
	// 能力声明盯的是「清单漏报」——历史上模块漏声明主能力会导致点播无反应；
	// 设备身份盯的是「烧新号」——设备会话不落盘时每次重启都注册新设备，
	// 新生儿号被弹幕等接口拒绝（110001），这两类问题播放链路都看不出来。
	if healthManifest != nil {
		observe("模块能力", func() (string, error) {
			var declared []string
			for _, item := range []struct{ name, label string }{
				{"catalog", "目录"}, {"detail", "详情"}, {"media", "媒体"},
			} {
				if healthManifest.capability(item.name) {
					declared = append(declared, item.label)
				}
			}
			summary := fmt.Sprintf("模块 %s 已声明：%s", healthManifest.Version, strings.Join(declared, "、"))
			if len(declared) < 3 {
				return "", errors.New(summary + "；缺声明的主能力会回退内置直连，点播或播放可能异常")
			}
			if moduleSupportsDanmaku(source) {
				summary += "，弹幕已接入"
			}
			return summary, nil
		})
		observe("设备身份", func() (string, error) {
			message, ok := engine.downloader.moduleDeviceStatus(healthManifest.ID)
			if !ok {
				return "", errors.New(message)
			}
			return message, nil
		})
	}
	// 传输指纹观察项：报告请求走浏览器指纹还是原生通道。站点对 Go 原生
	// TLS 指纹判爬虫直接拒绝时，这里能直接看出「指纹不对」还是「号不行」。
	observe("传输指纹", func() (string, error) {
		if healthManifest != nil && healthManifest.BrowserFingerprint {
			if trace.last.CFRay != "" {
				return "浏览器指纹传输，站点防护已放行", nil
			}
			return "浏览器指纹传输", nil
		}
		return "原生传输（模块未声明浏览器指纹）", nil
	})
	// 下载链路观察项：用下载打包流程走一遍播放列表与密钥（不下载视频分片，
	// 开销与播放列表大小成正比）。下载合并失败而播放正常时，这里单独亮原因。
	observe("下载链路", func() (string, error) {
		if engine.downloads == nil {
			return "", errors.New("下载管理不可用")
		}
		if media.Playlist == "" {
			// 直链媒体（mp4 等）不走播放列表打包，媒体连接一步已验证可达。
			return "直链媒体，无需打包下载", nil
		}
		bundle, err := engine.downloads.downloadBundle(ctx, media, 480)
		if err != nil {
			return "", err
		}
		if bundle.quality > 0 {
			return fmt.Sprintf("下载链路正常，可取 %dp 播放列表", bundle.quality), nil
		}
		return "下载链路正常", nil
	})
	engine.changeSourceRecord(source, func(record *nativeSourceRecord) { record.Completed = len(report.Steps) })
	return failure
}

func (d *Downloader) sourceProbeResources(ctx context.Context, media providerMedia) (string, string, error) {
	ctx = providerMediaContext(ctx, media.credentials)
	if media.Playlist == "" {
		return "", media.URL, nil
	}
	body, address := media.Playlist, media.URL
	for depth := 0; depth < 6; depth++ {
		lines, _, master := nativeHLSSelect(strings.Split(body, "\n"), 480)
		base, err := url.Parse(address)
		if err != nil {
			return "", "", err
		}
		resolve := func(raw string) string {
			ref, err := url.Parse(strings.TrimSpace(raw))
			if err != nil {
				return ""
			}
			return base.ResolveReference(ref).String()
		}
		key, segment := "", ""
		for _, line := range lines {
			line = strings.TrimSpace(line)
			if strings.HasPrefix(line, "#EXT-X-KEY:") {
				attributes := nativeHLSAttributes(line)
				if attributes["METHOD"] == "AES-128" {
					key = resolve(attributes["URI"])
				} else if attributes["METHOD"] != "NONE" {
					return "", "", errors.New("当前密钥格式不支持健康检测")
				}
			}
			if line != "" && !strings.HasPrefix(line, "#") {
				segment = resolve(line)
				break
			}
		}
		if !isProviderHTTPMediaURL(segment) {
			return "", "", errors.New("播放列表缺少有效媒体地址")
		}
		if !master {
			return key, segment, nil
		}
		body, address, err = d.fetchMediaPlaylist(ctx, segment, media.Referer)
		if err != nil {
			return "", "", err
		}
	}
	return "", "", errors.New("播放列表嵌套过多")
}

func (d *Downloader) sourceProbeBytes(ctx context.Context, address, referer string, key bool) ([]byte, error) {
	if !isProviderHTTPMediaURL(address) {
		return nil, errors.New("媒体地址无效")
	}
	ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, address, nil)
	if err != nil {
		return nil, err
	}
	request.Header.Set("Referer", referer)
	limit := int64(1024)
	if key {
		limit = 17
	} else {
		request.Header.Set("Range", "bytes=0-1023")
	}
	response, err := d.doMediaRequest(request)
	if err != nil {
		return nil, err
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK && response.StatusCode != http.StatusPartialContent {
		body, _ := io.ReadAll(io.LimitReader(response.Body, 64<<10))
		return nil, d.catalogResponseError(request, response, body)
	}
	contentType := strings.ToLower(response.Header.Get("Content-Type"))
	if strings.Contains(contentType, "text/html") || strings.Contains(contentType, "application/json") {
		body, _ := io.ReadAll(io.LimitReader(response.Body, 64<<10))
		if catalogResponseBlockReason(response, body) != "" {
			return nil, d.catalogResponseError(request, response, body)
		}
		return nil, errors.New("媒体接口返回了网页或错误信息")
	}
	return io.ReadAll(io.LimitReader(response.Body, limit))
}
