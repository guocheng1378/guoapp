package core

import (
	"testing"

	"duanjuapp/native/provider"
)

// preferredSiteSpecProvider 测试用站源：只承载 Spec，便于按 ID 覆盖注册。
type preferredSiteSpecProvider struct{ spec provider.Spec }

func (p preferredSiteSpecProvider) Spec() provider.Spec { return p.spec }

// preferredSite 契约测试（P1 站点池改造前置基线）：锁定「宿主覆盖优先、
// 无覆盖回退规格基址、未注册源一律空串、空白与尾斜杠清洗」的现有行为。
// P1 改动不得改变这些结果。
func TestPreferredSiteContract(t *testing.T) {
	// 注册一个带基址的探针源：duanjuBaseURL 对未注册源直接返回空串，
	// 覆盖只在源已注册时生效（source_constants.go 的短路顺序）。
	const id = "preferredsite-probe"
	provider.Register(preferredSiteSpecProvider{spec: provider.Spec{ID: id, Base: "https://spec.example.com"}})
	defer func() { provider.Register(preferredSiteSpecProvider{spec: provider.Spec{ID: id}}) }()

	cases := []struct {
		name     string
		override string
		want     string
	}{
		{name: "无覆盖回退规格基址", override: "", want: "https://spec.example.com"},
		{name: "覆盖优先于规格基址", override: "https://a.example.com", want: "https://a.example.com"},
		{name: "覆盖去尾斜杠", override: "https://a.example.com/", want: "https://a.example.com"},
		{name: "覆盖去多级尾斜杠", override: "https://a.example.com///", want: "https://a.example.com"},
		// 现状怪癖：空白覆盖非空即短路，清洗后成空串，不回退规格基址。
		// P1 站点池按此口径对齐，不改单值行为。
		{name: "覆盖仅空白清洗后为空串", override: "   ", want: ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			d := &Downloader{client: nil}
			if tc.override != "" {
				d.providerHosts = map[string]string{id: tc.override}
			}
			manifest := JSModuleManifest{ID: id, Name: "探针", Version: "1.0.0", API: 1}
			runtime, err := newJSModuleRuntime(d, manifest, `
				module.exports = { probe: function () { return host.preferredSite(); } };
			`)
			if err != nil {
				t.Fatalf("runtime load: %v", err)
			}
			var got string
			if err := runtime.call(nil, d.host(), "probe", &got); err != nil {
				t.Fatalf("probe call: %v", err)
			}
			if got != tc.want {
				t.Fatalf("preferredSite() = %q, want %q", got, tc.want)
			}
		})
	}
}

// 未注册源：即使设了覆盖也返回空串（duanjuBaseURL 对未知源短路）。
func TestPreferredSiteUnregisteredSource(t *testing.T) {
	d := &Downloader{client: nil}
	d.providerHosts = map[string]string{"no-such-source": "https://a.example.com"}
	manifest := JSModuleManifest{ID: "no-such-source", Name: "探针", Version: "1.0.0", API: 1}
	runtime, err := newJSModuleRuntime(d, manifest, `
		module.exports = { probe: function () { return host.preferredSite(); } };
	`)
	if err != nil {
		t.Fatalf("runtime load: %v", err)
	}
	var got string
	if err := runtime.call(nil, d.host(), "probe", &got); err != nil {
		t.Fatalf("probe call: %v", err)
	}
	if got != "" {
		t.Fatalf("unregistered source preferredSite() = %q, want empty", got)
	}
}
