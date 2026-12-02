package provider

import (
	"context"
	"testing"
)

func TestCanonicalRecognizesAliasesAndPreservesUnknownInput(t *testing.T) {
	cases := map[string]string{
		"星芽":              SourceYaguo,
		"七猫":              SourceMaoguo,
		"huangguo":        SourceHuangguoAI,
		"huangguoai.com":  SourceHuangguoAI,
		"www.yeguodj.com": SourceYeguo,
		"360":             Source360ZY,
		"cloudfront":      SourceCloudFront,
		// 真果·鉴（dongpiandi）已改为 JS 模块在线分发，不再进核心 Go 注册表：
		// 别名表里没有它，Canonical 原样保留输入（与未知源同口径）。
	}
	for input, want := range cases {
		if got := Canonical(input); got != want {
			t.Fatalf("canonical(%q) = %q, want %q", input, got, want)
		}
	}
	if got := Canonical("真果·鉴"); got != "真果·鉴" {
		t.Fatalf("module-distributed source must keep its input, got %q", got)
	}
	if got := Canonical("UnknownName"); got != "UnknownName" {
		t.Fatalf("unknown source must keep its input, got %q", got)
	}
	if got := Canonical(""); got != "" {
		t.Fatalf("empty source must stay empty, got %q", got)
	}
}

func TestForHostResolvesExactAndSuffixRules(t *testing.T) {
	cases := map[string]string{
		"api-store.qmplaylet.com": SourceMaoguo,
		"u.shytkjgs.com":          SourceYaguo,
		"huangguo.video":          "",
		"door.ediayikma.cc":       SourceHuangguoAI,
		"node.agdkczeyx.cc":       SourceHuangguoAI,
		"line1.buxefaex.cc":       SourceYeguo,
		"mirror.fzchosdi.cc":      SourceYeguo,
		"adviser.awlaxemk.cc":     SourceYeguo,
		"dsf23.vuenadqi.cc":       SourceYeguo,
		"line.ocdjlxow.cc":        SourceYeguo,
		"caiji.moduapi.cc":        SourceModu,
		"dash-agdkczeyx.cc":       "",
		"none.example.com":        "",
	}
	for host, want := range cases {
		if got := ForHost(host); got != want {
			t.Fatalf("ForHost(%q) = %q, want %q", host, got, want)
		}
	}
}

func TestEveryRegisteredSourceOwnsIdentity(t *testing.T) {
	// 动态注册的自定义源（custom- 前缀，core 包经 config.source 注册）不参与
	// 静态断言：数量与身份校验只针对内置 sourceEntries。
	builtin := 0
	seen := map[string]bool{}
	for _, p := range All() {
		spec := p.Spec()
		if IsCustomSourceID(spec.ID) {
			continue
		}
		builtin++
		if spec.ID == "" || seen[spec.ID] {
			t.Fatalf("duplicate or empty source id %q", spec.ID)
		}
		seen[spec.ID] = true
		if Canonical(spec.ID) != spec.ID {
			t.Fatalf("source %q is not canonical", spec.ID)
		}
		if spec.Name == "" || spec.Base == "" {
			t.Fatalf("source %q misses name or base", spec.ID)
		}
		if spec.Category != CategoryShortDrama && spec.Category != CategoryVideo && spec.Category != CategoryAdult {
			t.Fatalf("source %q has no content category", spec.ID)
		}
		if spec.Family != FamilyDuanju && spec.Family != FamilyHuangguo {
			t.Fatalf("source %q has no family", spec.ID)
		}
	}
	if builtin != len(sourceEntries) {
		t.Fatalf("registry holds %d builtin providers, want %d", builtin, len(sourceEntries))
	}
}

func TestContentCategoriesSplitShortDramaFromVideo(t *testing.T) {
	// 黄豆（huangdou）与真果·鉴（dongpiandi）已改为 JS 模块在线分发，
	// 不再是核心 Go provider，SpecOf 查不到 → 从分类断言中移除。
	shortDrama := []string{SourceHongguo, SourceHuangju, SourceHuangguoAI, SourceYeguo,
		SourceYaguo, SourceMaoguo, SourceFanguo, SourceHeguo, SourceXingguo,
		SourceHuaguo, SourceWangguo, SourceFaguo, SourceWuguo}
	video := []string{SourceCloudFront, SourceYingshigongchang, Source360ZY, SourceModu,
		SourceDytt, SourceShandian, SourceHongniu, SourceNiuniuZY, SourceWsyzy, SourceYunzhui}
	for _, id := range shortDrama {
		if spec, _ := SpecOf(id); spec.Category != CategoryShortDrama {
			t.Fatalf("%s must be a short drama source, got %q", id, spec.Category)
		}
	}
	for _, id := range video {
		if spec, _ := SpecOf(id); spec.Category != CategoryVideo {
			t.Fatalf("%s must be a video source, got %q", id, spec.Category)
		}
	}
}

func TestFamiliesKeepDuanjuRegistrySeparate(t *testing.T) {
	// 真果·鉴（dongpiandi）已改为 JS 模块分发，不再在核心注册表里。
	for _, id := range []string{SourceYaguo, SourceNiuniuZY} {
		if !DuanjuSource(id) {
			t.Fatalf("%s must belong to the duanju family", id)
		}
	}
	if DuanjuSource(SourceHongguo) || DuanjuSource(SourceHuangju) {
		t.Fatal("huangguo family leaked into the duanju registry")
	}
	if DuanjuSource("unknown") {
		t.Fatal("unknown source must not belong to any family")
	}
}

func TestAvailableFollowsRegistryOnly(t *testing.T) {
	// 红果鉴（单源）变体已删除：注册表命中即可用，不再有全源门控。
	if !Available(SourceHongguo) || !Available(SourceHuangju) || !Available(SourceYaguo) {
		t.Fatal("registered sources must stay available")
	}
	if Available("unknown-source") {
		t.Fatal("unregistered source must never be available")
	}
}

type overrideProvider struct {
	spec Spec
}

func (p overrideProvider) Spec() Spec { return p.spec }

type cataloguerStub struct{}

func (cataloguerStub) Spec() Spec { return Spec{ID: SourceYaguo} }
func (cataloguerStub) Categories(context.Context, Host) ([]CatalogCategory, error) {
	return nil, nil
}
func (cataloguerStub) CatalogPage(context.Context, Host, int, string, string) ([]Drama, bool, error) {
	return nil, false, nil
}

func TestRegisterOverridesAndRestores(t *testing.T) {
	builtin, found := SpecOf(SourceYaguo)
	if !found {
		t.Fatal("builtin yaguo spec is missing")
	}
	Register(overrideProvider{spec: builtin})
	if _, ok := Get(SourceYaguo); !ok {
		t.Fatal("override registration was rejected")
	}
	if _, ok := SpecOf(SourceYaguo); !ok {
		t.Fatal("spec lookup lost the override")
	}
	Register(specProvider{spec: builtin})
	restored, ok := Get(SourceYaguo)
	if !ok {
		t.Fatal("builtin provider was not restored")
	}
	if _, addressed := restored.(Cataloguer); addressed {
		t.Fatal("spec-only provider must not advertise capabilities")
	}
	var _ Cataloguer = cataloguerStub{}
}

// 在线模块以同 id 覆盖内置核心源后，Unregister 会连同内置注册项一起删掉；
// RestoreBuiltin 必须把红果连同别名/域名一起还原，否则卸载后「不能播放」。
func TestRestoreBuiltinHongguoAfterModuleUnregister(t *testing.T) {
	original, had := Get(SourceHongguo)
	if !had {
		t.Fatal("红果内置源初始应存在")
	}
	if !Unregister(SourceHongguo) {
		t.Fatal("unregister failed")
	}
	if _, found := Get(SourceHongguo); found {
		t.Fatal("unregister 后红果仍在注册表")
	}
	if !RestoreBuiltin(SourceHongguo) {
		t.Fatal("RestoreBuiltin 应成功")
	}
	restored, found := Get(SourceHongguo)
	if !found || restored.Spec().Family != FamilyHuangguo {
		t.Fatalf("恢复后红果 family 不符, found=%v", found)
	}
	if got := Canonical("hongguoduanju.com"); got != SourceHongguo {
		t.Fatalf("恢复后别名失效: %q", got)
	}
	if got := ForHost("www.hongguoduanju.com"); got != SourceHongguo {
		t.Fatalf("恢复后域名失效: %q", got)
	}
	if IsRegistered(SourceHongguo) {
		t.Fatal("恢复的是 spec-only 内置源，不应标记为实现")
	}
	// 还原现场供其它用例使用。
	Unregister(SourceHongguo)
	if had {
		Register(original)
	}
}

func TestRestoreBuiltinRejectsUnknownID(t *testing.T) {
	if RestoreBuiltin("not-a-builtin-source") {
		t.Fatal("非内置 id 不应恢复")
	}
}
