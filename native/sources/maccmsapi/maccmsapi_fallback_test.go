package maccmsapi

import (
	"context"
	"errors"
	"strings"
	"testing"
	"time"

	"duanjuapp/native/provider"
)

// failPrimaryHost 让运行时覆盖域恒定失败、内置域成功，用于验证两跳回退。
type failPrimaryHost struct {
	fakeHost
	primary string
	calls   []string
}

func (f *failPrimaryHost) BaseURL(string) string { return f.primary }

func (f *failPrimaryHost) Text(ctx context.Context, req provider.Request) (string, error) {
	f.calls = append(f.calls, req.Address)
	if strings.HasPrefix(req.Address, f.primary) {
		return "", errors.New("覆盖域不可用")
	}
	f.address = req.Address
	return f.body, nil
}

func fallbackTestSource() *Source {
	return New(provider.Spec{
		ID:   provider.SourceYingshigongchang,
		Name: "影视工厂",
		Base: "https://builtin.example.com",
	}, "46")
}

func TestCatalogPageFallsBackToBuiltinBase(t *testing.T) {
	source := fallbackTestSource()
	host := &failPrimaryHost{fakeHost: fakeHost{body: catalogFixture}, primary: "https://mirror.example.com"}
	items, _, err := source.CatalogPage(context.Background(), host, 1, "", "")
	if err != nil {
		t.Fatalf("回退内置域后仍应成功: %v", err)
	}
	if len(items) != 3 {
		t.Fatalf("回退后条目数不符: %d", len(items))
	}
	if len(host.calls) != 2 {
		t.Fatalf("应先试覆盖域再回退内置域: %v", host.calls)
	}
	if !strings.HasPrefix(host.calls[0], "https://mirror.example.com/") {
		t.Fatalf("首跳应为覆盖域: %s", host.calls[0])
	}
	if !strings.HasPrefix(host.calls[1], "https://builtin.example.com") {
		t.Fatalf("次跳应为内置域: %s", host.calls[1])
	}
}

func TestBasesDedupesBuiltin(t *testing.T) {
	source := fallbackTestSource()
	if got := source.bases(&fakeHost{}); len(got) != 1 || got[0] != "https://builtin.example.com" {
		t.Fatalf("无覆盖时只应有一个 base: %v", got)
	}
	same := &failPrimaryHost{primary: "https://builtin.example.com/"}
	if got := source.bases(same); len(got) != 1 {
		t.Fatalf("覆盖值等于内置域时应去重: %v", got)
	}
	overridden := &failPrimaryHost{primary: "https://mirror.example.com"}
	if got := source.bases(overridden); len(got) != 2 || got[0] != "https://mirror.example.com" || got[1] != "https://builtin.example.com" {
		t.Fatalf("覆盖时应返回覆盖域+内置域: %v", got)
	}
}

// TestCatalogPageReusesHitBaseAcrossCalls 目录翻页是逐次调用，
// 命中域必须在调用之间记住，否则每页都要再等一次死域超时。
func TestCatalogPageReusesHitBaseAcrossCalls(t *testing.T) {
	source := fallbackTestSource()
	host := &failPrimaryHost{fakeHost: fakeHost{body: catalogFixture}, primary: "https://mirror.example.com"}
	if _, _, err := source.CatalogPage(context.Background(), host, 1, "", ""); err != nil {
		t.Fatalf("第一页: %v", err)
	}
	if len(host.calls) != 2 {
		t.Fatalf("第一页应两跳后命中: %v", host.calls)
	}
	host.calls = nil
	if _, _, err := source.CatalogPage(context.Background(), host, 2, "", ""); err != nil {
		t.Fatalf("第二页: %v", err)
	}
	if len(host.calls) != 1 || !strings.HasPrefix(host.calls[0], "https://builtin.example.com") {
		t.Fatalf("第二页应直接复用命中域: %v", host.calls)
	}
}

// TestOrderedBasesDropsHitWhenOverrideChanges 远程换了覆盖域，旧命中判断必须作废。
func TestOrderedBasesDropsHitWhenOverrideChanges(t *testing.T) {
	source := fallbackTestSource()
	host := &failPrimaryHost{fakeHost: fakeHost{body: catalogFixture}, primary: "https://mirror.example.com"}
	if _, _, err := source.CatalogPage(context.Background(), host, 1, "", ""); err != nil {
		t.Fatalf("CatalogPage: %v", err)
	}
	host.primary = "https://mirror2.example.com"
	got := source.orderedBases(host)
	if len(got) != 2 || got[0] != "https://mirror2.example.com" || got[1] != "https://builtin.example.com" {
		t.Fatalf("覆盖域变更后应重新按新覆盖域优先: %v", got)
	}
}

// TestOrderedBasesIgnoresExpiredHit 命中域会过期，避免覆盖域修好后仍永久降级。
func TestOrderedBasesIgnoresExpiredHit(t *testing.T) {
	source := fallbackTestSource()
	host := &failPrimaryHost{primary: "https://mirror.example.com"}
	source.hitMu.Lock()
	source.hit = baseHit{
		base:    "https://builtin.example.com",
		primary: "https://mirror.example.com",
		at:      time.Now().Add(-baseHitTTL - time.Minute),
	}
	source.hitMu.Unlock()
	got := source.orderedBases(host)
	if len(got) != 2 || got[0] != "https://mirror.example.com" {
		t.Fatalf("命中域过期后应回到覆盖域优先: %v", got)
	}
}

// TestCategoriesReusesHitBaseAcrossPages 命中覆盖域后，第二页不应再回头试死域。
func TestCategoriesReusesHitBaseAcrossPages(t *testing.T) {
	source := fallbackTestSource()
	// 覆盖域整体不可用：第一页回退内置域，第二页应直接用内置域。
	host := &failPrimaryHost{fakeHost: fakeHost{body: catalogFixture}, primary: "https://mirror.example.com"}
	if _, err := source.Categories(context.Background(), host); err != nil {
		t.Fatalf("Categories: %v", err)
	}
	if len(host.calls) != 3 {
		t.Fatalf("期望「覆盖域失败+内置域两页」共 3 次请求，实际 %v", host.calls)
	}
	if !strings.HasPrefix(host.calls[1], "https://builtin.example.com") || !strings.HasPrefix(host.calls[2], "https://builtin.example.com") {
		t.Fatalf("命中内置域后应复用，不再试覆盖域: %v", host.calls)
	}
}

// coverRoutingHost 按 ac=detail / ac=list 分流返回不同样例并记录请求轨迹，
// 用于验证「列表精简掉 vod_pic 后转投 detail 端点」的封面兜底链路。
type coverRoutingHost struct {
	fakeHost
	listBody   string
	detailBody string
	calls      []string
}

func (h *coverRoutingHost) Text(ctx context.Context, req provider.Request) (string, error) {
	h.calls = append(h.calls, req.Address)
	if strings.Contains(req.Address, "ac=detail") {
		return h.detailBody, nil
	}
	return h.listBody, nil
}

// bareListFixture 模拟站点精简后的 ac=list 响应：有数据但 vod_pic 全空。
const bareListFixture = `{"code":1,"msg":"ok","page":1,"pagecount":2,"total":2,"list":[
  {"vod_id":21,"vod_name":"剧丁","type_id":46,"type_name":"短剧"},
  {"vod_id":22,"vod_name":"剧戊","type_id":46,"type_name":"短剧"}
]}`

// detailPageFixture 模拟同页 ac=detail 响应：字段完整、封面齐全。
const detailPageFixture = `{"code":1,"msg":"ok","page":1,"pagecount":2,"total":2,"list":[
  {"vod_id":21,"vod_name":"剧丁","type_id":46,"type_name":"短剧","vod_pic":"https://img.example/21.jpg"},
  {"vod_id":22,"vod_name":"剧戊","type_id":46,"type_name":"短剧","vod_pic":"https://img.example/22.jpg"}
]}`

// TestCatalogPageRefetchesDetailWhenListHasNoCovers 整页无封面时应转投
// detail 端点重取同页，且保留 t= 分类与 pg= 页码参数。
func TestCatalogPageRefetchesDetailWhenListHasNoCovers(t *testing.T) {
	source := fallbackTestSource()
	host := &coverRoutingHost{listBody: bareListFixture, detailBody: detailPageFixture}
	items, _, err := source.CatalogPage(context.Background(), host, 1, "46", "")
	if err != nil {
		t.Fatalf("兜底后应成功: %v", err)
	}
	if len(host.calls) != 2 {
		t.Fatalf("应恰好两次请求（list+detail）: %v", host.calls)
	}
	if !strings.Contains(host.calls[1], "ac=detail") {
		t.Fatalf("第二次请求应转投 detail: %s", host.calls[1])
	}
	if !strings.Contains(host.calls[1], "t=46") || !strings.Contains(host.calls[1], "pg=1") {
		t.Fatalf("detail 兜底应保留分类与页码参数: %s", host.calls[1])
	}
	if len(items) != 2 || items[0].Cover != "https://img.example/21.jpg" {
		t.Fatalf("应返回 detail 的封面: %+v", items)
	}
}

// TestCatalogPageSkipsDetailWhenListHasCovers 列表本身带封面时不触发兜底，
// 有封面的站点必须零变化。
func TestCatalogPageSkipsDetailWhenListHasCovers(t *testing.T) {
	source := fallbackTestSource()
	host := &coverRoutingHost{listBody: catalogFixture, detailBody: detailPageFixture}
	if _, _, err := source.CatalogPage(context.Background(), host, 1, "46", ""); err != nil {
		t.Fatalf("CatalogPage: %v", err)
	}
	if len(host.calls) != 1 {
		t.Fatalf("列表有封面时不应发 detail 请求: %v", host.calls)
	}
}

// TestCatalogPageKeepsListWhenDetailEmpty detail 兜底返回空列表时应回落
// 原列表结果，不让兜底失败把正常翻页拖成错误。
func TestCatalogPageKeepsListWhenDetailEmpty(t *testing.T) {
	source := fallbackTestSource()
	host := &coverRoutingHost{listBody: bareListFixture, detailBody: `{"code":1,"msg":"ok","list":[]}`}
	items, _, err := source.CatalogPage(context.Background(), host, 1, "46", "")
	if err != nil {
		t.Fatalf("兜底失败应回落原列表而不是报错: %v", err)
	}
	if len(host.calls) != 2 {
		t.Fatalf("应尝试过 detail 兜底: %v", host.calls)
	}
	if len(items) != 2 {
		t.Fatalf("应保留原列表条目: %d", len(items))
	}
	for _, item := range items {
		if item.Cover != "" {
			t.Fatalf("回落原列表时封面应保持为空: %+v", item)
		}
	}
}

// TestSearchPageRefetchesDetailWhenListHasNoCovers 搜索与目录共用 ac=list
// 端点，同模式兜底且保留 wd= 搜索词。
func TestSearchPageRefetchesDetailWhenListHasNoCovers(t *testing.T) {
	source := fallbackTestSource()
	host := &coverRoutingHost{listBody: bareListFixture, detailBody: detailPageFixture}
	items, _, err := source.SearchPage(context.Background(), host, "剧丁", 1)
	if err != nil {
		t.Fatalf("搜索兜底后应成功: %v", err)
	}
	if len(host.calls) != 2 || !strings.Contains(host.calls[1], "ac=detail") {
		t.Fatalf("搜索应同模式转投 detail: %v", host.calls)
	}
	if !strings.Contains(host.calls[1], "wd=") {
		t.Fatalf("detail 兜底应保留搜索词参数: %s", host.calls[1])
	}
	if len(items) != 2 || items[0].Cover != "https://img.example/21.jpg" {
		t.Fatalf("应返回 detail 的封面: %+v", items)
	}
}
