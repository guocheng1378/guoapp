package core

import "testing"

// TestClearSourceCacheAlsoInvalidatesCatalog 验证站源管理页「清空缓存」
// 连「缓存 N 部」读的目录快照一起清：清完后目录归零、nativeCached 变
// 非 fresh，下次进页重新联网；其它源不受影响。
func TestClearSourceCacheAlsoInvalidatesCatalog(t *testing.T) {
	// directory 必须指向临时目录：nativeCached 会经 ensureLoaded 读盘，
	// 空目录会让缓存落盘走相对路径污染包目录（同 invalidate 测试的先例）。
	engine := &nativeEngine{
		directory:       t.TempDir(),
		catalogs:        map[string][]nativeDrama{},
		catalogStates:   map[string]nativeCatalogState{},
		categoryOptions: map[string][]nativeCategory{},
		sourceRecords:   map[string]nativeSourceRecord{},
	}
	engine.catalogs["huangju"] = []nativeDrama{{ID: "huangju:1", Source: "huangju", Title: "旧目录"}}
	engine.catalogs["yaguo"] = []nativeDrama{{ID: "yaguo:1", Source: "yaguo", Title: "别的源"}}

	status := engine.clearSourceCache("huangju")
	if status.Count != 0 {
		t.Fatalf("清完后「缓存 N 部」应归零，得到 %d", status.Count)
	}
	if len(engine.catalogs["huangju"]) != 0 {
		t.Fatal("目录快照未清，清缓存后数字不会动")
	}
	if len(engine.catalogs["yaguo"]) != 1 {
		t.Fatal("清缓存误伤了其它源")
	}
	if got := engine.nativeCached("huangju"); got.Fresh || len(got.Items) != 0 {
		t.Fatalf("清完后该源应为空且非 fresh：%+v", got)
	}
}
