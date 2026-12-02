package core

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"
)

// 离线弹幕缓存：下载完成的剧集可把整集弹幕拉成本地 JSON，本地播放时
// 优先读缓存（零网络），没有缓存再走在线模块（对齐上游 guoapp 13fb987c #263）。
const (
	danmakuPageLimit     = 90
	danmakuCacheMaxPages = 400
	danmakuCachePace     = 80 * time.Millisecond
	danmakuMaxFileBytes  = 8 << 20
)

type nativeOfflineDanmaku struct {
	Version    int                  `json:"version"`
	EpisodeID  string               `json:"episodeId"`
	DurationMS int64                `json:"durationMs"`
	Items      []hongguoDanmakuItem `json:"items"`
}

// readOfflineDanmaku 读取离线弹幕文件：不存在、超限或格式不对一律视为
// 无缓存（调用方回落在线弹幕），不让一个坏文件卡死本地播放。
func readOfflineDanmaku(path string) (nativeOfflineDanmaku, bool) {
	info, err := os.Stat(path)
	if err != nil || !info.Mode().IsRegular() || info.Size() <= 0 || info.Size() > danmakuMaxFileBytes {
		return nativeOfflineDanmaku{}, false
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		return nativeOfflineDanmaku{}, false
	}
	var cached nativeOfflineDanmaku
	if json.Unmarshal(raw, &cached) != nil || cached.Version != 1 || cached.EpisodeID == "" {
		return nativeOfflineDanmaku{}, false
	}
	return cached, true
}

// sliceOfflineDanmaku 从整集缓存里切出 [startMS, nextMS) 一页，分页口径
// 与在线弹幕一致（30 秒窗、单页上限 90 条），播放器无感切换。
func sliceOfflineDanmaku(cached nativeOfflineDanmaku, episodeID string, startMS, durationMS int64) hongguoDanmakuPage {
	if episodeID == "" {
		episodeID = cached.EpisodeID
	}
	nextMS := min(startMS+danmakuWindowMS, durationMS)
	index := sort.Search(len(cached.Items), func(i int) bool {
		return cached.Items[i].TimeMS >= startMS
	})
	items := make([]hongguoDanmakuItem, 0, min(danmakuPageLimit, max(0, len(cached.Items)-index)))
	seen := map[string]bool{}
	for ; index < len(cached.Items); index++ {
		item := cached.Items[index]
		if item.TimeMS >= nextMS {
			break
		}
		if item.ID == "" || len(item.ID) > 120 || strings.TrimSpace(item.Text) == "" || seen[item.ID] {
			continue
		}
		if len(items) == danmakuPageLimit {
			if item.TimeMS > startMS {
				nextMS = item.TimeMS
			}
			break
		}
		seen[item.ID] = true
		items = append(items, item)
	}
	return hongguoDanmakuPage{
		EpisodeID: episodeID,
		Items:     items,
		StartMS:   startMS,
		NextMS:    nextMS,
		Total:     int64(len(cached.Items)),
	}
}

// cacheDownloadDanmaku 把已完成下载的一集弹幕整段拉下来存盘。弹幕由
// 在线 JS 模块提供：先取弹幕标识，再按 30 秒窗逐页拉到片尾（页间限速，
// 上限 400 页），落盘后回写任务的缓存状态供下载页展示。
func (engine *nativeEngine) cacheDownloadDanmaku(ctx context.Context, jobID string, durationMS int64) (map[string]any, error) {
	manager := engine.downloads
	if manager == nil {
		return nil, errors.New("下载模块尚未就绪")
	}
	manager.mu.Lock()
	if manager.loadErr != nil {
		err := manager.loadErr
		manager.mu.Unlock()
		return nil, err
	}
	if manager.moving {
		manager.mu.Unlock()
		return nil, errors.New("下载目录正在迁移，请稍后重试")
	}
	record := manager.jobs[jobID]
	if record == nil {
		manager.mu.Unlock()
		return nil, errors.New("下载任务不存在，请刷新列表")
	}
	if !nativeDownloadAvailable(record.nativeDownloadJob) {
		manager.mu.Unlock()
		return nil, errNativeBuildSource
	}
	if record.State != "completed" {
		manager.mu.Unlock()
		return nil, errors.New("视频尚未下载完成，暂不能缓存弹幕")
	}
	job := record.nativeDownloadJob
	manager.mu.Unlock()

	duration := durationMS
	if duration <= 0 || duration > danmakuMaxDurationMS {
		duration = job.DurationMS
	}
	if duration <= 0 || duration > danmakuMaxDurationMS {
		return nil, errors.New("缺少视频时长信息，无法缓存弹幕")
	}

	// 弹幕标识由模块给出；模块没装或未导出 danmakuIds 时明确报「暂不支持」。
	task := Task{DramaID: job.Drama.ID, DramaTitle: job.Drama.Title, Chapter: job.Chapter, Index: job.Index}
	source := canonicalProviderSource(job.Chapter.Source)
	danmaku, ok := moduleCapabilityProvider(source).(moduleDanmakuProvider)
	if !ok {
		return nil, errors.New("该站源暂不支持弹幕")
	}
	series, video, valid := danmaku.ModuleDanmakuIDs(ctx, manager.engine.downloader.host(), task)
	if !valid || series == "" || video == "" {
		return nil, errors.New("本集暂不支持弹幕")
	}

	items := make([]hongguoDanmakuItem, 0, 128)
	seen := map[string]bool{}
	var start int64
	for pageCount := 0; start < duration && pageCount < danmakuCacheMaxPages; pageCount++ {
		if pageCount > 0 {
			timer := time.NewTimer(danmakuCachePace)
			select {
			case <-ctx.Done():
				timer.Stop()
				return nil, ctx.Err()
			case <-timer.C:
			}
		}
		page, err := danmaku.ModuleDanmaku(ctx, manager.engine.downloader.host(), series, video, start, duration)
		if err != nil {
			return nil, err
		}
		if page.NextMS <= start || page.NextMS > duration {
			return nil, errors.New("弹幕时间范围无效")
		}
		for _, item := range page.Items {
			if item.ID == "" || len(item.ID) > 120 || strings.TrimSpace(item.Text) == "" {
				continue
			}
			if item.TimeMS < start || item.TimeMS >= page.NextMS || seen[item.ID] {
				continue
			}
			seen[item.ID] = true
			items = append(items, item)
		}
		start = page.NextMS
	}
	if start < duration {
		return nil, errors.New("弹幕页数超出上限")
	}
	sort.SliceStable(items, func(i, j int) bool { return items[i].TimeMS < items[j].TimeMS })
	payload, err := json.Marshal(nativeOfflineDanmaku{
		Version:    1,
		EpisodeID:  video,
		DurationMS: duration,
		Items:      items,
	})
	if err != nil {
		return nil, err
	}
	if len(payload) > danmakuMaxFileBytes {
		return nil, errors.New("弹幕数据超过保存上限")
	}

	manager.mu.Lock()
	defer manager.mu.Unlock()
	if manager.loadErr != nil {
		return nil, manager.loadErr
	}
	if manager.moving {
		return nil, errors.New("下载目录正在迁移，请稍后重试")
	}
	current := manager.jobs[jobID]
	if current == nil || current.State != "completed" {
		return nil, errors.New("下载任务已变更，取消保存弹幕")
	}
	target := manager.danmakuFile(jobID)
	if err := os.MkdirAll(filepath.Dir(target), 0700); err != nil {
		return nil, errors.New("无法创建弹幕缓存目录，请检查存储空间")
	}
	if err := nativeDownloadWrite(target, payload); err != nil {
		return nil, errors.New("无法保存弹幕文件，请检查存储空间")
	}
	current.DurationMS = duration
	current.DanmakuCached = true
	current.DanmakuCount = len(items)
	current.Revision++
	if err := manager.saveLocked(); err != nil {
		return nil, err
	}
	return map[string]any{"count": len(items), "cached": true}, nil
}
