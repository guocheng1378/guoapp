package core

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	rustPlayback "rust-anything.local/portapi_playback_routes_rs"
	"sort"
	"strings"
	"time"
)

type nativePlaybackChoice struct {
	danmakuSource string
	danmakuSeries string
	danmakuVideo  string
	// 离线弹幕缓存文件路径：非空时弹幕接口直接切缓存（本地播放挂载）。
	danmakuID   string
	danmakuFile string
	// 社区跳过预设（真果·鉴）：片头结束秒数 / 片尾起点距结尾秒数。
	skipIntro        int
	skipOutroFromEnd int
	media            []providerMedia
	// 线路面板按需补兑需要知道当前播放的是哪一集（P0-3：起播不再同步
	// attach 线路表，改由打开面板时现场拉）。
	task          Task
	index         int
	qualities     []int
	streamSession string
	created       time.Time
	refresher     func(context.Context) (providerMedia, error)
}

func nativePlaybackChoices(media providerMedia, quality int) nativePlaybackChoice {
	// 已切 Rust（portapi-playback-routes-rs）：线路去重排序在 Rust 侧完成，但
	// providerMedia.credentials 是未导出字段，JSON 往返必丢——而流代理与播放
	// 会话都靠它携带模块签发的 Cookie/请求头，丢了会被防盗链站源判 403
	//（表现：检测全绿、实际播放失败）。这里先按 (URL, Referer, HLSKey, CENCKey)
	// 快照凭证，Rust 返回后原样回填；Rust 侧不改写这四个字段，键稳定可靠。
	credentials := make(map[string]*providerMediaCredentials, len(media.Variants)+1)
	credentialKey := func(m providerMedia) string {
		return m.URL + "\x00" + m.Referer + "\x00" + string(m.HLSKey) + "\x00" + string(m.CENCKey)
	}
	credentials[credentialKey(media)] = media.credentials
	for _, variant := range media.Variants {
		credentials[credentialKey(variant)] = variant.credentials
	}
	mediaJSON, err := json.Marshal(media)
	if err != nil {
		return nativePlaybackChoice{qualities: []int{}}
	}
	out := rustPlayback.PortNativePlaybackChoices(string(mediaJSON), quality)
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nativePlaybackChoice{qualities: []int{}}
	}
	var parsed struct {
		Media     []providerMedia `json:"media"`
		Qualities []int           `json:"qualities"`
	}
	if err := json.Unmarshal([]byte(out), &parsed); err != nil {
		return nativePlaybackChoice{qualities: []int{}}
	}
	for i := range parsed.Media {
		if saved, ok := credentials[credentialKey(parsed.Media[i])]; ok {
			parsed.Media[i].credentials = saved
		}
	}
	return nativePlaybackChoice{media: parsed.Media, qualities: parsed.Qualities}
}

func (engine *nativeEngine) nativeOpenPlayback(ctx context.Context, choice nativePlaybackChoice) (nativePlan, error) {
	if err := ctx.Err(); err != nil {
		return nativePlan{}, err
	}
	if choice.index < 0 || choice.index >= len(choice.media) {
		return nativePlan{}, errors.New("该集没有其他可用的播放线路")
	}
	media := choice.media[choice.index]
	var err error
	if !isProviderHTTPMediaURL(media.URL) {
		return nativePlan{}, errors.New("站源未返回有效的播放地址")
	}
	tokenBytes := make([]byte, 24)
	if _, err := rand.Read(tokenBytes); err != nil {
		return nativePlan{}, errors.New("无法初始化播放会话")
	}
	plan := nativePlan{
		DanmakuID:        choice.danmakuVideo,
		SkipIntroSeconds: choice.skipIntro, SkipOutroFromEndSeconds: choice.skipOutroFromEnd,
		URL: media.URL,
		// Referer 为空（如点瓶官方直链，防盗链只认无来源请求）时不放该头，
		// 避免空值 Referer 头被部分 CDN 当无效来源拒绝。
		Headers: func() map[string]string {
			headers := map[string]string{"User-Agent": webMediaUserAgent(media.URL)}
			if media.Referer != "" {
				headers["Referer"] = media.Referer
			}
			return headers
		}(),
		Key: hex.EncodeToString(media.CENCKey), Quality: media.Quality, Qualities: choice.qualities,
		RouteIndex: choice.index, RouteCount: len(choice.media), RouteLabels: nativeRouteLabels(choice.media),
		RouteOfficial: nativeRouteOfficial(choice.media), Session: hex.EncodeToString(tokenBytes),
	}
	if media.credentials != nil && !media.credentials.expires.IsZero() {
		if !time.Now().Before(media.credentials.expires) {
			return nativePlan{}, errors.New("播放凭证已过期，请重新解析播放")
		}
		plan.ExpiresAt = media.credentials.expires.UnixMilli()
	}
	choice.streamSession = ""
	{
		engine.mu.Lock()
		if engine.stream == nil {
			engine.stream, err = newNativeStreamServer(engine.downloader)
		}
		stream := engine.stream
		engine.mu.Unlock()
		if err != nil {
			return nativePlan{}, err
		}
		// 打开播放前先探活本机监听：iOS 挂起后监听可能被系统拆成死端口，
		// 探不通就当场换端口重建，避免锁屏后换集必失败。
		if err := stream.ensureLoopback(ctx); err != nil {
			return nativePlan{}, err
		}
		address, token, err := stream.nativeOpen(media, choice.refresher)
		if err != nil {
			return nativePlan{}, err
		}
		plan.URL, choice.streamSession = address, token
	}
	choice.created = time.Now()
	engine.mu.Lock()
	if engine.playbacks == nil {
		engine.playbacks = map[string]nativePlaybackChoice{}
	}
	var expired []string
	for token, old := range engine.playbacks {
		if time.Since(old.created) > 12*time.Hour {
			expired = append(expired, old.streamSession)
			delete(engine.playbacks, token)
		}
	}
	if len(engine.playbacks) >= 8 {
		// 边看边下载等场景会持续新建播放会话，逐出必须优先让路给正在
		// 播放的一条：按流会话最近被读取的使用序号比较（单调递增，毫
		// 秒内批量打开也能分先后），会话已消失的视为完全空闲最先逐出，
		// 避免把正在观看的会话挤出导致断链。
		victim, victimSeq := "", uint64(0)
		for token, old := range engine.playbacks {
			if seq := engine.stream.nativeSequence(old.streamSession); victim == "" || seq < victimSeq {
				victim, victimSeq = token, seq
			}
		}
		expired = append(expired, engine.playbacks[victim].streamSession)
		delete(engine.playbacks, victim)
	}
	engine.playbacks[plan.Session] = choice
	stream := engine.stream
	engine.mu.Unlock()
	if stream != nil {
		for _, token := range expired {
			stream.nativeRelease(token)
		}
	}
	if err := ctx.Err(); err != nil {
		engine.nativeReleasePlayback(plan.Session)
		return nativePlan{}, err
	}
	return plan, nil
}

// attachLocalPlayback 给本地播放计划挂弹幕会话：本地播放不走流代理、
// 没有播放会话，弹幕接口无从寻址。这里补登记一个会话——有离线弹幕缓存
// 时直接指向缓存文件（零网络），没有时尝试模块弹幕标识，让本地播放也能
// 挂在线弹幕（对齐上游 guoapp 13fb987c）。
func (engine *nativeEngine) attachLocalPlayback(ctx context.Context, plan nativePlan, dramaID string, index int) nativePlan {
	if engine.downloads == nil || !plan.Local {
		return plan
	}
	record, file, ok := engine.downloads.recordSnapshot(dramaID, index)
	if !ok {
		return plan
	}
	cached, hasOffline := readOfflineDanmaku(file)
	danmakuSource, danmakuSeries, danmakuVideo := "", "", ""
	// 有缓存时不打网络：弹幕直接走缓存文件，标识用缓存里存的分集 ID。
	// 没缓存才问模块要标识，成功则本地播放也能挂在线弹幕。
	if !hasOffline && engine.downloader != nil {
		if dm, supported := moduleCapabilityProvider(canonicalProviderSource(record.Chapter.Source)).(moduleDanmakuProvider); supported {
			task := Task{DramaID: record.Drama.ID, DramaTitle: record.Drama.Title, Chapter: record.Chapter, Index: record.Index}
			if series, video, valid := dm.ModuleDanmakuIDs(ctx, engine.downloader.host(), task); valid {
				danmakuSource, danmakuSeries, danmakuVideo = canonicalProviderSource(record.Chapter.Source), series, video
			}
		}
	}
	danmakuID := danmakuVideo
	if danmakuID == "" && hasOffline {
		danmakuID = cached.EpisodeID
	}
	if danmakuID == "" {
		return plan
	}
	localFile := ""
	if hasOffline {
		localFile = file
	}
	tokenBytes := make([]byte, 24)
	if _, err := rand.Read(tokenBytes); err != nil {
		return plan
	}
	plan.Session = hex.EncodeToString(tokenBytes)
	engine.mu.Lock()
	if engine.playbacks == nil {
		engine.playbacks = map[string]nativePlaybackChoice{}
	}
	engine.playbacks[plan.Session] = nativePlaybackChoice{
		danmakuID:     danmakuID,
		danmakuFile:   localFile,
		danmakuSource: danmakuSource,
		danmakuSeries: danmakuSeries,
		danmakuVideo:  danmakuVideo,
		created:       time.Now(),
	}
	engine.mu.Unlock()
	plan.DanmakuID = danmakuID
	plan.DanmakuLocal = hasOffline
	return plan
}

func (engine *nativeEngine) nativeNextPlayback(ctx context.Context, session string) (nativePlan, error) {
	engine.mu.Lock()
	choice, exists := engine.playbacks[session]
	engine.mu.Unlock()
	if !exists {
		return nativePlan{}, errors.New("播放线路已失效，请重新解析播放")
	}
	choice.index++
	return engine.nativeOpenPlayback(ctx, choice)
}

// nativeRouteLabels 从线路表提取显示名（无 Label 的源留空串，由 UI 回退
// 「线路 N」）。数量与 RouteCount 对齐。
func nativeRouteLabels(media []providerMedia) []string {
	if len(media) < 2 {
		return nil
	}
	labels := make([]string, len(media))
	for i, option := range media {
		labels[i] = strings.TrimSpace(option.Label)
	}
	return labels
}

// nativeRouteOfficial 与 nativeRouteLabels 对齐输出官方线标记：只有站源
// 真有官方票据时才有值，其余源返回 nil（Dart 侧按「无官方线」平铺全部线路）。
func nativeRouteOfficial(media []providerMedia) []bool {
	if len(media) < 2 {
		return nil
	}
	flags := make([]bool, len(media))
	any := false
	for i, option := range media {
		if option.Official {
			flags[i] = true
			any = true
		}
	}
	if !any {
		return nil
	}
	return flags
}

// mergeModuleRoutes 把模块线路表合并进起播时的线路表（纯函数，便于单测）。
// 同 URL 的线路用模块版元数据补全起播路径丢失的线路名/官方标记；新 URL
// 直接追加。返回合并后的表与是否有变化。
func mergeModuleRoutes(existing, options []providerMedia) ([]providerMedia, bool) {
	merged := append([]providerMedia(nil), existing...)
	changed := false
	for _, option := range options {
		if option.URL == "" {
			continue
		}
		matched := false
		for i := range merged {
			if merged[i].URL != option.URL {
				continue
			}
			// 同一条线：用模块版元数据补全起播路径丢失的线路名/
			// 官方标记（票据兑换的签名地址两次解析可能不同，URL
			// 对不上时走下面的追加分支，两条并存以新票为准）。
			if merged[i].Label == "" && option.Label != "" {
				merged[i].Label = option.Label
				changed = true
			}
			if option.Official && !merged[i].Official {
				merged[i].Official = true
				changed = true
			}
			matched = true
			break
		}
		if !matched {
			merged = append(merged, option)
			changed = true
		}
	}
	return merged, changed
}

// nativeSelectPlayback 按索引任选一条线路（播放器线路面板点选）。
// 与 nativeNextPlayback 的区别：不递增 index，可任意跳转。
func (engine *nativeEngine) nativeSelectPlayback(ctx context.Context, session string, index int) (nativePlan, error) {
	engine.mu.Lock()
	choice, exists := engine.playbacks[session]
	engine.mu.Unlock()
	if !exists {
		return nativePlan{}, errors.New("播放线路已失效，请重新解析播放")
	}
	if index < 0 || index >= len(choice.media) {
		return nativePlan{}, errors.New("所选线路不可用，请重新解析播放")
	}
	if index == choice.index {
		// 已在该线路上：仍重开一次，让调用方拿到新 plan（幂等）。
		return engine.nativeOpenPlayback(ctx, choice)
	}
	choice.index = index
	return engine.nativeOpenPlayback(ctx, choice)
}

// nativePlaybackRoutes 供线路面板打开时按需补齐线路表（P0-3）。
// 起播不再同步 attach，因此首帧可能只有 1 条线路；这里现场拉全表并补
// 兑官方线（模块内部有缓存与冷却闸门，20 分钟内零网络）。
// 不重开流会话、不换 URL：只更新当前会话的 choice.media，把线路元数据
// 返回给 Dart 合并进现有 plan。
// force=true（面板每次打开都传）：跳过下述补线门槛，让过期官方票据在
// 模块缓存过期后（20 分钟）重新兑换；频率仍由模块缓存兜住。
func (engine *nativeEngine) nativePlaybackRoutes(ctx context.Context, session string, force bool) (map[string]any, error) {
	engine.mu.Lock()
	choice, exists := engine.playbacks[session]
	engine.mu.Unlock()
	if !exists {
		return nil, errors.New("播放线路已失效，请重新解析播放")
	}
	hasOfficial := false
	for _, option := range choice.media {
		if option.Official {
			hasOfficial = true
			break
		}
	}
	// 补线门槛不止「首帧只有一条线」：缓存被三方直连占满（起播时表里已有
	// 两条三方线、一条官方都没有）时同样要现场拉全表补兑官方线，否则官方
	// 源分组在这集永远缺席。force（面板打开）跳过门槛让票据持续换新；
	// 无票的剧由模块内部缓存兜住，不会反复打站点。
	if (force || len(choice.media) < 2 || !hasOfficial) &&
		sourceFromDramaID(choice.task.DramaID) == sourceDongpiandi {
		// 模块接管时优先用模块线路表（JS 侧已完成票据兑换与排序择优），
		// 失败/未导出回落内置 Go 线路解析。
		var options []providerMedia
		if routes, ok := moduleCapabilityProvider(canonicalProviderSource(choice.task.Chapter.Source)).(moduleRoutesProvider); ok {
			if fromModule, err := routes.ModuleRoutes(ctx, engine.downloader.host(), choice.task); err == nil && len(fromModule) > 0 {
				options = fromModule
			}
		}
		// 动皮地内置线路解析已删（改由在线 JS 模块提供，模块未接管时 options 为空）。
		if len(options) > 0 {
			merged, changed := mergeModuleRoutes(choice.media, options)
			if changed {
				choice.media = merged
				// 合并进来的线路要重排回「官方线恒排前面」（与起播
				// nativePlaybackChoices 同一比较器）：按追加序官方线会挂在
				// 表尾，循环切线与播放失败兜底都按表序走下一条，官方线
				// 排不进优先位。重排后必须把正在播线路的下标找回来——
				// 面板高亮与后续切线全按 index 寻址，错位会切错线。
				current := choice.media[choice.index]
				sort.SliceStable(choice.media, func(i, j int) bool {
					if choice.media[i].Official != choice.media[j].Official {
						return choice.media[i].Official
					}
					return choice.media[i].Quality > choice.media[j].Quality
				})
				for i, option := range choice.media {
					if option.URL == current.URL {
						choice.index = i
						break
					}
				}
				// 补进来的线路可能带来新的清晰度档位，同步刷新供后续
				// 起播的清晰度选择使用。
				qualitySet := map[int]bool{}
				for _, option := range choice.media {
					if option.Quality > 0 {
						qualitySet[option.Quality] = true
					}
				}
				choice.qualities = choice.qualities[:0]
				for value := range qualitySet {
					choice.qualities = append(choice.qualities, value)
				}
				sort.Sort(sort.Reverse(sort.IntSlice(choice.qualities)))
			}
		}
		// 会话可能已被逐出/释放：不要把一个已消失的 session 写回来。
		engine.mu.Lock()
		if _, still := engine.playbacks[session]; still {
			engine.playbacks[session] = choice
		}
		engine.mu.Unlock()
	}
	return map[string]any{
		"routeIndex":    choice.index,
		"routeCount":    len(choice.media),
		"routeLabels":   nativeRouteLabels(choice.media),
		"routeOfficial": nativeRouteOfficial(choice.media),
	}, nil
}

func (engine *nativeEngine) nativeReleasePlayback(session string) {
	engine.mu.Lock()
	choice, exists := engine.playbacks[session]
	delete(engine.playbacks, session)
	stream := engine.stream
	engine.mu.Unlock()
	if exists && stream != nil && choice.streamSession != "" {
		stream.nativeRelease(choice.streamSession)
	}
}
