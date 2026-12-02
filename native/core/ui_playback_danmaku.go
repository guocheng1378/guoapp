package core

import (
	rustDanmakuPage "rust-anything.local/portapi_danmaku_page_rs"
	"encoding/json"
	"errors"
	"strings"
	"time"
)

const danmakuWindowMS = 30_000
const danmakuMaxDurationMS = 24 * 60 * 60 * 1000

type hongguoDanmakuItem struct {
	ID     string `json:"id"`
	Text   string `json:"text"`
	TimeMS int64  `json:"timeMs"`
}

type hongguoDanmakuPage struct {
	EpisodeID string               `json:"episodeId"`
	Items     []hongguoDanmakuItem `json:"items"`
	StartMS   int64                `json:"startMs"`
	NextMS    int64                `json:"nextMs"`
	Total     int64                `json:"total"`
}

type hongguoDanmakuCacheEntry struct {
	page    hongguoDanmakuPage
	err     error
	expires time.Time
}

type hongguoDanmakuCall struct {
	done  chan struct{}
	entry hongguoDanmakuCacheEntry
}

// dongpiandiPlaybackIDs 从播放任务提取真果·鉴的弹幕身份：
// variantID 来自剧目 ID，episodeID 来自分集 ID（Chapter.ID 即
// providerDramaID(sourceDongpiandi, episode.ID) 形态）。
func dongpiandiPlaybackIDs(task Task) (string, string, bool) {
	// 已切 Rust（portapi-danmaku-page-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustDanmakuPage.PortDongpiandiPlaybackIDs(task.DramaID, task.Chapter.Source, task.Chapter.ID)
	var parsed struct {
		Series string `json:"series"`
		Video  string `json:"video"`
		OK     bool   `json:"ok"`
	}
	if err := json.Unmarshal([]byte(out), &parsed); err != nil {
		return "", "", false
	}
	return parsed.Series, parsed.Video, parsed.OK
}

// danmakuPlaybackIDs 按源分发弹幕身份提取：红果走 cenc 视频号，
// 真果·鉴走 variant/episode ID。返回的 series/video 对各家弹幕
// 实现即 (剧集 ID, 分集 ID) 语义。
func danmakuPlaybackIDs(task Task) (source, series, video string, ok bool) {
	// 已切 Rust（portapi-danmaku-page-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustDanmakuPage.PortDanmakuPlaybackIDs(task.DramaID, task.Chapter.Source, task.Chapter.ID)
	var parsed struct {
		Source string `json:"source"`
		Series string `json:"series"`
		Video  string `json:"video"`
		OK     bool   `json:"ok"`
	}
	if err := json.Unmarshal([]byte(out), &parsed); err != nil {
		return "", "", "", false
	}
	return parsed.Source, parsed.Series, parsed.Video, parsed.OK
}


func cloneDanmakuPage(page hongguoDanmakuPage) hongguoDanmakuPage {
	page.Items = append([]hongguoDanmakuItem{}, page.Items...)
	return page
}

func parseHongguoDanmaku(result map[string]any, videoID string, start, duration int64) (hongguoDanmakuPage, error) {
	// 已切 Rust（portapi-danmaku-page-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	resultJSON, err := json.Marshal(result)
	if err != nil {
		return hongguoDanmakuPage{}, errors.New("红果弹幕时间段格式无效")
	}
	out := rustDanmakuPage.PortParseHongguoDanmaku(string(resultJSON), videoID, start, duration)
	if strings.HasPrefix(out, "ERR:") {
		return hongguoDanmakuPage{}, errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	var page hongguoDanmakuPage
	if err := json.Unmarshal([]byte(out), &page); err != nil {
		return hongguoDanmakuPage{}, errors.New("红果弹幕时间段格式无效")
	}
	return page, nil
}
