package core

import (
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"time"
)

// 追剧周表长期缓存：周表一天最多变一次，而模块缓存原语是进程内存
// （重启即失），原生层此前每次进追剧页都真跑模块脚本，冷启动首屏
// 白等一次网络。这里把模块成功返回的周表落盘（calendar-v1.json，跟
// 榜单/直播清单一样进系统缓存目录、可被「清除缓存」整体丢弃）：
// TTL 内直接回缓存；模块这趟失败时回退未过保的旧表——周表慢几天
// 总比整条消失强。刷新按钮/下拉刷新走 force 绕过缓存。
const (
	nativeCalendarTTL         = 24 * time.Hour
	nativeCalendarFallbackTTL = 7 * 24 * time.Hour
	nativeCalendarMaxBytes    = 4 << 20
)

type nativeCalendarEntry struct {
	UpdatedAt time.Time       `json:"updatedAt"`
	Raw       json.RawMessage `json:"raw"`
}

// loadCalendarCache 懒加载磁盘上的周表快照（首次访问时执行一次）。
func (engine *nativeEngine) loadCalendarCache() {
	engine.calendarLoad.Do(func() {
		engine.calendarCache = map[string]nativeCalendarEntry{}
		file, err := os.Open(filepath.Join(engine.cacheDir(), "calendar-v1.json"))
		if err != nil {
			return
		}
		defer file.Close()
		body, err := io.ReadAll(io.LimitReader(file, nativeCalendarMaxBytes+1))
		if err != nil || len(body) > nativeCalendarMaxBytes {
			return
		}
		var disk map[string]nativeCalendarEntry
		if json.Unmarshal(body, &disk) == nil {
			for source, entry := range disk {
				// 残缺条目（无时间戳/无内容）直接丢弃，不让坏数据挡住重拉。
				if source == "" || len(entry.Raw) == 0 || entry.UpdatedAt.IsZero() {
					continue
				}
				engine.calendarCache[source] = entry
			}
		}
	})
}

// cachedCalendar 取某站源的周表缓存：TTL 内返回内容，过期视为未命中。
func (engine *nativeEngine) cachedCalendar(source string) (json.RawMessage, bool) {
	engine.loadCalendarCache()
	engine.calendarMu.Lock()
	defer engine.calendarMu.Unlock()
	entry, found := engine.calendarCache[source]
	if !found {
		return nil, false
	}
	age := time.Since(entry.UpdatedAt)
	if age < 0 || age >= nativeCalendarTTL {
		return nil, false
	}
	return entry.Raw, true
}

// staleCalendar 模块失败时的兜底：返回未过保（7 天）的旧表。
// 跨周后的旧表日期对不上，7 天上限防止把上周的排播当本周用。
func (engine *nativeEngine) staleCalendar(source string) (json.RawMessage, bool) {
	engine.loadCalendarCache()
	engine.calendarMu.Lock()
	defer engine.calendarMu.Unlock()
	entry, found := engine.calendarCache[source]
	if !found {
		return nil, false
	}
	age := time.Since(entry.UpdatedAt)
	if age < 0 || age >= nativeCalendarFallbackTTL {
		return nil, false
	}
	return entry.Raw, true
}

// saveCalendarCache 成功拉到周表后更新内存并落盘（写盘失败静默：
// 缓存可重建，内存里的数据本回合仍然有效）。
func (engine *nativeEngine) saveCalendarCache(source string, raw json.RawMessage) {
	engine.loadCalendarCache()
	engine.calendarMu.Lock()
	engine.calendarCache[source] = nativeCalendarEntry{UpdatedAt: time.Now(), Raw: raw}
	body, err := json.Marshal(engine.calendarCache)
	engine.calendarMu.Unlock()
	if err != nil || len(body) > nativeCalendarMaxBytes {
		return
	}
	_ = writeNativeCacheFile(filepath.Join(engine.cacheDir(), "calendar-v1.json"), body)
}
