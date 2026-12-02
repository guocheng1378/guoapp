package core

import (
	"encoding/json"
	"testing"
	"time"
)

// 追剧周表长期缓存：落盘跨重启、TTL 过期后模块失败可兜底、过保旧表不再回。

func TestNativeCalendarCachePersistsAcrossRestart(t *testing.T) {
	directory := t.TempDir()
	engine, err := newNativeEngine(directory)
	if err != nil {
		t.Fatal(err)
	}
	raw := json.RawMessage(`{"object":"watch-calendar","days":[]}`)
	engine.saveCalendarCache(sourceDongpiandi, raw)

	// 新引擎（模拟重启）：同目录懒加载后 TTL 内命中。
	restarted, err := newNativeEngine(directory)
	if err != nil {
		t.Fatal(err)
	}
	got, ok := restarted.cachedCalendar(sourceDongpiandi)
	if !ok || string(got) != string(raw) {
		t.Fatalf("重启后周表缓存未命中: ok=%v raw=%s", ok, got)
	}
}

func TestNativeCalendarCacheExpiryAndFallback(t *testing.T) {
	directory := t.TempDir()
	engine, err := newNativeEngine(directory)
	if err != nil {
		t.Fatal(err)
	}
	raw := json.RawMessage(`{"object":"watch-calendar","days":[]}`)
	engine.saveCalendarCache(sourceDongpiandi, raw)

	// 过期但未过保：TTL 判定未命中，模块失败兜底仍可用。
	engine.calendarMu.Lock()
	entry := engine.calendarCache[sourceDongpiandi]
	entry.UpdatedAt = time.Now().Add(-25 * time.Hour)
	engine.calendarCache[sourceDongpiandi] = entry
	engine.calendarMu.Unlock()
	if _, ok := engine.cachedCalendar(sourceDongpiandi); ok {
		t.Fatal("过期缓存不应命中 TTL")
	}
	if _, ok := engine.staleCalendar(sourceDongpiandi); !ok {
		t.Fatal("未过保的旧表应可兜底")
	}

	// 超过兜底保期：连旧表也不该再回（跨周后的排播日期对不上）。
	engine.calendarMu.Lock()
	entry = engine.calendarCache[sourceDongpiandi]
	entry.UpdatedAt = time.Now().Add(-8 * 24 * time.Hour)
	engine.calendarCache[sourceDongpiandi] = entry
	engine.calendarMu.Unlock()
	if _, ok := engine.staleCalendar(sourceDongpiandi); ok {
		t.Fatal("过保旧表不应兜底")
	}
}
