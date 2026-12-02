package core

// drpy 引擎测试：选择器子集（pdfh/pdfa 语法）+ 运行时六环节端到端 +
// 自定义源注册链路。页面结构对应 testdata/drpy_demo.js。

import (
	"context"
	"encoding/base64"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/dop251/goja"

	"duanjuapp/native/provider"
)

const drpyIndexPage = `<html><body>
<div class="nav">
<a data-id="1" href="/list-1.html">电影</a>
<a data-id="2" href="/list-2.html">剧集</a>
</div>
</body></html>`

const drpyListPage = `<html><body>
<div class="item">
<a href="/detail/88.html" title="山河样本"><img src="/pic/88.jpg"></a>
<span class="remark">更新至12集</span>
</div>
<div class="item">
<a href="/detail/89.html" title="长夜样本"><img src="/pic/89.jpg"></a>
<span class="remark">完结</span>
</div>
</body></html>`

const drpyDetailPage = `<html><body>
<h1>山河样本</h1>
<div class="poster"><img src="/pic/88.jpg"></div>
<div class="intro">一段测试简介</div>
<div class="play-data">第1集$/play/1.m3u8#第2集$/play/2.m3u8#第3集$/play/3.m3u8$$$备用$/alt/1.m3u8</div>
</body></html>`

// drpyFixtureServer 起一个测试站并返回配套的 Downloader。
func drpyFixtureServer(t *testing.T) (*Downloader, *httptest.Server) {
	t.Helper()
	server := httptest.NewServer(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		switch {
		case strings.HasPrefix(request.URL.Path, "/index.html"):
			_, _ = writer.Write([]byte(drpyIndexPage))
		case strings.HasPrefix(request.URL.Path, "/list-"):
			_, _ = writer.Write([]byte(drpyListPage))
		case strings.HasPrefix(request.URL.Path, "/detail/"):
			_, _ = writer.Write([]byte(drpyDetailPage))
		case request.URL.Path == "/search":
			_, _ = writer.Write([]byte(drpyListPage))
		default:
			writer.WriteHeader(http.StatusNotFound)
		}
	}))
	t.Cleanup(server.Close)
	d := &Downloader{
		cfg:           Config{dataDir: t.TempDir(), Retries: 1, PageSize: 30, MaxPagesPerSort: 1},
		client:        server.Client(),
		limiter:       newRequestLimiter(3, 0),
		providerHosts: map[string]string{},
	}
	return d, server
}

// drpyDemoScript 读取测试源脚本。
func drpyDemoScript(t *testing.T) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("testdata", "drpy_demo.js"))
	if err != nil {
		t.Fatalf("测试源脚本无法读取: %v", err)
	}
	return string(raw)
}

func TestDRPYParseSelectorBasics(t *testing.T) {
	pageHTML := `<html><body>
	<div class="nav"><a data-id="1" href="/a.html">甲</a><a data-id="2" href="/b.html">乙</a></div>
	</body></html>`
	if got := drpyPDFH(pageHTML, "body&&.nav&&a&&href"); got != "/a.html" {
		t.Fatalf("pdfh 属性取值错误: %q", got)
	}
	if got := drpyPDFH(pageHTML, "body&&.nav&&a&&text"); got != "甲" {
		t.Fatalf("pdfh 文本取值错误: %q", got)
	}
	if got := drpyPDFH(pageHTML, "body&&.nav&&a:eq(1)&&data-id"); got != "2" {
		t.Fatalf("pdfh :eq 序号取值错误: %q", got)
	}
	all := drpyPDFA(pageHTML, "body&&.nav&&a")
	if len(all) != 2 {
		t.Fatalf("pdfa 匹配数量错误: %d", len(all))
	}
	if !strings.Contains(all[1], `data-id="2"`) {
		t.Fatalf("pdfa 外层 HTML 错误: %q", all[1])
	}
	if got := drpyPDFH(pageHTML, "body&&.nav&&a&&data-id"); got != "1" {
		t.Fatalf("data- 前缀属性取值错误: %q", got)
	}
	// 元素本身参与首段匹配（jsoup Element.select 语义）。
	if got := drpyPDFH(`<a data-id="7" href="/c.html">丙</a>`, "a&&data-id"); got != "7" {
		t.Fatalf("单元素自匹配错误: %q", got)
	}
}

func TestDRPYRuntimePhases(t *testing.T) {
	d, server := drpyFixtureServer(t)
	runtime, err := newDRPYRuntime(d, "custom-drpytest", server.URL, drpyDemoScript(t))
	if err != nil {
		t.Fatalf("运行时创建失败: %v", err)
	}
	ctx := context.Background()

	// home → 分类。
	var home drpyHome
	if err := runtime.callPhaseInto(ctx, "home", &home, map[string]any{}); err != nil {
		t.Fatalf("home 环节失败: %v", err)
	}
	if len(home.Class) != 2 || home.Class[0].TypeID != "1" || home.Class[1].TypeName != "剧集" {
		t.Fatalf("home 分类解析错误: %+v", home.Class)
	}

	// category → 列表（相对地址补全后封面是绝对地址）。
	var list drpyList
	if err := runtime.callPhaseInto(ctx, "category", &list, "1", 1, map[string]any{}, map[string]any{}); err != nil {
		t.Fatalf("category 环节失败: %v", err)
	}
	if len(list.List) != 2 || list.List[0].VodName != "山河样本" {
		t.Fatalf("category 列表解析错误: %+v", list.List)
	}
	if list.List[0].VodID != "/detail/88.html" {
		t.Fatalf("vod_id 应为详情链接: %q", list.List[0].VodID)
	}
	if !strings.HasPrefix(list.List[0].VodPic, server.URL+"/pic/88.jpg") {
		t.Fatalf("封面相对地址未补全: %q", list.List[0].VodPic)
	}

	// detail → 章节取集数最多的主线路。
	var detail drpyDetail
	if err := runtime.callPhaseInto(ctx, "detail", &detail, "/detail/88.html"); err != nil {
		t.Fatalf("detail 环节失败: %v", err)
	}
	if len(detail.List) != 1 || detail.List[0].VodName != "山河样本" {
		t.Fatalf("detail 解析错误: %+v", detail.List)
	}
	chapterList, err := drpyChapters("custom-drpytest", server.URL, "/detail/88.html", detail.List[0])
	if err != nil {
		t.Fatalf("播放串解析失败: %v", err)
	}
	if len(chapterList) != 3 {
		t.Fatalf("应取集数最多的主线路（3 集）: %d", len(chapterList))
	}
	if !strings.HasPrefix(chapterList[0].VideoURL, server.URL+"/play/1.m3u8") {
		t.Fatalf("分集相对地址未补全: %q", chapterList[0].VideoURL)
	}

	// play → 直链返回。
	var play drpyPlay
	if err := runtime.callPhaseInto(ctx, "play", &play, "", chapterList[0].VideoURL, []string{}); err != nil {
		t.Fatalf("play 环节失败: %v", err)
	}
	if play.URL != chapterList[0].VideoURL {
		t.Fatalf("play 返回地址错误: %q", play.URL)
	}
}

func TestDRPYSourceViaCustomSources(t *testing.T) {
	d, server := drpyFixtureServer(t)
	script := drpyDemoScript(t)
	ids, err := applyCustomSources([]any{map[string]any{
		"id":       "custom-drpytest",
		"name":     "drpy 测试源",
		"url":      server.URL,
		"category": "video",
		"script":   script,
	}})
	if err != nil {
		t.Fatalf("自定义源注册失败: %v", err)
	}
	if len(ids) != 1 || ids[0] != "custom-drpytest" {
		t.Fatalf("注册 ID 错误: %v", ids)
	}
	// 注册表是进程级全局的：测试结束注销，避免污染其他用例的源计数。
	t.Cleanup(func() { provider.UnregisterCustom("custom-drpytest") })
	registered, found := provider.Get("custom-drpytest")
	if !found {
		t.Fatal("drpy 源未注册进注册表")
	}
	host := d.host()
	ctx := context.Background()

	categories, err := registered.(provider.Cataloguer).Categories(ctx, host)
	if err != nil {
		t.Fatalf("目录分类失败: %v", err)
	}
	if len(categories) != 2 || categories[0].ID != "1" {
		t.Fatalf("目录分类错误: %+v", categories)
	}
	dramas, _, err := registered.(provider.Cataloguer).CatalogPage(ctx, host, 1, "1", "")
	if err != nil {
		t.Fatalf("目录页失败: %v", err)
	}
	if len(dramas) != 2 || dramas[0].Title != "山河样本" {
		t.Fatalf("目录页解析错误: %+v", dramas)
	}
	drama, chapters, err := registered.(provider.Detailer).Detail(ctx, host, dramas[0].SourceID)
	if err != nil {
		t.Fatalf("详情失败: %v", err)
	}
	if drama.Title != "山河样本" || len(chapters) != 3 {
		t.Fatalf("详情解析错误: %q / %d 章", drama.Title, len(chapters))
	}
	media, err := registered.(provider.MediaResolver).ResolveMedia(ctx, host, Task{Chapter: chapters[0]})
	if err != nil {
		t.Fatalf("取流失败: %v", err)
	}
	if media.URL != chapters[0].VideoURL {
		t.Fatalf("取流地址错误: %q", media.URL)
	}
	if media.Referer != server.URL+"/" {
		t.Fatalf("取流 Referer 错误: %q", media.Referer)
	}
}

func TestDRPYCustomSourceValidation(t *testing.T) {
	if _, err := applyCustomSources([]any{map[string]any{
		"id": "custom-drpybad", "name": "坏脚本", "url": "https://example.com",
		"script": "function broken( {",
	}}); err == nil {
		t.Fatal("语法非法的脚本应被拒绝")
	}
	if _, err := applyCustomSources([]any{map[string]any{
		"id": "custom-drpyboth", "name": "双引擎冲突", "url": "https://example.com",
		"rule":   "{}",
		"script": "function home() {}",
	}}); err == nil {
		t.Fatal("rule 与 script 同时给出应被拒绝")
	}
}

func TestDRPYTimeoutInterrupt(t *testing.T) {
	d, _ := drpyFixtureServer(t)
	runtime, err := newDRPYRuntime(d, "custom-loop", "https://example.com", "function home(f){ for(;;){} }")
	if err != nil {
		t.Fatalf("运行时创建失败: %v", err)
	}
	// 测试用短超时，不等完整 20 秒。
	runtime.phaseTimeout = 100 * time.Millisecond
	if _, err := runtime.callPhase(context.Background(), "home", map[string]any{}); err == nil {
		t.Fatal("死循环脚本应被超时熔断")
	}
}

func TestDRPYCryptoPrimitives(t *testing.T) {
	d, _ := drpyFixtureServer(t)
	script := `
	function roundtrip(data, key, iv) {
		return aesDecode(aesEncode(data, key, iv), key, iv);
	}
	function ecbRoundtrip(data, key) {
		return aesDecode(aesEncode(data, key, ''), key, '', 'ECB');
	}
	`
	runtime, err := newDRPYRuntime(d, "custom-crypto", "https://example.com", script)
	if err != nil {
		t.Fatalf("运行时创建失败: %v", err)
	}
	key := base64.StdEncoding.EncodeToString([]byte("0123456789abcdef"))
	iv := base64.StdEncoding.EncodeToString([]byte("abcdef9876543210"))
	// CBC 往返。
	value, err := runtime.callPhase(context.Background(), "roundtrip", "机密文本", key, iv)
	if err != nil {
		t.Fatalf("AES CBC 往返失败: %v", err)
	}
	if value.String() != "机密文本" {
		t.Fatalf("AES CBC 往返结果错误: %q", value.String())
	}
	// ECB 往返。
	value, err = runtime.callPhase(context.Background(), "ecbRoundtrip", "secret", key)
	if err != nil {
		t.Fatalf("AES ECB 往返失败: %v", err)
	}
	if value.String() != "secret" {
		t.Fatalf("AES ECB 往返结果错误: %q", value.String())
	}
}

// 编译期断言：goja.Compile 用于语法校验（custom_sources.go 引用）。
var _ = goja.Compile
