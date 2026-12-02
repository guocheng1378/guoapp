package core

import (
	"strings"
	"testing"

	"duanjuapp/native/provider"
)

func customSourceEntry(id, name, url string) map[string]any {
	return map[string]any{
		"id":   id,
		"name": name,
		"url":  url,
	}
}

func clearCustomSources() {
	_, _ = applyCustomSources([]any{})
}

func TestApplyCustomSourcesRegistersAndUnregisters(t *testing.T) {
	t.Cleanup(clearCustomSources)
	ids, err := applyCustomSources([]any{
		customSourceEntry("custom-aaaa1111", "测试源A", "https://a.example.com"),
		customSourceEntry("custom-bbbb2222", "测试源B", "http://b.example.com/"),
	})
	if err != nil {
		t.Fatalf("注册自定义源失败: %v", err)
	}
	if len(ids) != 2 {
		t.Fatalf("applied ids = %v, want 2 entries", ids)
	}
	spec, found := provider.SpecOf("custom-aaaa1111")
	if !found {
		t.Fatal("custom-aaaa1111 must be registered after apply")
	}
	if spec.Name != "测试源A" {
		t.Fatalf("spec name = %q, want 测试源A", spec.Name)
	}
	if spec.Base != "https://a.example.com" {
		t.Fatalf("spec base = %q, want trailing slash trimmed", spec.Base)
	}
	if spec.Category != provider.CategoryShortDrama {
		t.Fatalf("default category = %q, want shortDrama", spec.Category)
	}
	if spec.Family != provider.FamilyDuanju {
		t.Fatalf("custom family = %q, want duanju", spec.Family)
	}
	if !provider.Available("custom-aaaa1111") {
		t.Fatal("custom source must be available")
	}
	if !provider.KnownSource("custom-bbbb2222") {
		t.Fatal("custom-bbbb2222 must be registered")
	}
	if _, isCataloguer := provider.Get("custom-aaaa1111"); !isCataloguer {
		t.Fatal("registered custom source must be retrievable")
	}

	// 同 ID 重发 = 更新（名称/地址覆盖），不产生重复。
	if _, err := applyCustomSources([]any{
		customSourceEntry("custom-aaaa1111", "测试源A改", "https://a2.example.com"),
	}); err != nil {
		t.Fatalf("re-apply failed: %v", err)
	}
	spec, _ = provider.SpecOf("custom-aaaa1111")
	if spec.Name != "测试源A改" || spec.Base != "https://a2.example.com" {
		t.Fatalf("re-apply must overwrite spec, got %+v", spec)
	}
	if provider.KnownSource("custom-bbbb2222") {
		t.Fatal("source dropped from the list must be unregistered")
	}

	// 空列表 = 清空全部自定义源。
	if _, err := applyCustomSources([]any{}); err != nil {
		t.Fatalf("clear failed: %v", err)
	}
	if provider.KnownSource("custom-aaaa1111") {
		t.Fatal("empty list must unregister every custom source")
	}
}

func TestApplyCustomSourcesRejectsInvalidEntries(t *testing.T) {
	t.Cleanup(clearCustomSources)
	cases := []struct {
		label string
		list  []any
	}{
		{"URL 非法", []any{customSourceEntry("custom-aaaa1111", "测试源", "ftp://x.example.com")}},
		{"URL 缺 host", []any{customSourceEntry("custom-aaaa1111", "测试源", "https://")}},
		{"ID 非 custom 前缀", []any{customSourceEntry("hongguo", "冒充红果", "https://a.example.com")}},
		{"ID 模式非法", []any{customSourceEntry("custom-大写AB", "测试源", "https://a.example.com")}},
		{"ID 过短", []any{customSourceEntry("custom-a1", "测试源", "https://a.example.com")}},
		{"名称为空", []any{customSourceEntry("custom-aaaa1111", "   ", "https://a.example.com")}},
		{"名称过长", []any{customSourceEntry("custom-aaaa1111", strings.Repeat("名", 33), "https://a.example.com")}},
		// 「分类非法」不再拒绝整条源：category 已改自动归一
		// （normalizeCustomCategory），非标准值按别名/名称识别或回落短剧，
		// 由 TestParseCustomSourceLenientCategory 锁定。
		{"typeId 非法", []any{map[string]any{
			"id": "custom-aaaa1111", "name": "测试源", "url": "https://a.example.com", "typeId": "1;drop",
		}}},
		{"ID 重复", []any{
			customSourceEntry("custom-aaaa1111", "A", "https://a.example.com"),
			customSourceEntry("custom-aaaa1111", "B", "https://b.example.com"),
		}},
		{"条目不是对象", []any{"custom-aaaa1111"}},
	}
	for _, tc := range cases {
		if _, err := applyCustomSources(tc.list); err == nil {
			t.Fatalf("%s: must be rejected", tc.label)
		}
	}
	// 超上限（17 条）整体拒绝。
	oversize := make([]any, 0, customSourceLimit+1)
	for i := 0; i <= customSourceLimit; i++ {
		oversize = append(oversize, customSourceEntry(
			"custom-"+string(rune('a'+i%26))+string(rune('a'+i/26))+"aa1", "源", "https://a.example.com"))
	}
	if _, err := applyCustomSources(oversize); err == nil {
		t.Fatal("over-limit list must be rejected")
	}
	// 整段语义：一条非法 → 连前面合法的也不生效。
	if _, err := applyCustomSources([]any{
		customSourceEntry("custom-cccc3333", "合法源", "https://c.example.com"),
		customSourceEntry("custom-bad url", "非法 ID", "https://d.example.com"),
	}); err == nil {
		t.Fatal("one invalid entry must fail the whole batch")
	}
	if provider.KnownSource("custom-cccc3333") {
		t.Fatal("whole-batch semantics: valid entry must not be registered when a sibling is invalid")
	}
}

func TestNormalizeCustomSourceBase(t *testing.T) {
	cases := []struct {
		in   string
		want string
	}{
		{"https://host.example/api.php/provide/vod/?ac=videolist", "https://host.example"},
		{"https://host.example/api.php/provide/vod?at=json", "https://host.example"},
		{"https://host.example/cms/api.php/provide/vod", "https://host.example/cms"},
		{"https://host.example/provide/vod/", "https://host.example"},
		{"https://host.example/maccms/", "https://host.example/maccms"},
		{"https://host.example/", "https://host.example"},
		{"http://host.example:8080/api.php/provide/vod?ac=list", "http://host.example:8080"},
		{"ftp://host.example/api.php/provide/vod", "ftp://host.example/api.php/provide/vod"},
	}
	for _, tc := range cases {
		if got := normalizeCustomSourceBase(tc.in); got != tc.want {
			t.Fatalf("normalize(%q) = %q, want %q", tc.in, got, tc.want)
		}
		if got := normalizeCustomSourceBase(tc.want); got != tc.want {
			t.Fatalf("normalize must be idempotent: normalize(%q) = %q", tc.want, got)
		}
	}
}

func TestApplyCustomSourcesNormalizesFullAPIURL(t *testing.T) {
	t.Cleanup(clearCustomSources)
	if _, err := applyCustomSources([]any{
		customSourceEntry("custom-normal1111", "完整接口地址", "https://full.example.com/api.php/provide/vod/?ac=videolist"),
	}); err != nil {
		t.Fatalf("register with full api url failed: %v", err)
	}
	spec, found := provider.SpecOf("custom-normal1111")
	if !found {
		t.Fatal("custom-normal1111 must be registered")
	}
	if spec.Base != "https://full.example.com" {
		t.Fatalf("spec base = %q, want normalized root (otherwise Go appends /api.php/provide/vod twice)", spec.Base)
	}
}

// TestNormalizeCustomCategory 分类自动归一：标准值、常见别名、名称猜测、
// 兜底四档都要落对；与 Dart 端 CustomSourceSpec.normalizeCategory 同规则。
func TestNormalizeCustomCategory(t *testing.T) {
	cases := []struct {
		name     string
		raw      any
		source   string
		expected provider.Category
	}{
		{"标准视频", "video", "随便", provider.CategoryVideo},
		{"标准短剧", "shortDrama", "随便", provider.CategoryShortDrama},
		{"标准成人", "adult", "随便", provider.CategoryAdult},
		{"带空格标准值", "  video  ", "随便", provider.CategoryVideo},
		{"英文别名电影", "movie", "随便", provider.CategoryVideo},
		{"中文别名影视", "影视", "随便", provider.CategoryVideo},
		{"拼音别名", "dianying", "随便", provider.CategoryVideo},
		{"短剧拼音", "duanju", "随便", provider.CategoryShortDrama},
		{"成人别名", "r18", "随便", provider.CategoryAdult},
		{"大小写归一", "MOVIE", "随便", provider.CategoryVideo},
		{"名称含短剧", nil, "某某短剧库", provider.CategoryShortDrama},
		{"名称含影视", nil, "爱看机器人影视", provider.CategoryVideo},
		{"名称含成人", nil, "某福利站", provider.CategoryAdult},
		{"字段非法按名称猜", "未知类型", "某某影院", provider.CategoryVideo},
		{"全缺回落短剧", nil, "某某站", provider.CategoryShortDrama},
		{"非字符串回落短剧", 42, "某某站", provider.CategoryShortDrama},
	}
	for _, c := range cases {
		if got := normalizeCustomCategory(c.raw, c.source); got != c.expected {
			t.Errorf("normalizeCustomCategory(%v, %q) = %q, want %q", c.raw, c.source, got, c.expected)
		}
	}
}

// TestParseCustomSourceLenientCategory 分类字段写错不再拒绝整条源：
// 之前非标准值会让整条源被跳过，现在按自动归一处理（修「爱看机器人
// 视频源落到短剧类」这类配置缺标准分类字段的场景）。
func TestParseCustomSourceLenientCategory(t *testing.T) {
	entry := map[string]any{
		"id":       "custom-a1b2c3d4e5f6",
		"name":     "爱看机器人影视",
		"url":      "https://example.com",
		"category": "movie",
	}
	spec, ok := parseCustomSourceSpec(entry)
	if !ok {
		t.Fatalf("非标准 category 不应拒绝整条源")
	}
	if spec.category != provider.CategoryVideo {
		t.Errorf("category = %q, want %q", spec.category, provider.CategoryVideo)
	}
}

func TestApplyCustomSourcesExplicitCategoryAndTypeID(t *testing.T) {
	t.Cleanup(clearCustomSources)
	if _, err := applyCustomSources([]any{map[string]any{
		"id":       "custom-dddd4444",
		"name":     "视频自定义源",
		"url":      "https://v.example.com",
		"category": "video",
		"typeId":   "42",
	}}); err != nil {
		t.Fatalf("register with explicit fields failed: %v", err)
	}
	spec, found := provider.SpecOf("custom-dddd4444")
	if !found {
		t.Fatal("custom-dddd4444 must be registered")
	}
	if spec.Category != provider.CategoryVideo {
		t.Fatalf("category = %q, want video", spec.Category)
	}
	if _, isCataloguer := provider.Get("custom-dddd4444"); !isCataloguer {
		t.Fatal("custom source must expose the cataloguer capability")
	}
}

func TestParseCustomSourceHeaders(t *testing.T) {
	headers, ok := parseCustomSourceHeaders(map[string]any{
		"User-Agent": "UA-Custom",
		"Referer":    "https://cms.test/",
	})
	if !ok || headers["User-Agent"] != "UA-Custom" || headers["Referer"] != "https://cms.test/" {
		t.Fatalf("合法请求头解析失败：ok=%v headers=%v", ok, headers)
	}
	if headers, ok := parseCustomSourceHeaders(nil); !ok || headers != nil {
		t.Fatalf("缺省请求头应返回 nil：ok=%v headers=%v", ok, headers)
	}
	invalid := []map[string]any{
		{"Host": "evil.test"},
		{"Content-Length": "1"},
		{"Bad Name": "x"},
		{"X": "a\r\nX-Evil: 1"},
		{"X": 123},
		{"X": ""},
	}
	for _, entry := range invalid {
		if _, ok := parseCustomSourceHeaders(entry); ok {
			t.Fatalf("非法请求头必须拒绝：%v", entry)
		}
	}
	tooMany := map[string]any{}
	for i := 0; i < 9; i++ {
		tooMany[string(rune('A'+i))] = "v"
	}
	if _, ok := parseCustomSourceHeaders(tooMany); ok {
		t.Fatal("超过 8 条请求头必须拒绝")
	}
}

func TestApplyCustomSourcesCarriesHeaders(t *testing.T) {
	t.Cleanup(clearCustomSources)
	_, err := applyCustomSources([]any{map[string]any{
		"id":   "custom-header1111",
		"name": "带头源",
		"url":  "https://header.example.com",
		"headers": map[string]any{
			"User-Agent": "UA-Custom",
			"X-Token":    "abc",
		},
	}})
	if err != nil {
		t.Fatalf("带头源注册失败：%v", err)
	}
	spec, found := provider.SpecOf("custom-header1111")
	if !found {
		t.Fatal("custom-header1111 must be registered")
	}
	if spec.Headers["User-Agent"] != "UA-Custom" || spec.Headers["X-Token"] != "abc" {
		t.Fatalf("Spec.Headers 未透传：%+v", spec.Headers)
	}
	if _, err := applyCustomSources([]any{map[string]any{
		"id":      "custom-header2222",
		"name":    "坏头源",
		"url":     "https://bad.example.com",
		"headers": map[string]any{"Host": "evil.test"},
	}}); err == nil {
		t.Fatal("带非法请求头的条目必须整段拒绝")
	}
}
