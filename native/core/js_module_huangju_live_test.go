//go:build smoke

// 剧果真网冒烟：目录→详情→取流，验证 Set-Cookie 数组语义修复后
// mediaCredentials 能拿到 CloudFront 签名凭证。
//	GUOAPP_HJ_LIVE=1 GUOAPP_HJ_DIR=<模块目录> go test -tags smoke -run TestHuangjuLiveResolve -v -timeout 10m ./core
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

func TestHuangjuLiveResolve(t *testing.T) {
	dir := os.Getenv("GUOAPP_HJ_DIR")
	if dir == "" {
		t.Skip("未设置 GUOAPP_HJ_DIR")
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
	ctx := context.Background()
	cataloguer, ok := entry.(provider.Cataloguer)
	if !ok {
		t.Fatal("模块未实现目录")
	}
	items, _, err := cataloguer.CatalogPage(ctx, nil, 1, "", "")
	if err != nil {
		t.Fatalf("目录失败：%v", err)
	}
	if len(items) < 1 {
		t.Fatal("目录为空")
	}
	detailer, ok := entry.(provider.Detailer)
	if !ok {
		t.Fatal("模块未实现详情")
	}
	resolver, ok := entry.(provider.MediaResolver)
	if !ok {
		t.Fatal("模块未实现取流")
	}
	drama := items[0]
	_, sourceID, _ := splitProviderDramaID(drama.ID)
	_, chapters, err := detailer.Detail(ctx, nil, sourceID)
	if err != nil {
		t.Fatalf("详情失败：%v", err)
	}
	if len(chapters) == 0 {
		t.Fatal("无分集")
	}
	task := provider.Task{DramaID: drama.ID, Chapter: chapters[0], Index: 1}
	media, err := resolver.ResolveMedia(ctx, nil, task)
	if err != nil {
		t.Fatalf("取流失败：%v", err)
	}
	t.Logf("取流成功：%s", media.URL)
}