package core

import (
	"context"
	"errors"
	"net/http"
	"strings"
	"testing"

	"duanjuapp/native/provider"
)

// moduleErrorFixture 模拟「导出了 resolveMedia 但取流失败」的协议型站源：
// 分集地址是模块协议（非 HTTP 直链）且没有网页页地址，内置兜底帮不上忙。
type moduleErrorFixture struct{ spec provider.Spec }

func (p moduleErrorFixture) Spec() provider.Spec { return p.spec }

func (p moduleErrorFixture) ResolveMedia(ctx context.Context, host provider.Host, task provider.Task) (provider.Media, error) {
	return provider.Media{}, errors.New("站点连接被拒")
}

// 协议型站源模块取流失败时应透传模块错误，而不是落进内置兜底的
// 「未返回有效播放地址」误导文案（2026-11-30 剧果检测排查补的回归）。
func TestDuanjuProtocolModuleErrorPropagates(t *testing.T) {
	const id = "fixture-moderr"
	provider.Register(moduleErrorFixture{spec: provider.Spec{
		ID: id, Name: "模块报错夹具", Base: "https://moderr.example.test", Family: provider.FamilyDuanju, Category: provider.CategoryShortDrama,
	}})
	t.Cleanup(func() { provider.Unregister(id) })

	d := sourceFixtureDownloader(t, func(request *http.Request) (*http.Response, error) {
		t.Error("协议型站源兜底不应发出网络请求")
		return nil, errors.New("blocked")
	})
	_, err := d.resolveProviderMedia(context.Background(), Task{
		DramaID: id + ":d1",
		Chapter: Chapter{Source: id, ID: id + ":e1", VideoURL: "fixture-play://e1"},
	})
	if err == nil {
		t.Fatal("模块取流失败应返回错误")
	}
	if !strings.Contains(err.Error(), "模块取流失败") || !strings.Contains(err.Error(), "站点连接被拒") {
		t.Fatalf("应透传模块真实错误, got %q", err)
	}
	if strings.Contains(err.Error(), "未返回有效播放地址") {
		t.Fatalf("不应落入内置兜底文案, got %q", err)
	}
}

// 分集带网页页地址时（东片片形态），模块失败后仍走内置「播放页解析」兜底。
func TestDuanjuWebPageFallbackStillRunsAfterModuleError(t *testing.T) {
	const id = "fixture-moderr2"
	provider.Register(moduleErrorFixture{spec: provider.Spec{
		ID: id, Name: "网页兜底夹具", Base: "https://moderr2.example.test", Family: provider.FamilyDuanju, Category: provider.CategoryShortDrama,
	}})
	t.Cleanup(func() { provider.Unregister(id) })

	d := sourceFixtureDownloader(t, func(request *http.Request) (*http.Response, error) {
		return sourceFixtureResponse(request, 200, "<html><body>没有播放器的页面</body></html>"), nil
	})
	_, err := d.resolveProviderMedia(context.Background(), Task{
		DramaID: id + ":d1",
		Chapter: Chapter{Source: id, ID: id + ":e1", VideoURL: "fixture-play://e1", PageURL: "https://moderr2.example.test/page"},
	})
	if err == nil {
		t.Fatal("播放页无播放地址应返回错误")
	}
	if strings.Contains(err.Error(), "模块取流失败") {
		t.Fatalf("带页地址的分集应继续走内置兜底, got %q", err)
	}
	if !strings.Contains(err.Error(), "未返回有效播放地址") {
		t.Fatalf("兜底解析失败应报未返回有效播放地址, got %q", err)
	}
}
