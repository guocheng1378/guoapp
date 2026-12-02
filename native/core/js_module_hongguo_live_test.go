//go:build smoke

// 红果模块 13 项能力真网冒烟：GUOAPP_HONGGUO_LIVE=1 且 GUOAPP_HONGGUO_DIR 指向
// 模块工作目录（含 manifest.json 与 main.js）时运行，逐项打真网验证可用性。
//
//	运行：GUOAPP_HONGGUO_LIVE=1 GUOAPP_HONGGUO_DIR=<模块目录> go test -tags smoke \
//	  -run TestHongguoLiveCapabilities -v -timeout 30m ./core
package core

import (
	"context"
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"testing"

	"duanjuapp/native/provider"
)

// installHongguoLiveModule 装载工作目录里的真实红果模块并注册。
func installHongguoLiveModule(t *testing.T) provider.Provider {
	t.Helper()
	dir := os.Getenv("GUOAPP_HONGGUO_DIR")
	if dir == "" {
		t.Skip("未设置 GUOAPP_HONGGUO_DIR")
	}
	raw, err := os.ReadFile(filepath.Join(dir, "manifest.json"))
	if err != nil {
		t.Fatalf("读清单失败：%v", err)
	}
	code, err := os.ReadFile(filepath.Join(dir, "main.js"))
	if err != nil {
		t.Fatalf("读脚本失败：%v", err)
	}
	var manifest JSModuleManifest
	if err := json.Unmarshal(raw, &manifest); err != nil {
		t.Fatalf("清单解析失败：%v", err)
	}
	root := t.TempDir()
	if err := writeJSModuleDir(root, manifest.ID, raw, code); err != nil {
		t.Fatalf("模块写入失败：%v", err)
	}
	d := &Downloader{client: &http.Client{Timeout: 60 * 1e9}}
	if _, err := RegisterJSModules(d, root); err != nil {
		t.Fatalf("模块注册失败：%v", err)
	}
	t.Cleanup(func() { provider.Unregister(manifest.ID) })
	entry, found := provider.Get(manifest.ID)
	if !found {
		t.Fatal("模块未进入注册表")
	}
	return entry
}

// TestHongguoLiveCapabilities 逐项能力真网验证：任何一项失败都单独报出，
// 不中断其余项，便于一次跑出完整可用性清单。
func TestHongguoLiveCapabilities(t *testing.T) {
	entry := installHongguoLiveModule(t)
	ctx := context.Background()
	var failures []string
	check := func(name string, err error) {
		if err != nil {
			failures = append(failures, name+": "+err.Error())
			t.Logf("❌ %s: %v", name, err)
			return
		}
		t.Logf("✅ %s", name)
	}

	// 目录：分类 + 第一页。
	cats, err := entry.(provider.Cataloguer).Categories(ctx, nil)
	if err != nil || len(cats) == 0 {
		t.Fatalf("分类失败，后续用例无法取条目：%v", err)
	}
	items, _, err := entry.(provider.Cataloguer).CatalogPage(ctx, nil, 1, cats[0].ID, "")
	if err == nil && len(items) == 0 {
		err = errNoLiveItems
	}
	check("catalog(目录)", err)

	// 搜索。
	searches, err := entry.(provider.Searcher).Search(ctx, nil, "闪婚")
	if err == nil && len(searches) == 0 {
		err = errNoLiveItems
	}
	check("search(搜索)", err)

	// 详情：优先用搜索首条，搜不到再退目录首条。
	var sourceID string
	if len(searches) > 0 {
		sourceID = searches[0].SourceID
	} else if len(items) > 0 {
		sourceID = items[0].SourceID
	}
	if sourceID == "" {
		t.Fatal("搜索与目录均无条目，详情/取流无法验证")
	}
	drama, chapters, err := entry.(provider.Detailer).Detail(ctx, nil, sourceID)
	if err == nil && len(chapters) == 0 {
		err = errNoLiveItems
	}
	check("detail(详情)", err)

	// 取流：详情首集。
	if err == nil && len(chapters) > 0 {
		resolver, ok := entry.(provider.MediaResolver)
		if !ok {
			check("media(取流)", errMissingResolver)
		} else {
			_, mediaErr := resolver.ResolveMedia(ctx, nil, provider.Task{
				DramaID: drama.ID, Chapter: chapters[0], Index: 1, Total: len(chapters),
			})
			check("media(取流)", mediaErr)
		}
	}

	// 搜索建议。
	if s, ok := entry.(moduleSuggester); ok {
		words, err := s.ModuleSuggestions(ctx, nil, "闪婚")
		if err == nil && len(words) == 0 {
			err = errNoLiveItems
		}
		check("suggestions(搜索建议)", err)
	} else {
		t.Log("⚠️ suggestions 未实现 moduleSuggester")
	}

	// 弹幕：先取标识再取内容。
	if d, ok := entry.(moduleDanmakuProvider); ok && err == nil && len(chapters) > 0 {
		series, video, hasIDs := d.ModuleDanmakuIDs(ctx, nil, Task{
			DramaID: drama.ID, Chapter: chapters[0], Index: 1, Total: len(chapters),
		})
		if !hasIDs {
			failures = append(failures, "danmaku(弹幕): 未取得弹幕标识")
			t.Log("❌ danmaku(弹幕): 未取得弹幕标识")
		} else {
			page, err := d.ModuleDanmaku(ctx, nil, series, video, 0, 60000)
			check("danmaku(弹幕)", err)
			if err == nil {
				t.Logf("   弹幕 %d 条", len(page.Items))
			}
		}
	}

	// 封面。
	if c, ok := entry.(moduleCoverProvider); ok {
		_, err := c.ModuleCoverAddress(ctx, nil, provider.Drama{ID: drama.ID, SourceID: sourceID}, sourceID)
		check("cover(封面)", err)
	}

	// 补充元数据。
	if m, ok := entry.(moduleMetadataProvider); ok {
		needed, err := m.ModuleNeedsExtraMetadata(ctx, nil, provider.Drama{ID: drama.ID, SourceID: sourceID})
		if err != nil {
			check("metadata(元数据)", err)
		} else if needed {
			_, err = m.ModuleExtraMetadata(ctx, nil, provider.Drama{ID: drama.ID, SourceID: sourceID}, sourceID)
			check("metadata(元数据)", err)
		} else {
			t.Log("✅ metadata(元数据): 本条无需补充")
		}
	}

	// 榜单：总热播榜第一页。
	if r, ok := entry.(moduleRankingProvider); ok {
		boards, err := r.ModuleRankingPage(ctx, nil, "hongguo-hot", 1)
		if err == nil && len(boards) == 0 {
			err = errNoLiveItems
		}
		check("rankings(榜单)", err)
	}

	// 推荐位：题材键须取模块 genres 里的合法值（short_play/comic_series/ai_series）。
	if rec, ok := entry.(moduleRecommender); ok {
		page, err := rec.ModuleRecommendations(ctx, nil, "short_play", nil, nil)
		if err == nil && len(page.Dramas) == 0 {
			err = errNoLiveItems
		}
		check("recommendations(推荐)", err)
	}

	// 首页板块（feed）：模块未导出 homeFeed 时属预期（feed 尚未接宿主）。
	if h, ok := entry.(moduleHomeProvider); ok {
		_, err := h.ModuleHomeFeed(ctx, nil, true)
		check("homeFeed(首页板块)", err)
	} else {
		t.Log("⚠️ homeFeed 未实现 moduleHomeProvider（模块 feed 能力尚未接宿主）")
	}

	if len(failures) > 0 {
		t.Fatalf(" %d 项能力真网失败：%s", len(failures), joinFailures(failures))
	}
}

type liveSmokeError string

func (e liveSmokeError) Error() string { return string(e) }

const (
	errNoLiveItems     = liveSmokeError("真网返回 0 条")
	errMissingResolver = liveSmokeError("模块未实现 MediaResolver")
)

func joinFailures(list []string) string {
	out := ""
	for i, s := range list {
		if i > 0 {
			out += "；"
		}
		out += s
	}
	return out
}
