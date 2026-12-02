package core

import (
	"context"
	"errors"
	"time"
)

func (engine *nativeEngine) nativeDanmaku(ctx context.Context, input nativeInput) (hongguoDanmakuPage, error) {
	if input.StartMS < 0 || input.DurationMS <= input.StartMS || input.DurationMS > danmakuMaxDurationMS {
		return hongguoDanmakuPage{}, errors.New("弹幕时间范围无效")
	}
	engine.mu.Lock()
	choice, exists := engine.playbacks[input.PlaybackSession]
	engine.mu.Unlock()
	if !exists || time.Since(choice.created) > 12*time.Hour {
		return hongguoDanmakuPage{}, errors.New("播放会话已过期")
	}
	// 离线弹幕缓存优先：本地播放（或缓存了弹幕的会话）直接切缓存文件，
	// 不打网络；缓存缺失/损坏时回落下面的在线模块。
	if choice.danmakuFile != "" {
		if cached, ok := readOfflineDanmaku(choice.danmakuFile); ok {
			episodeID := choice.danmakuID
			if episodeID == "" {
				episodeID = choice.danmakuVideo
			}
			return sliceOfflineDanmaku(cached, episodeID, input.StartMS, input.DurationMS), ctx.Err()
		}
	}
	if choice.danmakuSeries == "" || choice.danmakuVideo == "" {
		return hongguoDanmakuPage{}, errors.New("本集暂不支持弹幕")
	}
	// 模块站源：由模块提供弹幕。模块未提供时回退内置实现；模块执行失败时
	// 同样回退——线上模块与内置 JS 同源，站点签名/空窗格式抖动属常态，
	// 一处失败就让整段弹幕失效是过度反应（覆盖安装后弹幕失效的成因）。
	moduleIDsOnly := false
	if danmaku, ok := moduleCapabilityProvider(choice.danmakuSource).(moduleDanmakuProvider); ok {
		result, moduleErr := danmaku.ModuleDanmaku(ctx, engine.downloader.host(), choice.danmakuSeries, choice.danmakuVideo, input.StartMS, input.DurationMS)
		if moduleErr == nil {
			return result, ctx.Err()
		}
		if errors.Is(moduleErr, errModuleCapabilityUnsupported) {
			moduleIDsOnly = true
		}
		// 其它错误：不直接返回，落到下面的内置实现重试。
	}
	if moduleIDsOnly {
		// 模块只导出 danmakuIds、没导出 danmaku：明确报「暂不支持」，
		// 而不是拿模块 ID 去调红果接口（会报「弹幕请求参数无效」）。
		return hongguoDanmakuPage{}, errors.New("该站源暂不支持弹幕")
	}
	// 站源弹幕实现已删（改由在线 JS 模块提供，模块未装时该源不可用）。
	_ = choice
	return hongguoDanmakuPage{}, errors.New("该站源暂不支持弹幕")
}
