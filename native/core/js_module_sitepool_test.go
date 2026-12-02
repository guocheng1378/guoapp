package core

import (
	"reflect"
	"testing"
	"time"

	"duanjuapp/native/provider"
)

// normalizeSiteCandidate 表驱动测试：清洗规则锁定（P1 站点池）。
func TestNormalizeSiteCandidate(t *testing.T) {
	cases := []struct {
		name string
		raw  string
		want string
	}{
		{name: "空串返回空", raw: "", want: ""},
		{name: "纯空白返回空", raw: "   ", want: ""},
		{name: "去尾斜杠", raw: "https://a.example.com/", want: "https://a.example.com"},
		{name: "去多级尾斜杠", raw: "https://a.example.com///", want: "https://a.example.com"},
		{name: "去首尾空白", raw: "  https://a.example.com  ", want: "https://a.example.com"},
		{name: "裸域名补https", raw: "a.example.com", want: "https://a.example.com"},
		{name: "裸域名带路径补https", raw: "a.example.com/api", want: "https://a.example.com/api"},
		{name: "http保留", raw: "http://a.example.com", want: "http://a.example.com"},
		{name: "非http协议拒绝", raw: "ftp://a.example.com", want: ""},
		{name: "伪协议拒绝", raw: "javascript:alert(1)", want: ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := normalizeSiteCandidate(tc.raw); got != tc.want {
				t.Fatalf("normalizeSiteCandidate(%q) = %q, want %q", tc.raw, got, tc.want)
			}
		})
	}
}

// sitePoolCandidates 表驱动测试：候选收集顺序与去重（覆盖→清单基址→hosts）。
func TestSitePoolCandidates(t *testing.T) {
	cases := []struct {
		name     string
		override string
		base     string
		hosts    []string
		want     []string
	}{
		{
			name: "覆盖优先基址次之hosts兜底",
			override: "https://ov.example.com",
			base:     "https://base.example.com",
			hosts:    []string{"h1.example.com", "h2.example.com"},
			want:     []string{"https://ov.example.com", "https://base.example.com", "https://h1.example.com", "https://h2.example.com"},
		},
		{
			name: "覆盖与基址重复只留一份",
			override: "https://same.example.com/",
			base:     "https://same.example.com",
			hosts:    []string{"same.example.com"},
			want:     []string{"https://same.example.com"},
		},
		{
			name: "空候选全跳过",
			override: "  ",
			base:     "",
			hosts:    []string{"", "   "},
			want:     []string{},
		},
		{
			name: "hosts内非法项跳过",
			override: "",
			base:     "https://base.example.com",
			hosts:    []string{"ftp://bad.example.com", "good.example.com"},
			want:     []string{"https://base.example.com", "https://good.example.com"},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := sitePoolCandidates(tc.override, tc.base, tc.hosts)
			if !reflect.DeepEqual(got, tc.want) {
				t.Fatalf("sitePoolCandidates = %v, want %v", got, tc.want)
			}
		})
	}
}

// orderSitesByHealth 表驱动测试：健康排序语义（P1 站点池）。
func TestOrderSitesByHealth(t *testing.T) {
	now := time.Now()
	cases := []struct {
		name    string
		cands   []string
		health  map[string]jsModuleSiteHealth
		want    []string
	}{
		{
			name:  "无记忆保持原序",
			cands: []string{"a", "b", "c"},
			health: map[string]jsModuleSiteHealth{},
			want:  []string{"a", "b", "c"},
		},
		{
			name:  "近期失败沉底",
			cands: []string{"a", "b", "c"},
			health: map[string]jsModuleSiteHealth{
				"b": {Fails: 1, LastFail: now.Add(-time.Minute)},
			},
			want: []string{"a", "c", "b"},
		},
		{
			name:  "沉底组按失败次数升序",
			cands: []string{"a", "b", "c", "d"},
			health: map[string]jsModuleSiteHealth{
				"a": {Fails: 3, LastFail: now.Add(-time.Minute)},
				"c": {Fails: 1, LastFail: now.Add(-time.Minute)},
			},
			want: []string{"b", "d", "c", "a"},
		},
		{
			name:  "冷却过期回到原位",
			cands: []string{"a", "b"},
			health: map[string]jsModuleSiteHealth{
				"a": {Fails: 2, LastFail: now.Add(-11 * time.Minute)},
			},
			want: []string{"a", "b"},
		},
		{
			name:  "成功清零后不沉底",
			cands: []string{"a", "b"},
			health: map[string]jsModuleSiteHealth{
				"a": {Fails: 0, LastFail: now.Add(-time.Minute), LastOK: now},
			},
			want: []string{"a", "b"},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := orderSitesByHealth(tc.cands, tc.health, now, siteFailureCooldown)
			if !reflect.DeepEqual(got, tc.want) {
				t.Fatalf("orderSitesByHealth = %v, want %v", got, tc.want)
			}
		})
	}
}

// 运行时级联测：preferredSites 池构建 + reportSite 回喂改变排序。
func TestPreferredSitesRuntime(t *testing.T) {
	const id = "sitepool-probe"
	provider.Register(preferredSiteSpecProvider{spec: provider.Spec{ID: id, Base: "https://spec.example.com"}})
	defer func() { provider.Register(preferredSiteSpecProvider{spec: provider.Spec{ID: id}}) }()

	d := &Downloader{client: nil}
	d.providerHosts = map[string]string{id: "https://ov.example.com"}
	manifest := JSModuleManifest{
		ID: id, Name: "探针", Version: "1.0.0", API: 1,
		BaseURL: "https://base.example.com",
		Hosts:   []string{"h1.example.com", "h2.example.com"},
	}
	runtime, err := newJSModuleRuntime(d, manifest, `
		module.exports = {
			pool: function () { return host.preferredSites(); },
			report: function (url, ok) { host.reportSite(url, ok); return host.preferredSites(); }
		};
	`)
	if err != nil {
		t.Fatalf("runtime load: %v", err)
	}
	var pool []string
	if err := runtime.call(nil, d.host(), "pool", &pool); err != nil {
		t.Fatalf("pool call: %v", err)
	}
	want := []string{"https://ov.example.com", "https://base.example.com", "https://h1.example.com", "https://h2.example.com"}
	if !reflect.DeepEqual(pool, want) {
		t.Fatalf("pool = %v, want %v", pool, want)
	}
	// 回喂失败后：h1 沉底，其余保持原序。
	var after []string
	if err := runtime.call(nil, d.host(), "report", &after, "https://h1.example.com", false); err != nil {
		t.Fatalf("report call: %v", err)
	}
	wantAfter := []string{"https://ov.example.com", "https://base.example.com", "https://h2.example.com", "https://h1.example.com"}
	if !reflect.DeepEqual(after, wantAfter) {
		t.Fatalf("after report = %v, want %v", after, wantAfter)
	}
	// 再报成功：清零，回到原位。
	if err := runtime.call(nil, d.host(), "report", &after, "https://h1.example.com", true); err != nil {
		t.Fatalf("report ok call: %v", err)
	}
	if !reflect.DeepEqual(after, want) {
		t.Fatalf("after ok report = %v, want %v", after, want)
	}
}
