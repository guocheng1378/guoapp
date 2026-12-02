package core

// drpy 规则对象风格（var rule = {...}）解释器测试：选择器扩展 +
// 分类/目录/搜索/详情/取流端到端 + 模板继承。页面结构对应本文件的
// drpyRuleDetailPage / drpyRulePlayPage 与 provider_drpy_test.go 的公共页面。

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"duanjuapp/native/provider"
)

// drpyRuleDetailPage 对象式二级的详情页：两条线路，第一条 3 集、第二条 1 集。
const drpyRuleDetailPage = `<html><body>
<h1>山河样本</h1>
<div class="poster"><img src="/pic/88.jpg"></div>
<div class="intro">一段测试简介</div>
<div class="tabs"><a>线路一</a><a>线路二</a></div>
<div class="playlist" id="play0"><a href="/play/1.m3u8">第1集</a><a href="/play/2.m3u8">第2集</a><a href="/play/3.m3u8">第3集</a></div>
<div class="playlist" id="play1"><a href="/alt/1.m3u8">备用1</a></div>
</body></html>`

// drpyRulePlayPage 播放嗅探页：脚本里埋一条 m3u8 直链供正则嗅探。
const drpyRulePlayPage = `<html><body><script>var src="https://cdn.example.com/v/1.m3u8";</script></body></html>`

// drpyRuleFixtureServer 起规则风格测试站并返回配套 Downloader 与站点地址。
func drpyRuleFixtureServer(t *testing.T) (*Downloader, string) {
	t.Helper()
	server := httptest.NewServer(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		switch {
		case strings.HasPrefix(request.URL.Path, "/index.html"):
			_, _ = writer.Write([]byte(drpyIndexPage))
		case strings.HasPrefix(request.URL.Path, "/list-"):
			_, _ = writer.Write([]byte(drpyListPage))
		case request.URL.Path == "/search":
			_, _ = writer.Write([]byte(drpyListPage))
		case strings.HasPrefix(request.URL.Path, "/detail/"):
			_, _ = writer.Write([]byte(drpyRuleDetailPage))
		case strings.HasPrefix(request.URL.Path, "/page/"):
			_, _ = writer.Write([]byte(drpyRulePlayPage))
		default:
			writer.WriteHeader(http.StatusNotFound)
		}
	}))
	t.Cleanup(server.Close)
	downloader := &Downloader{
		cfg:           Config{dataDir: t.TempDir(), Retries: 1, PageSize: 30, MaxPagesPerSort: 1},
		client:        server.Client(),
		limiter:       newRequestLimiter(3, 0),
		providerHosts: map[string]string{},
	}
	return downloader, server.URL
}

// drpyRuleScript 生成指向测试站的规则对象脚本（lazy 免嗅可关）。
func drpyRuleScript(serverURL string, withLazy bool) string {
	lazy := ""
	if withLazy {
		lazy = "lazy: 'input = \"https://cdn.example.com/v/1.m3u8\";',"
	}
	return `
	var rule = {
		title: '规则测试',
		host: '` + serverURL + `',
		homeUrl: '/index.html',
		url: '/list-fyclass-fypage.html',
		searchUrl: '/search?wd=**',
		searchable: 1,
		play_parse: true,
		` + lazy + `
		class_parse: '.nav&&a;a&&Text;a&&href;list-(\\d+)',
		一级: '.item;a&&title;img&&src;.remark&&Text;a&&href',
		搜索: '*',
		二级: {
			title: 'h1&&Text',
			img: '.poster&&img&&src',
			desc: '.intro&&Text',
			content: '.intro&&Text',
			tabs: '.tabs&&a',
			tab_text: 'body&&Text',
			lists: '.playlist:eq(#id)&&a',
			list_text: 'body&&Text',
			list_url: 'a&&href'
		}
	};`
}

func TestDRPYRuleSelectorExtensions(t *testing.T) {
	pageHTML := `<html><body>
	<div class="row"><small>首</small><small>甲</small><small>乙</small><small>丙</small></div>
	</body></html>`
	// :eq(-1) 从尾数取最后一个。
	if got := drpyPDFH(pageHTML, ".row&&small:eq(-1)&&Text"); got != "丙" {
		t.Fatalf(":eq(-1) 取值错误: %q", got)
	}
	// :gt(0):lt(3) 连写：跳过首个、保留 2 个。
	all := drpyPDFA(pageHTML, ".row&&small:gt(0):lt(2)")
	if len(all) != 2 || !strings.Contains(all[0], "甲") || !strings.Contains(all[1], "乙") {
		t.Fatalf(":gt/:lt 范围错误: %v", all)
	}
	// :lt(n) 不足 n 个时全保留（jsoup 语义）。
	all = drpyPDFA(pageHTML, ".row&&small:lt(99)")
	if len(all) != 4 {
		t.Fatalf(":lt 越界应全保留: %d", len(all))
	}
	// -- 与 && 同义。
	if got := drpyPDFH(pageHTML, ".row--small:eq(1)&&Text"); got != "甲" {
		t.Fatalf("-- 分隔符取值错误: %q", got)
	}
}

func TestDRPYRuleRuntimePhases(t *testing.T) {
	d, serverURL := drpyRuleFixtureServer(t)
	runtime, err := newDRPYRuleRuntime(d, "custom-drpyrule", serverURL, drpyRuleScript(serverURL, true))
	if err != nil {
		t.Fatalf("规则运行时创建失败: %v", err)
	}
	ctx := context.Background()

	// 分类：四段式 class_parse，正则取第 1 捕获组。
	categories, err := runtime.Categories(ctx)
	if err != nil {
		t.Fatalf("分类失败: %v", err)
	}
	if len(categories) != 2 || categories[0].ID != "1" || categories[1].Name != "剧集" {
		t.Fatalf("分类解析错误: %+v", categories)
	}

	// 目录：五段式一级，相对地址补全。
	dramas, hasMore, err := runtime.CatalogPage(ctx, 1, "1", "")
	if err != nil {
		t.Fatalf("目录页失败: %v", err)
	}
	if len(dramas) != 2 || dramas[0].Title != "山河样本" || !hasMore {
		t.Fatalf("目录页解析错误: %+v", dramas)
	}
	if cover, ok := dramas[0].Cover.(string); !ok || !strings.HasPrefix(cover, serverURL+"/pic/88.jpg") {
		t.Fatalf("封面相对地址未补全: %v", dramas[0].Cover)
	}
	if dramas[0].Remark != "更新至12集" {
		t.Fatalf("备注解析错误: %q", dramas[0].Remark)
	}

	// 搜索：搜索 === '*' 继承一级。
	found, _, err := runtime.SearchPage(ctx, "山河", 1)
	if err != nil {
		t.Fatalf("搜索失败: %v", err)
	}
	if len(found) != 2 || found[1].Title != "长夜样本" {
		t.Fatalf("搜索解析错误: %+v", found)
	}

	// 详情：对象式二级，逐线路取集数最多的主线路。
	drama, chapters, err := runtime.Detail(ctx, dramas[0].SourceID)
	if err != nil {
		t.Fatalf("详情失败: %v", err)
	}
	if drama.Title != "山河样本" || drama.Intro != "一段测试简介" {
		t.Fatalf("详情字段错误: %+v", drama)
	}
	if len(chapters) != 3 {
		t.Fatalf("应取集数最多的主线路（3 集）: %d", len(chapters))
	}
	if !strings.HasPrefix(chapters[0].VideoURL, serverURL+"/play/1.m3u8") {
		t.Fatalf("分集相对地址未补全: %q", chapters[0].VideoURL)
	}

	// 取流：lazy 免嗅片段把地址换成直链。
	media, err := runtime.ResolveMedia(ctx, Task{Chapter: chapters[0]})
	if err != nil {
		t.Fatalf("取流失败: %v", err)
	}
	if media.URL != "https://cdn.example.com/v/1.m3u8" {
		t.Fatalf("lazy 片段未生效: %q", media.URL)
	}
	if media.Referer != serverURL+"/" {
		t.Fatalf("取流 Referer 错误: %q", media.Referer)
	}
}

func TestDRPYRuleDirectDetailAndSniff(t *testing.T) {
	d, serverURL := drpyRuleFixtureServer(t)
	// 二级 === '*'：无详情页，一级链接直连播放；lazy 留空走嗅探。
	script := `
	var rule = {
		title: '直链测试',
		host: '` + serverURL + `',
		url: '/list-fyclass-fypage.html',
		searchable: 1,
		class_parse: '.nav&&a;a&&Text;a&&href;list-(\\d+)',
		一级: '.item;a&&title;img&&src;.remark&&Text;a&&href',
		二级: '*'
	};`
	runtime, err := newDRPYRuleRuntime(d, "custom-drpydirect", serverURL, script)
	if err != nil {
		t.Fatalf("规则运行时创建失败: %v", err)
	}
	ctx := context.Background()

	// 详情：直链单集。
	link := serverURL + "/page/1.html"
	drama, chapters, err := runtime.Detail(ctx, link)
	if err != nil {
		t.Fatalf("直链详情失败: %v", err)
	}
	if len(chapters) != 1 || chapters[0].VideoURL != link {
		t.Fatalf("直链单集错误: %+v", chapters)
	}
	if drama.EpisodeCount.(json.Number).String() != "1" {
		t.Fatalf("直链集数错误: %v", drama.EpisodeCount)
	}

	// 取流：网页地址抓播放页嗅探直链。
	media, err := runtime.ResolveMedia(ctx, Task{Chapter: chapters[0]})
	if err != nil {
		t.Fatalf("嗅探取流失败: %v", err)
	}
	if media.URL != "https://cdn.example.com/v/1.m3u8" {
		t.Fatalf("嗅探直链错误: %q", media.URL)
	}
}

func TestDRPYRuleMubanInheritance(t *testing.T) {
	d, serverURL := drpyRuleFixtureServer(t)
	// 序言改模板字段 + rule.模板 继承：未覆盖的字段沿用模板。
	script := `
	muban.短视.一级 = '.item;a&&title;img&&src;.remark&&Text;a&&href';
	var rule = {模板: '短视', host: '` + serverURL + `', homeUrl: '/index.html'};`
	runtime, err := newDRPYRuleRuntime(d, "custom-drpymuban", serverURL, script)
	if err != nil {
		t.Fatalf("模板继承运行时创建失败: %v", err)
	}
	// url 沿用模板的 /channel/fyclass-fypage.html 并补全 host。
	if runtime.rule.URL != serverURL+"/channel/fyclass-fypage.html" {
		t.Fatalf("模板 url 未继承: %q", runtime.rule.URL)
	}
	// 一级被序言覆盖。
	if runtime.rule.Catalog != ".item;a&&title;img&&src;.remark&&Text;a&&href" {
		t.Fatalf("序言改模板字段未生效: %q", runtime.rule.Catalog)
	}
	// 模板 headers 里的 UA 常量替换为真实 UA。
	if runtime.headers["User-Agent"] == "MOBILE_UA" || runtime.headers["User-Agent"] == "" {
		t.Fatalf("UA 常量未替换: %q", runtime.headers["User-Agent"])
	}
}

// drpySource 按脚本风格分发：规则对象脚本走规则解释器（端到端经注册表）。
func TestDRPYSourceDispatchesRuleStyle(t *testing.T) {
	d, serverURL := drpyRuleFixtureServer(t)
	ids, err := applyCustomSources([]any{map[string]any{
		"id": "custom-drpyrule2", "name": "规则风格测试源", "url": serverURL,
		"category": "video", "script": drpyRuleScript(serverURL, true),
	}})
	if err != nil {
		t.Fatalf("自定义源注册失败: %v", err)
	}
	t.Cleanup(func() { provider.UnregisterCustom("custom-drpyrule2") })
	if len(ids) != 1 || ids[0] != "custom-drpyrule2" {
		t.Fatalf("注册 ID 错误: %v", ids)
	}
	registered, found := provider.Get("custom-drpyrule2")
	if !found {
		t.Fatal("规则风格源未注册进注册表")
	}
	host := d.host()
	categories, err := registered.(provider.Cataloguer).Categories(context.Background(), host)
	if err != nil {
		t.Fatalf("目录分类失败: %v", err)
	}
	if len(categories) != 2 || categories[0].ID != "1" {
		t.Fatalf("目录分类错误: %+v", categories)
	}
}

// TestDRPYNormalizeScriptEncodings 覆盖 drpyNormalizeScript 的三种形态：
// 明文脚本原样返回、base64(脚本) 解码、base64(gzip(脚本)) 解压。
func TestDRPYNormalizeScriptEncodings(t *testing.T) {
	plain := "var rule = {title:'样本', host:'https://example.test'};"
	if got := drpyNormalizeScript(plain); got != plain {
		t.Fatalf("明文脚本不应被改写: %q", got)
	}
	encoded := base64.StdEncoding.EncodeToString([]byte(plain))
	if got := drpyNormalizeScript(encoded); got != plain {
		t.Fatalf("base64 脚本未解码: %q", got)
	}
	var buffer bytes.Buffer
	writer := gzip.NewWriter(&buffer)
	if _, err := writer.Write([]byte(plain)); err != nil {
		t.Fatalf("gzip 压缩失败: %v", err)
	}
	if err := writer.Close(); err != nil {
		t.Fatalf("gzip 收尾失败: %v", err)
	}
	gzipped := base64.StdEncoding.EncodeToString(buffer.Bytes())
	if got := drpyNormalizeScript(gzipped); got != plain {
		t.Fatalf("gzip 脚本未解压: %q", got)
	}
	// 非 drpy 内容解出来不成立，应原样返回。
	notScript := base64.StdEncoding.EncodeToString([]byte("plain text payload"))
	if got := drpyNormalizeScript(notScript); got != notScript {
		t.Fatalf("非脚本内容不应被改写: %q", got)
	}
}

// TestDRPYRuleJsToStringPrimitive 覆盖 $js.toString 原语：规则字段里的
// 箭头函数经它转成源码字符串，脚本加载不再报「$js is not defined」。
func TestDRPYRuleJsToStringPrimitive(t *testing.T) {
	d, serverURL := drpyRuleFixtureServer(t)
	script := drpyRuleScript(serverURL, true) + "\nrule.hostJs = $js.toString(() => { HOST = rule.host; });\n"
	runtime, err := newDRPYRuleRuntime(d, "custom-drpyjs", serverURL, script)
	if err != nil {
		t.Fatalf("含 $js 的脚本加载失败: %v", err)
	}
	value, err := runtime.vm.RunString("typeof rule.hostJs")
	if err != nil {
		t.Fatalf("读取规则字段失败: %v", err)
	}
	if value.String() != "string" {
		t.Fatalf("hostJs 应为字符串，实际: %s", value.String())
	}
}
