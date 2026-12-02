//go:build smoke

// 黄果视频模块连续取流真网冒烟：复现「加载一个后，后续视频不能播」。
//	GUOAPP_HGVIDEO_LIVE=1 GUOAPP_HGVIDEO_DIR=<模块目录> go test -tags smoke -run TestHuangguoVideoLiveConsecutive -v -timeout 20m ./core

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

func installHuangguoVideoLiveModule(t *testing.T) provider.Provider {
	t.Helper()
	dir := os.Getenv("GUOAPP_HGVIDEO_DIR")
	if dir == "" {
		t.Skip("未设置 GUOAPP_HGVIDEO_DIR")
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

// TestHuangguoVideoLiveConsecutive 连续解析两个视频：第二个失败即复现用户症状。
func TestHuangguoVideoLiveConsecutive(t *testing.T) {
	entry := installHuangguoVideoLiveModule(t)
	ctx := context.Background()

	cataloguer, ok := entry.(provider.Cataloguer)
	if !ok {
		t.Fatal("模块未实现目录")
	}
	items, _, err := cataloguer.CatalogPage(ctx, nil, 1, "", "")
	if err != nil {
		t.Fatalf("目录失败：%v", err)
	}
	if len(items) < 2 {
		t.Fatalf("目录不足两部剧：%d", len(items))
	}
	detailer, ok := entry.(provider.Detailer)
	if !ok {
		t.Fatal("模块未实现详情")
	}
	resolver, ok := entry.(provider.MediaResolver)
	if !ok {
		t.Fatal("模块未实现取流")
	}
	for i := 0; i < 2; i++ {
		drama := items[i]
		_, sourceID, _ := splitProviderDramaID(drama.ID)
		_, chapters, err := detailer.Detail(ctx, nil, sourceID)
		if err != nil {
			t.Errorf("第 %d 部详情失败：%v", i+1, err)
			continue
		}
		if len(chapters) == 0 {
			t.Errorf("第 %d 部无分集", i+1)
			continue
		}
		task := provider.Task{DramaID: drama.ID, Chapter: chapters[0], Index: 1}
		media, err := resolver.ResolveMedia(ctx, nil, task)
		if err != nil {
			t.Errorf("第 %d 部取流失败：%v", i+1, err)
			continue
		}
		t.Logf("第 %d 部取流成功：%s", i+1, media.URL)
	}
}
