package core

import (
	"testing"

	"github.com/dop251/goja"
)

// TestMergeModuleRoutesCompletesMetadataAndAppends 验证模块线路表合并进
// 起播线路表的纯函数行为：同 URL 补全线路名/官方标记，新 URL 追加，
// 空 URL 跳过，无变化时返回 false。
func TestMergeModuleRoutesCompletesMetadataAndAppends(t *testing.T) {
	// 同 URL：起播路径丢失的线路名/官方标记被模块版补全。
	existing := []providerMedia{
		{URL: "https://cdn.test/a.m3u8", Quality: 1080},
		{URL: "https://cdn.test/b.m3u8", Label: "已有名字", Quality: 720},
	}
	options := []providerMedia{
		{URL: "https://cdn.test/a.m3u8", Label: "魔都资源", Official: true, Quality: 1080},
		{URL: "https://cdn.test/c.m3u8", Label: "新线路", Quality: 480},
		{URL: "", Label: "空地址应跳过"},
	}
	merged, changed := mergeModuleRoutes(existing, options)
	if !changed {
		t.Fatal("merge must report changes when metadata is completed or appended")
	}
	if len(merged) != 3 {
		t.Fatalf("new URL must be appended: %+v", merged)
	}
	if merged[0].Label != "魔都资源" || !merged[0].Official {
		t.Fatalf("same-URL entry must inherit module metadata: %+v", merged[0])
	}
	if merged[1].Label != "已有名字" {
		t.Fatalf("existing label must not be overwritten: %+v", merged[1])
	}
	if merged[2].Label != "新线路" || merged[2].Official {
		t.Fatalf("appended entry must keep its own metadata: %+v", merged[2])
	}

	// 无变化：线路名与官方标记都已齐备时返回 false。
	stable := []providerMedia{{URL: "https://cdn.test/a.m3u8", Label: "魔都资源", Official: true}}
	if _, changed := mergeModuleRoutes(stable, []providerMedia{{URL: "https://cdn.test/a.m3u8", Label: "魔都资源", Official: true}}); changed {
		t.Fatal("merge must not report changes when metadata is already complete")
	}
}

// TestModuleMediaMappingPreservesLabelAndOfficial 验证模块媒体结构映射到
// provider.Media 时线路名与官方标记不丢失（起播链路此前整列无名的根因）。
func TestModuleMediaMappingPreservesLabelAndOfficial(t *testing.T) {
	media := jsModuleMedia{
		URL: "https://cdn.test/a.m3u8", Quality: 1080,
		Label: "1080P-官方D · 日语", Official: true,
		Variants: []jsModuleMedia{{URL: "https://cdn.test/b.m3u8", Label: "备用线"}},
	}
	converted := media.providerMedia()
	if converted.Label != "1080P-官方D · 日语" || !converted.Official {
		t.Fatalf("label/official lost in jsModuleMedia mapping: %+v", converted)
	}
	if len(converted.Variants) != 1 || converted.Variants[0].Label != "备用线" || converted.Variants[0].Official {
		t.Fatalf("variant metadata mapping broken: %+v", converted.Variants)
	}
}

// TestJsProviderMediaParsesOfficialAndMediaMapRoundtrip 验证 goja 侧 media
// 对象的 official 布尔解析，以及 jsMediaMap 把 label/official 回传模块。
func TestJsProviderMediaParsesOfficialAndMediaMapRoundtrip(t *testing.T) {
	vm := goja.New()

	// official:true 被解析进 providerMedia。
	value, _ := vm.RunScript("official.js", `({url:"https://cdn.test/a.m3u8", label:"魔都资源", official:true})`)
	media := jsProviderMediaFromValue(vm, value, 0)
	if media.Label != "魔都资源" || !media.Official {
		t.Fatalf("official/label not parsed: %+v", media)
	}

	// 缺省（未声明）时 official 为 false，与 Dart 侧解析口径一致。
	value, _ = vm.RunScript("plain.js", `({url:"https://cdn.test/a.m3u8"})`)
	media = jsProviderMediaFromValue(vm, value, 0)
	if media.Official {
		t.Fatalf("official must default to false: %+v", media)
	}

	// jsMediaMap 回传：有 label/official 时带上，没有时不出现键。
	mapped := jsMediaMap(providerMedia{URL: "https://cdn.test/a.m3u8", Label: "魔都资源", Official: true})
	if mapped["label"] != "魔都资源" || mapped["official"] != true {
		t.Fatalf("jsMediaMap must pass label/official back: %+v", mapped)
	}
	mapped = jsMediaMap(providerMedia{URL: "https://cdn.test/a.m3u8"})
	if _, has := mapped["label"]; has {
		t.Fatalf("jsMediaMap must omit empty label: %+v", mapped)
	}
	if _, has := mapped["official"]; has {
		t.Fatalf("jsMediaMap must omit false official: %+v", mapped)
	}
}
