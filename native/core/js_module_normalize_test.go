package core

import (
	"testing"

	"duanjuapp/native/provider"
)

// 模块漏写 source / id 前缀时，宿主侧补全要兜得住；写对了的原样保留。
func TestNormalizeModuleDramaFillsMissingSource(t *testing.T) {
	drama := provider.Drama{ID: "abc123", Title: "测试剧"}
	normalizeModuleDrama("mymod", &drama)
	if drama.Source != "mymod" {
		t.Fatalf("Source = %q, want mymod", drama.Source)
	}
	if drama.SourceID != "abc123" {
		t.Fatalf("SourceID = %q, want abc123", drama.SourceID)
	}
	if drama.ID != "mymod:abc123" {
		t.Fatalf("ID = %q, want mymod:abc123", drama.ID)
	}
}

func TestNormalizeModuleDramaPreservesCorrectValues(t *testing.T) {
	drama := provider.Drama{ID: "mymod:abc123", Source: "mymod", SourceID: "abc123"}
	normalizeModuleDrama("mymod", &drama)
	if drama.ID != "mymod:abc123" || drama.Source != "mymod" || drama.SourceID != "abc123" {
		t.Fatalf("correct values mutated: %+v", drama)
	}
}

func TestNormalizeModuleDramaPrefersSourceID(t *testing.T) {
	// 模块给了 sourceId 时以它为准，id 统一重写成「模块ID:源内ID」。
	drama := provider.Drama{ID: "bare", SourceID: "real-id"}
	normalizeModuleDrama("mymod", &drama)
	if drama.SourceID != "real-id" || drama.ID != "mymod:real-id" {
		t.Fatalf("got %q / %q", drama.ID, drama.SourceID)
	}
}

func TestNormalizeModuleDramaEmptyModuleSkipped(t *testing.T) {
	drama := provider.Drama{ID: "abc"}
	normalizeModuleDrama("  ", &drama)
	if drama.Source != "" || drama.ID != "abc" {
		t.Fatalf("empty module id should not mutate: %+v", drama)
	}
}

func TestNormalizeModuleChaptersFillAndGenerate(t *testing.T) {
	chapters := []provider.Chapter{
		{ID: "ep1", Title: "第一集"},
		{ID: "mymod:ep2", Source: "mymod", Title: "第二集"},
		{Title: "第三集"}, // 连 id 都没有
	}
	normalizeModuleChapters("mymod", "drama-1", chapters)
	if chapters[0].Source != "mymod" || chapters[0].ID != "mymod:ep1" {
		t.Fatalf("chapter0 = %+v", chapters[0])
	}
	if chapters[1].ID != "mymod:ep2" {
		t.Fatalf("chapter1 = %+v", chapters[1])
	}
	if chapters[2].ID == "" || chapters[2].Source != "mymod" {
		t.Fatalf("chapter2 should get generated id: %+v", chapters[2])
	}
}

func TestEnsureModulePrefixedID(t *testing.T) {
	if got := ensureModulePrefixedID("m", "m:x", ""); got != "m:x" {
		t.Fatalf("prefixed id mutated: %q", got)
	}
	if got := ensureModulePrefixedID("m", "", "sid"); got != "m:sid" {
		t.Fatalf("fallback to sourceID failed: %q", got)
	}
	if got := ensureModulePrefixedID("m", "", ""); got != "" {
		t.Fatalf("empty should stay empty: %q", got)
	}
	// 其他前缀的 id 视为裸源内 ID，补上本模块前缀。
	if got := ensureModulePrefixedID("m", "other:x", ""); got != "m:other:x" {
		t.Fatalf("foreign prefix should be kept as inner id: %q", got)
	}
}

func TestNormalizeModuleDramasBatch(t *testing.T) {
	items := []provider.Drama{{ID: "a"}, {ID: "m:b", Source: "m"}}
	normalizeModuleDramas("m", items)
	for i, want := range []struct{ id, source string }{{"m:a", "m"}, {"m:b", "m"}} {
		if items[i].ID != want.id || items[i].Source != want.source {
			t.Fatalf("items[%d] = %+v", i, items[i])
		}
	}
}
