package core

import (
	"context"
	"errors"
	"net/http"
	"strings"
	"testing"

	"duanjuapp/native/provider"
)

// warningCatalogFixture 模拟「目录拿到剧集但部分请求失败」的站源：发现页会
// 照常展示剧集并挂一条警告，检测不应把这种源整体判成失败。
type warningCatalogFixture struct{ spec provider.Spec }

func (p warningCatalogFixture) Spec() provider.Spec { return p.spec }

func (p warningCatalogFixture) Categories(ctx context.Context, host provider.Host) ([]provider.CatalogCategory, error) {
	return []provider.CatalogCategory{{ID: "all", Name: "全部"}}, nil
}

func (p warningCatalogFixture) CatalogPage(ctx context.Context, host provider.Host, page int, category, query string) ([]provider.Drama, bool, error) {
	return []provider.Drama{{ID: "w1", Title: "警告源剧集"}}, false, errors.New("部分分类加载失败")
}

func TestSourceHealthKeepsWarningCatalogAsPass(t *testing.T) {
	const id = "fixture-warnsource"
	provider.Register(warningCatalogFixture{spec: provider.Spec{
		ID: id, Name: "警告源夹具", Base: "https://warnsource.example.test", Family: provider.FamilyDuanju, Category: provider.CategoryShortDrama,
	}})
	t.Cleanup(func() { provider.Unregister(id) })

	engine := sourceFixtureEngine(t, func(request *http.Request) (*http.Response, error) {
		t.Error("警告源不应发出网络请求")
		return nil, errors.New("blocked")
	})
	if err := engine.checkSource(context.Background(), id, nativeDrama{}, false); err != nil {
		t.Fatalf("带警告的目录被检测判失败: %v", err)
	}
	health := engine.sourceStatus(id).Health
	if health == nil || health.State != "catalogOnly" {
		t.Fatalf("health = %+v, 想要 catalogOnly", health)
	}
	if len(health.Steps) != 1 || health.Steps[0].State != "ok" {
		t.Fatalf("steps = %+v, 想要目录步骤通过", health.Steps)
	}
	if !strings.Contains(health.Steps[0].Message, "站点提示") || !strings.Contains(health.Steps[0].Message, "部分分类加载失败") {
		t.Errorf("step message = %q, 想要附带警告说明", health.Steps[0].Message)
	}
}
