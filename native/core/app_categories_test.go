package core

import (
	"context"
	"net/http"
	"strings"
	"testing"
)


func TestNativeCategoryDiscoveryUsesSourceLinks(t *testing.T) {
	for _, source := range []string{sourceHongguo, sourceHuangdou, sourceHuangguoAI, sourceCloudFront} {
		if validNativeCategory(source, "../other|source") {
			t.Fatal("invalid category entered a cache namespace")
		}
		if err := nativeAuthorizeInput(nativeInput{Action: "categories", Source: source}); (err == nil) != nativeSourceAvailable(source) {
			t.Fatal("categories ignored edition permissions", source, err)
		}
	}
}

func TestLegacyResource404KeepsHealthyEndpoint(t *testing.T) {
	d := legacyFixtureDownloader(t, func(request *http.Request) (*http.Response, error) {
		if strings.Contains(request.URL.Path, "/detail/") {
			return sourceFixtureResponse(request, 404, "removed drama"), nil
		}
		return legacyFixtureResponse(request, []Tab{{ID: "active", Name: "合成分类"}}), nil
	})
	d.cfg.Token = "fixture-session"
	d.cfg.InterfaceKey, d.cfg.ParamKey, d.cfg.ParamIV = fixtureLegacyProtocol.InterfaceKey, fixtureLegacyProtocol.ParamKey, fixtureLegacyProtocol.ParamIV
	d.apiBase = d.cfg.APIBase
	var detail detailResponse
	if err := d.fetchAPI(context.Background(), "/api/app/playlet/detail/removed", nil, &detail); err == nil {
		t.Fatal("a missing drama was treated as available")
	}
	if d.apiBase != d.cfg.APIBase || len(d.apiFailures) != 0 {
		t.Fatal("one removed drama disabled a healthy API host")
	}
	var tabs legacyTabList
	if err := d.fetchAPI(context.Background(), "/api/app/playlet-tab/all", nil, &tabs); err != nil || len(tabs) != 1 {
		t.Fatal("catalog did not remain usable", err)
	}
}

// 模块只返回一条空 id「全部」（maccmsweb 模板模块的常见行为）时：
// 过滤后只剩预置项不算错误，且该结果要进缓存，下次不再重复拉取。
func TestModuleCategoriesEmptyIDFilteredAndCached(t *testing.T) {
	filtered := filterDuanjuCategories([]nativeCategory{
		{ID: "", Name: "全部"},
		{ID: "1", Name: "都市"},
		{ID: "1", Name: "重复分类"},
		{ID: " 2 ", Name: ""},
	})
	if len(filtered) != 2 {
		t.Fatal("empty or duplicate categories were not filtered", filtered)
	}
	if filtered[0].ID != "1" || filtered[0].Name != "都市" {
		t.Fatal("first category changed", filtered[0])
	}
	if filtered[1].ID != "2" || filtered[1].Name != "2" {
		t.Fatal("missing name should fall back to id", filtered[1])
	}
}
