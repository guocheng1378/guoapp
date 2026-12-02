package core

import (
	"net/url"
	"testing"

	"duanjuapp/native/provider"
)

// fingerprintSpecProvider 测试用站源：只承载 Spec，便于按 ID 覆盖注册。
type fingerprintSpecProvider struct{ spec provider.Spec }

func (p fingerprintSpecProvider) Spec() provider.Spec { return p.spec }

// TestBrowserFingerprintFollowsRegisteredSources 验证浏览器指纹按当前注册
// 站源实时匹配：传输层创建早于模块注册，一次性快照永远看不到后装的模块；
// 每次请求现查注册表，安装、升级（覆盖注册）、卸载后即时生效。
func TestBrowserFingerprintFollowsRegisteredSources(t *testing.T) {
	const id = "fp-realtime-test"
	address, _ := url.Parse("https://media.fp-test.example/v.mp4")

	// 未注册时：即使域名长得像站源也不走浏览器指纹。
	if browserTransportSourceMatches(address) {
		t.Fatal("unregistered source must not use browser fingerprint")
	}

	// 注册声明 browserFingerprint 的站源后立即生效（Base 命中）。
	provider.Register(fingerprintSpecProvider{spec: provider.Spec{ID: id, Base: "https://media.fp-test.example", Browser: true}})
	defer func() {
		// 用同 ID 覆盖回不带指纹的空 Spec，等价于卸载后指纹失效。
		provider.Register(fingerprintSpecProvider{spec: provider.Spec{ID: id}})
	}()
	if !browserTransportSourceMatches(address) {
		t.Fatal("registered source with browser fingerprint must match")
	}

	// Referer 也能命中。
	refererOnly, _ := url.Parse("https://cdn.fp-test.example/seg.ts")
	provider.Register(fingerprintSpecProvider{spec: provider.Spec{ID: id, Referer: "https://cdn.fp-test.example/", Browser: true}})
	if !browserTransportSourceMatches(refererOnly) {
		t.Fatal("registered source referer host must match")
	}

	// 覆盖注册（模拟升级成不带指纹的版本）后立即失效。
	provider.Register(fingerprintSpecProvider{spec: provider.Spec{ID: id, Base: "https://media.fp-test.example"}})
	if browserTransportSourceMatches(address) {
		t.Fatal("upgraded source without fingerprint declaration must stop matching")
	}
}

// TestBrowserFingerprintMatchesModuleHosts 验证模块清单声明的 hosts 精确
// 匹配（baseUrl 之外的媒体域名也要走浏览器指纹）。
func TestBrowserFingerprintMatchesModuleHosts(t *testing.T) {
	module := &jsModuleProvider{manifest: JSModuleManifest{
		ID:                 "fp-module-test",
		BrowserFingerprint: true,
		Hosts:              []string{"media.fp-module.example"},
	}}
	provider.Register(module)
	defer provider.Register(fingerprintSpecProvider{spec: provider.Spec{ID: "fp-module-test"}})

	address, _ := url.Parse("https://media.fp-module.example/v.mp4")
	if !browserTransportSourceMatches(address) {
		t.Fatal("module manifest hosts must match exactly")
	}
	// 子域名不算命中：清单 hosts 是精确匹配，不是后缀匹配。
	subdomain, _ := url.Parse("https://cdn.media.fp-module.example/v.mp4")
	if browserTransportSourceMatches(subdomain) {
		t.Fatal("module manifest hosts must not match subdomains")
	}
	// 模块未声明 browserFingerprint 时，hosts 不触发指纹。
	silent := &jsModuleProvider{manifest: JSModuleManifest{
		ID:    "fp-module-test",
		Hosts: []string{"media.fp-module.example"},
	}}
	provider.Register(silent)
	if browserTransportSourceMatches(address) {
		t.Fatal("module without browserFingerprint declaration must not match")
	}
}
