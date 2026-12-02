package core

import (
	"context"
	"encoding/base64"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// 移植自上游 guoappxxx 的 provider_xbpq_test.go，按本地架构适配：
//   - 多线路（Chapter.Routes / Variants）为 MVP 裁剪项，相关用例改为断言
//     「只保留集数最多的主线路」；
//   - 自定义源注册走本地 applyCustomSources / 进程内规则存储，
//     上游的 customMaccmsRegistry 持久化用例不再适用。

// wwgz 风格规则：截取语法（A&&B）、播放数组 mac_url='&&'、$$$ 线路。
const xbpqCutRuleJSON = `{"主页url":"https://vip.example.com:5200","分类url":"https://vip.example.com:5200/vod-list-id-{cateId}-pg-{catePg}-order--by--class-0-year-0-letter--area--lang-.html","分类":"电影$1#电视剧$2#综艺$3#动漫$4","数组":"<a class=\"item\"&&</a>","标题":"title=\"&&\"","图片":"data-original=\"&&\"","链接":"href=\"&&\"","副标题":"class=\"updated\">&&</div>","播放数组":"mac_url='&&'","播放列表":"#","播放标题":"&&$","播放链接":"$&&"}`

const xbpqListPage = `<html><body>
<a class="item" href="/detail/88.html" title="山河样本"><img data-original="/pic/88.jpg"><div class="updated">更新至12集</div></a>
<a class="item" href="/detail/89.html" title="长夜样本"><img data-original="/pic/89.jpg"><div class="updated">完结</div></a>
<a class="item" href="/other/90.html"></a>
</body></html>`

const xbpqDetailPage = `<html><body><h1>山河样本</h1>
<script>
var mac_url='第1集$http://cdn.example.com/1.m3u8#第2集$http://cdn.example.com/2.m3u8$$$线路2$http://cdn.example.com/alt.m3u8';
</script>
</body></html>`

func xbpqFixtureServer(t *testing.T, handler http.HandlerFunc) (*Downloader, *httptest.Server) {
	t.Helper()
	server := httptest.NewServer(handler)
	t.Cleanup(server.Close)
	d := &Downloader{
		cfg:           Config{dataDir: t.TempDir(), Retries: 1, PageSize: 30, MaxPagesPerSort: 1},
		client:        server.Client(),
		limiter:       newRequestLimiter(3, 0),
		providerHosts: map[string]string{},
	}
	return d, server
}

func TestXBPQRuleParsesCutStyle(t *testing.T) {
	rule, ok := parseXBPQRule(xbpqCutRuleJSON)
	if !ok {
		t.Fatal("截取风格规则解析失败")
	}
	if home := rule.homeURL(); home != "https://vip.example.com:5200" {
		t.Fatalf("主页url 解析错误: %q", home)
	}
	categories := xbpqRuleCategories(rule)
	if len(categories) != 4 || categories[0].ID != "1" || categories[0].Name != "电影" || categories[3].Name != "动漫" {
		t.Fatalf("分类解析错误: %+v", categories)
	}
	pageURL := xbpqCategoryURL(rule, "https://vip.example.com:5200", "2", 3)
	if !strings.Contains(pageURL, "vod-list-id-2-pg-3") {
		t.Fatalf("分类url 占位符未填充: %q", pageURL)
	}
}

func TestXBPQCutCatalog(t *testing.T) {
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = writer.Write([]byte(xbpqListPage))
	})
	rule, _ := parseXBPQRule(xbpqCutRuleJSON)
	d.providerMu.Lock()
	d.providerHosts["custom:xbpqtest"] = server.URL
	d.providerMu.Unlock()
	items, more, err := d.xbpqCatalog(context.Background(), "custom:xbpqtest", server.URL, 1, "1", rule)
	if err != nil {
		t.Fatalf("xbpq 目录失败: %v", err)
	}
	if len(items) != 2 || !more {
		t.Fatalf("期望 2 条（第 3 条无图无 updated 被剔除），实际 %d more=%v", len(items), more)
	}
	if items[0].Title != "山河样本" || !strings.HasPrefix(items[0].SourceID, "u") {
		t.Fatalf("首条错误: %+v", items[0])
	}
	if restored := xbpqLinkFromID(server.URL, items[0].SourceID); restored != server.URL+"/detail/88.html" {
		t.Fatalf("链接型 ID 无法还原详情页: %q", restored)
	}
	if items[0].Cover != server.URL+"/pic/88.jpg" {
		t.Fatalf("封面绝对化错误: %q", items[0].Cover)
	}
	if items[0].Remark != "更新至12集" {
		t.Fatalf("副标题错误: %q", items[0].Remark)
	}
}

func TestXBPQCutDetailEpisodes(t *testing.T) {
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = writer.Write([]byte(xbpqDetailPage))
	})
	rule, _ := parseXBPQRule(xbpqCutRuleJSON)
	id := xbpqIDFromLink(server.URL+"/detail/88.html", false)
	drama, chapters, err := d.xbpqDetail(context.Background(), "custom:xbpqtest", server.URL, id, rule)
	if err != nil {
		t.Fatalf("xbpq 详情失败: %v", err)
	}
	if drama.DisplayTitle() != "山河样本" {
		t.Fatalf("详情标题错误: %q", drama.Title)
	}
	// 取集数最多的线路：线路1 有 2 集（MVP 只保留主线路）。
	if len(chapters) != 2 || chapters[0].Title != "第1集" || chapters[0].VideoURL != "http://cdn.example.com/1.m3u8" {
		t.Fatalf("分集解析错误: %+v", chapters)
	}
}

// gimyai 风格规则：p: 选择器 + [包含:]/[替换:] 修饰 + 搜索 POST。
const xbpqSelectorRuleJSON = `{
"主页url":"https://sel.example.com",
"分类url":"https://sel.example.com/explore/{cateId}--time------{catePg}---.html",
"分类":"电视剧$2#电影$1#动漫$4",
"数组":"p:div.grid a",
"标题":"p:h3",
"链接":"p:a[href]",
"图片":"p:img[src]",
"副标题":"p:.poster__status",
"搜索url":"https://sel.example.com/search;post;wd={wd}",
"搜索数组":"p:div.search a",
"搜索标题":"p:a",
"搜索链接":"p:a[href]"
}`

const xbpqSelectorPage = `<html><body>
<div class="grid">
  <a href="/detail/201345.html"><h3>一号剧</h3><span class="poster__status">更新至8集</span></a>
  <a href="/detail/201346.html"><img src="/pic/2.jpg"><h3>二号剧</h3></a>
</div>
<div class="other"><a href="/ad/1.html">广告</a></div>
</body></html>`

// ffv 风格规则：分类 ID 是站点路径片段而非纯数字。
const xbpqSlugRuleJSON = `{"主页url":"https://ffv.example.com","分类":"电视剧$tv#电影$movie#动漫$cartoon","分类url":"https://ffv.example.com/type/{cateId}/{catePg}/","数组":"<li>&&</li>","列表图片":"data-original=\"&&\"","封面":"data-original=\"&&\"","链接":"href=\"&&\"","标题":"title=\"&&\"","详情url":"https://ffv.example.com/detail/{id}/","播放数组":"mac_url='&&'","播放列表":"#","播放标题":"&&$","播放链接":"$&&"}`

func TestXBPQSlugCategories(t *testing.T) {
	rule, ok := parseXBPQRule(xbpqSlugRuleJSON)
	if !ok {
		t.Fatal("slug 规则解析失败")
	}
	categories := xbpqRuleCategories(rule)
	if len(categories) != 3 || categories[0].ID != "tv" || categories[2].Name != "动漫" {
		t.Fatalf("分类解析错误: %+v", categories)
	}
	if pageURL := xbpqCategoryURL(rule, "https://ffv.example.com", "movie", 2); pageURL != "https://ffv.example.com/type/movie/2/" {
		t.Fatalf("分类url 未填充路径型分类: %q", pageURL)
	}
}

func TestXBPQDetailCoverUsesRuleField(t *testing.T) {
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = writer.Write([]byte(`<html><body><div class="cover"><img data-original="/pic/77.jpg"></div><h2>七号剧</h2><script>var mac_url='第1集$http://cdn.example.com/1.m3u8';</script></body></html>`))
	})
	rule, _ := parseXBPQRule(xbpqSlugRuleJSON)
	drama, _, err := d.xbpqDetail(context.Background(), "custom:slugtest", server.URL, "77", rule)
	if err != nil {
		t.Fatalf("xbpq 详情失败: %v", err)
	}
	if drama.Cover != server.URL+"/pic/77.jpg" {
		t.Fatalf("封面未按规则字段提取: %q", drama.Cover)
	}
}

func TestXBPQSelectorCatalog(t *testing.T) {
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = writer.Write([]byte(xbpqSelectorPage))
	})
	rule, ok := parseXBPQRule(xbpqSelectorRuleJSON)
	if !ok {
		t.Fatal("选择器风格规则解析失败")
	}
	items, _, err := d.xbpqCatalog(context.Background(), "custom:seltest", server.URL, 1, "2", rule)
	if err != nil {
		t.Fatalf("选择器目录失败: %v", err)
	}
	if len(items) != 2 {
		t.Fatalf("期望 2 条，实际 %d: %+v", len(items), items)
	}
	if items[0].Title != "一号剧" || !strings.HasPrefix(items[0].SourceID, "u") {
		t.Fatalf("首条错误: %+v", items[0])
	}
	// 规则未给「详情url」模板，链接应整链编码，详情阶段可无损还原
	if restored := xbpqLinkFromID(server.URL, items[0].SourceID); restored != server.URL+"/detail/201345.html" {
		t.Fatalf("链接型 ID 无法还原详情页: %q", restored)
	}
	if items[1].Cover != server.URL+"/pic/2.jpg" {
		t.Fatalf("图片属性提取错误: %q", items[1].Cover)
	}
}

func TestXBPQSelectorSearchPost(t *testing.T) {
	var sawPost bool
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		if request.Method == http.MethodPost {
			sawPost = true
			_ = request.ParseForm()
			if request.Form.Get("wd") != "样本" {
				t.Errorf("POST 搜索参数错误: %q", request.Form.Get("wd"))
			}
			_, _ = writer.Write([]byte(`<html><body><div class="search"><a href="/detail/777.html">搜索样本</a></div></body></html>`))
			return
		}
		_, _ = writer.Write([]byte(xbpqSelectorPage))
	})
	rule, _ := parseXBPQRule(xbpqSelectorRuleJSON)
	items, err := d.xbpqSearch(context.Background(), "custom:seltest", server.URL, "样本", rule)
	if err != nil {
		t.Fatalf("选择器搜索失败: %v", err)
	}
	if !sawPost {
		t.Fatal("搜索未走 POST")
	}
	if len(items) != 1 || items[0].Title != "搜索样本" {
		t.Fatalf("搜索结果错误: %+v", items)
	}
	if restored := xbpqLinkFromID(server.URL, items[0].SourceID); restored != server.URL+"/detail/777.html" {
		t.Fatalf("搜索结果 ID 无法还原详情页: %q", restored)
	}
}

func TestXBPQGBKDecodeAndLongText(t *testing.T) {
	if got := xbpqDecodeBody("x"); got != "x" {
		t.Fatalf("纯文本直通失败: %q", got)
	}
	// GBK 中文页面必须转成 UTF-8（含「电」字 GBK 编码 D3 B5）。
	gbk := "<meta charset=\"gbk\">" + string([]byte{0xb5, 0xe7, 0xd3, 0xb0}) // 电影
	decoded := xbpqDecodeBody(gbk)
	if !strings.Contains(decoded, "电影") {
		t.Fatalf("GBK 转码失败: %q", decoded)
	}
	// 尾逗号 + @long-text 合并
	text := `{"主页url":"https://a.example.com","分类":"电影$1","分类url":"https://a.example.com/{cateId}-{catePg}.html",}
@long-text:"{\"播放数组\":\"mac_url='&&'\"}";`
	rule, ok := parseXBPQRule(text)
	if !ok {
		t.Fatal("long-text 规则解析失败")
	}
	if rule.field("播放数组") != "mac_url='&&'" {
		t.Fatalf("long-text 合并失败: %+v", rule.fields)
	}
	if got := xbpqCategoryURL(rule, "https://a.example.com", "1", 2); got != "https://a.example.com/1-2.html" {
		t.Fatalf("long-text 分类url 渲染错误: %q", got)
	}
}

// 本地适配：自定义源带 rule 字段时走进程内规则存储，xbpqSource 包装器可解析。
func TestXBPQCustomSourceRuleStore(t *testing.T) {
	spec, ok := parseCustomSourceSpec(map[string]any{
		"id":       "custom-xbpq1",
		"name":     "规则源",
		"url":      "https://vip.example.com:5200",
		"category": "video",
		"rule":     xbpqCutRuleJSON,
	})
	if !ok {
		t.Fatal("带规则的自定义源解析失败")
	}
	if spec.rule == "" {
		t.Fatal("规则未保存到 spec")
	}
	customXBPQRuleSet(spec.id, spec.rule)
	defer customXBPQRuleSet(spec.id, "")
	rule, found := customXBPQRule("custom-xbpq1")
	if !found || rule.homeURL() != "https://vip.example.com:5200" {
		t.Fatalf("规则存储读取失败: %v %v", found, rule.homeURL())
	}
	// 非法规则（纯文本）必须被拒绝
	if _, ok := parseCustomSourceSpec(map[string]any{
		"id": "custom-xbpq2", "name": "坏规则", "url": "https://bad.example.com", "rule": "不是规则",
	}); ok {
		t.Fatal("非法规则应被拒绝")
	}
}

// ---- 多线路（线路数组）MVP 裁剪回归 ----
//
// 上游把「线路数组」截出的多组线路挂到 Chapter.Routes 供播放切换；
// 本地 MVP 只保留集数最多的主线路。这里固化裁剪后的行为：
// 线路数组仍参与解析（$$$ 分组），但只输出主线路。

const xbpqMultiRouteRuleJSON = `{"主页url":"https://multi.example.com","分类":"电视剧$2","分类url":"https://multi.example.com/list/{cateId}-{catePg}.html","数组":"<li>&&</li>","标题":"title=\"&&\"","链接":"href=\"&&\"","影片名称":"<h1>&&</h1>","播放数组":"<ul class=\"playlist\">&&</ul>","线路数组":"<ul class=\"playlist\">&&</ul>","播放列表":"<li","播放标题":">&&</a>","播放链接":"href=\"&&\""}`

const xbpqMultiRouteDetail = `<html><body><h1>多线路剧</h1>
<ul class="playlist"><li><a href="/play/88-1-1.html">01</a></li><li><a href="/play/88-1-2.html">02</a></li></ul>
<ul class="playlist"><li><a href="/play/88-2-1.html">01</a></li><li><a href="/play/88-2-2.html">02</a></li></ul>
</body></html>`

// 未写「线路数组」时行为必须完全不变：单次截取，不做多线路切分。
func TestXBPQWithoutRouteArrayKeepsSingleRoute(t *testing.T) {
	single := strings.Replace(xbpqMultiRouteRuleJSON, `,"线路数组":"<ul class=\"playlist\">&&</ul>"`, "", 1)
	if strings.Contains(single, "线路数组") {
		t.Fatal("测试样本未去掉线路数组字段")
	}
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = writer.Write([]byte(xbpqMultiRouteDetail))
	})
	rule, _ := parseXBPQRule(single)
	id := xbpqIDFromLink(server.URL+"/vod/88.html", false)
	_, chapters, err := d.xbpqDetail(context.Background(), "custom:xbpqmulti", server.URL, id, rule)
	if err != nil {
		t.Fatalf("单线路详情失败: %v", err)
	}
	if len(chapters) != 2 {
		t.Fatalf("集数错误: %d", len(chapters))
	}
}

// MVP 裁剪回归：写了「线路数组」也只保留集数最多的主线路（两条线路各 2 集，
// 取第一条），集数与单线路行为一致。
func TestXBPQRouteArrayKeepsMainRouteOnly(t *testing.T) {
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = writer.Write([]byte(xbpqMultiRouteDetail))
	})
	rule, _ := parseXBPQRule(xbpqMultiRouteRuleJSON)
	id := xbpqIDFromLink(server.URL+"/vod/88.html", false)
	_, chapters, err := d.xbpqDetail(context.Background(), "custom:xbpqmulti", server.URL, id, rule)
	if err != nil {
		t.Fatalf("多线路详情失败: %v", err)
	}
	if len(chapters) != 2 {
		t.Fatalf("主线路集数错误: %d", len(chapters))
	}
	// 主线路取第一条线路的分集地址（-1- 段）。
	if !strings.HasSuffix(chapters[0].VideoURL, "/play/88-1-1.html") || !strings.HasSuffix(chapters[1].VideoURL, "/play/88-1-2.html") {
		t.Fatalf("主线路分集地址错误: %+v", chapters)
	}
}

// ---- json 模式（笔记 item 7）/ Base64（item 8）/ 字面量字段（item 1）----

const xbpqJSONListBody = `{"code":0,"data":{"list":[{"name":"剧一","vid":"v1","pic":"/p/1.jpg"},{"name":"剧二","vid":"v2","pic":"/p/2.jpg"}]}}`

const xbpqJSONRuleJSON = `{"主页url":"https://j.example.com","分类url":"https://j.example.com/api/list?id={cateId}","分类":"短剧$1","数组":"j:data.list","标题":"j:name","链接":"/book/+j:vid","图片":"j:pic"}`

func TestXBPQJSONModeCutAndList(t *testing.T) {
	if got := xbpqCutOnce(xbpqJSONListBody, "j:data.list[0].name"); got != "剧一" {
		t.Fatalf("j: 取值错误: %q", got)
	}
	if got := xbpqCutOnce(xbpqJSONListBody, "j:nope.x"); got != "" {
		t.Fatalf("不存在的路径应返回空: %q", got)
	}
	// 笔记 item 1：不含 && 的字段值是「指定字符串」
	if got := xbpqCutOnce("<html>x</html>", "正片"); got != "正片" {
		t.Fatalf("字面量字段失败: %q", got)
	}
	// Base64（item 8）
	encoded := base64.StdEncoding.EncodeToString([]byte("hello-xbpq"))
	if got := xbpqCutOnce(encoded, "Base64"); got != "hello-xbpq" {
		t.Fatalf("Base64 整段解码失败: %q", got)
	}
	if got := xbpqCutOnce(`d="`+encoded+`"`, `Base64(d="&&")`); got != "hello-xbpq" {
		t.Fatalf("Base64() 包裹截取失败: %q", got)
	}
	// j: 数组迭代 + 元素内取值 + URL 拼接
	rows := xbpqList(xbpqJSONListBody, "j:data.list")
	if len(rows) != 2 {
		t.Fatalf("j:data.list 应迭代 2 条, 实际 %d", len(rows))
	}
	if got := xbpqCutOnce(rows[1], "j:name"); got != "剧二" {
		t.Fatalf("元素内 j:name 失败: %q", got)
	}
	if got := xbpqCutOnce(rows[0], "/book/+j:vid"); got != "/book/v1" {
		t.Fatalf("字面+j: 拼接失败: %q", got)
	}
}

func TestXBPQJSONModeCatalog(t *testing.T) {
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "application/json; charset=utf-8")
		_, _ = writer.Write([]byte(xbpqJSONListBody))
	})
	rule, ok := parseXBPQRule(xbpqJSONRuleJSON)
	if !ok {
		t.Fatal("json 模式规则解析失败")
	}
	d.providerMu.Lock()
	d.providerHosts["custom:jsontest"] = server.URL
	d.providerMu.Unlock()
	items, _, err := d.xbpqCatalog(context.Background(), "custom:jsontest", server.URL, 1, "1", rule)
	if err != nil {
		t.Fatalf("json 目录失败: %v", err)
	}
	if len(items) != 2 || items[0].Title != "剧一" {
		t.Fatalf("期望 2 条 json 条目: %+v", items)
	}
	if got := xbpqLinkFromID(server.URL, items[0].SourceID); !strings.HasSuffix(got, "/book/v1") {
		t.Fatalf("j: 拼接链接错误: %q", got)
	}
}

// ---- wrxbpq 模板家族同步回归（555yx.vip / qqys01.com 实测形态，全部离线）----

// qqys01.com 简写规则（wrxbpq examples/qqys01.com.json 同款六字段）：
// 只写 主页url/分类/分类url/搜索url/详情url，其余全靠内置模板补齐。
const xbpqPosterRuleJSON = `{
"主页url":"https://www.qqys01.com",
"请求头":"User-Agent-Mozilla",
"分类":"电影$1#连续剧$2#综艺$3#动漫$4",
"分类url":"https://www.qqys01.com/vodshow/{cateId}--------{catePg}---.html",
"搜索url":"https://www.qqys01.com/vodsearch/-------------.html?wd={wd}",
"详情url":"https://www.qqys01.com/voddetail{id}.html"
}`

const xbpqPosterListPage = `<html><body><div class="module-page">
<a href="/voddetail12543.html" title="超级少女" class="module-poster-item module-item">
  <div class="module-item-pic"><img data-original="/upload/p1.jpg"></div>
  <div class="module-item-titlebox"><div class="module-item-title">超级少女</div></div>
  <div class="module-item-note">HD</div></a>
<a href="/voddetail31722.html" title="第三者" class="module-poster-item module-item">
  <div class="module-item-pic"><img data-original="/upload/p2.jpg"></div>
  <div class="module-item-titlebox"><div class="module-item-title">第三者</div></div>
  <div class="module-item-note">更新至8集</div></a>
</div></body></html>`

func TestXBPQPosterTemplateArrayAnchor(t *testing.T) {
	rule, ok := parseXBPQRule(xbpqPosterRuleJSON)
	if !ok {
		t.Fatal("poster-items 简写规则解析失败")
	}
	array := rule.field("数组")
	if !strings.Contains(array, `[包含:module-poster-item module-item]`) {
		t.Fatalf("模板未补 module-poster-item [包含:] 数组锚点: %q", array)
	}
	if !strings.Contains(rule.field("播放数组"), `class="module-play-list-content&&</div>`) {
		t.Fatal("模板未补 module-play-list-content 播放数组")
	}
	if rule.field("线路数组") != `class="module-play-list-content&&</div>` {
		t.Fatalf("线路数组错误: %q", rule.field("线路数组"))
	}
	if !strings.Contains(rule.field("跳转播放链接"), `player_aaaa_`) {
		t.Fatalf("跳转播放链接未含 player_aaaa_ 形态: %q", rule.field("跳转播放链接"))
	}
	if !strings.Contains(rule.field("副标题"), `module-item-note`) {
		t.Fatal("副标题未补 module-item-note")
	}
	if !strings.Contains(rule.field("简介"), `module-info-intro-content`) {
		t.Fatal("简介未补 module-info-intro-content")
	}
	if !strings.Contains(rule.field("搜索数组"), `module-card-item`) {
		t.Fatal("搜索数组未补 module-card-item 锚点")
	}
	if rule.field("播放列表") != `<a` {
		t.Fatalf("播放列表分隔符应为 <a（截取链），实际: %q", rule.field("播放列表"))
	}
}

func TestXBPQPosterCatalogWithTemplateDefaults(t *testing.T) {
	d, server := xbpqFixtureServer(t, func(writer http.ResponseWriter, request *http.Request) {
		writer.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = writer.Write([]byte(xbpqPosterListPage))
	})
	// 离线测试：规则里的站点域换成 fixture 地址，其余（含 9 槽 dash 分类url 形态）不变，
	// 保证走同一套 MacCMS 模板识别与 [包含:] 数组锚点。
	rule, _ := parseXBPQRule(strings.ReplaceAll(xbpqPosterRuleJSON, "https://www.qqys01.com", server.URL))
	d.providerMu.Lock()
	d.providerHosts["custom:pptest"] = server.URL
	d.providerMu.Unlock()
	items, _, err := d.xbpqCatalog(context.Background(), "custom:pptest", server.URL, 1, "1", rule)
	if err != nil {
		t.Fatalf("poster 模板目录失败: %v", err)
	}
	if len(items) != 2 {
		t.Fatalf("期望 2 条海报卡，实际 %d: %+v", len(items), items)
	}
	if items[0].Title != "超级少女" {
		t.Fatalf("首条标题错误: %q", items[0].Title)
	}
	if items[0].SourceID != "12543" {
		t.Fatalf("数字 ID 错误: %q", items[0].SourceID)
	}
}

func TestXBPQDetailGluedLinkNumericID(t *testing.T) {
	// 详情url 写了粘连模板 /voddetail{id}.html 时，目录 ID 应提数字形态。
	rule, ok := parseXBPQRule(xbpqPosterRuleJSON)
	if !ok {
		t.Fatal("规则解析失败")
	}
	id := xbpqIDFromLink("https://www.qqys01.com/voddetail12543.html", rule.field("详情url", "详情页url") != "")
	if id != "12543" {
		t.Fatalf("粘连链接数字 ID 提取错误: %q", id)
	}
	page := xbpqRenderURL(rule.field("详情url", "详情页url"), "https://www.qqys01.com", map[string]string{"id": id})
	if page != "https://www.qqys01.com/voddetail12543.html" {
		t.Fatalf("详情url 模板渲染错误: %q", page)
	}
}

func TestXBPQModulePlayListRoutesCollapse(t *testing.T) {
	// mxone poster-items 详情页：两条线路各一个 module-play-list-content 容器。
	body := `<html><body>
<div class="module-play-list-content" data-dropdown-value="资源1">
  <a class="module-play-list-link" href="/vodplay/31722-1-1.html"><span>第1集</span></a>
  <a class="module-play-list-link" href="/vodplay/31722-1-2.html"><span>第2集</span></a>
</div>
<div class="module-play-list-content" data-dropdown-value="资源2">
  <a class="module-play-list-link" href="/vodplay/31722-2-1.html"><span>第1集</span></a>
  <a class="module-play-list-link" href="/vodplay/31722-2-2.html"><span>第2集</span></a>
  <a class="module-play-list-link" href="/vodplay/31722-2-3.html"><span>第3集</span></a>
</div></body></html>`
	rule, ok := parseXBPQRule(xbpqPosterRuleJSON)
	if !ok {
		t.Fatal("规则解析失败")
	}
	// MVP：只返回集数最多的主线路（资源2 的 3 集）。
	best := xbpqEpisodes(body, "https://www.qqys01.com/vodplay/31722-1-1.html", rule)
	if len(best) != 3 || best[2].url != "https://www.qqys01.com/vodplay/31722-2-3.html" {
		t.Fatalf("最全线路错误: %+v", best)
	}
	if best[0].title != "第1集" {
		t.Fatalf("分集标题错误: %q", best[0].title)
	}
}

func TestXBPQIframeBase64Fallback(t *testing.T) {
	// mxone 取流末路：播放页只有 iframe src="?url=<base64 m3u8>"，无 player_data。
	m3u8 := "https://cdn.example.cn/20260721/8794_fe49fbfd/index.m3u8"
	encoded := base64.StdEncoding.EncodeToString([]byte(m3u8))
	body := `<html><body><iframe src="https://www.hanjuds.com/dafanjie/url?url=` + encoded + `"></iframe></body></html>`
	if got := maccmsPlayerURL(body); got != m3u8 {
		t.Fatalf("iframe base64 解码错误: %q want %q", got, m3u8)
	}
}
