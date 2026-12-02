package core

import (
	"testing"

	"duanjuapp/native/provider"
)

// TestHongguoModuleFamilyPreserved 验证清单显式声明 family=huangguo 的模块
// 覆盖注册后仍保持 FamilyHuangguo，isDuanjuProviderSource 为 false —— 否则
// provider_media.go 的 Duanju 分支会先命中并绕过 hongguo-cenc:// 解密取流。
// 在线 hongguo 模块（guoapp-modules v2.0.53+）的 manifest 已带该字段，
// 当前运行时若不解析它，线上保护措施等于失效。
func TestHongguoModuleFamilyPreserved(t *testing.T) {
	p := &jsModuleProvider{manifest: JSModuleManifest{
		ID:       "hongguo",
		Family:   "huangguo",
		Category: "shortDrama",
	}}
	if got := p.Spec().Family; got != provider.FamilyHuangguo {
		t.Fatalf("family = %s, want huangguo", got)
	}

	previous, had := provider.Get("hongguo")
	defer func() {
		provider.Unregister("hongguo")
		if had {
			provider.Register(previous)
		}
	}()
	provider.Register(p)
	if isDuanjuProviderSource("hongguo") {
		t.Fatal("family=huangguo 的红果模块被判为 Duanju，会绕过 CENC 取流分支")
	}
}

// TestModuleDefaultFamilyIsDuanju 保证未声明 family 的模块行为不变。
func TestModuleDefaultFamilyIsDuanju(t *testing.T) {
	for _, family := range []string{"", "duanju", "DUANJU"} {
		p := &jsModuleProvider{manifest: JSModuleManifest{ID: "demo", Family: family}}
		if got := p.Spec().Family; got != provider.FamilyDuanju {
			t.Errorf("family=%q -> %s, want duanju", family, got)
		}
	}
}
