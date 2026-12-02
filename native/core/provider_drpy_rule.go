package core

// drpy 规则对象风格解释器：真实世界的 drpy 源几乎全是 `var rule = {...}`
// 对象风格（官方 drpy2 运行时吃的格式），与函数风格（function home(){...}）
// 是两套契约。本文件按官方 drpy2.js 的语义实现 MVP 子集：
//
//   - 规则加载：脚本在 goja 里执行，提取 rule 全局对象；rule.模板 继承
//     内嵌模板库（drpy_muban.js，与官方 js/模板.js 同源）；homeUrl/url/
//     searchUrl 按官方 init 逻辑规范化；headers 里的 UA 常量替换为真实 UA。
//   - 分类：class_parse（静态 class_name/class_url 优先，js: 片段次之，
//     「列表;名称;链接;正则」四段式兜底）。
//   - 目录：url 模板（fyclass/fypage/[首页链接]/fyfilter 占位）+ 一级
//     五段式（列表;标题;图片;描述;链接，链接段可 + 连接多段）。
//   - 搜索：searchUrl（** 为关键词）+ 搜索（* 继承一级 / 五段式 / js: 片段）。
//   - 详情：二级（* 直链播放 / 对象式 title/img/desc/content/tabs/lists，
//     lists 的 :eq(#id) 按线路序号替换）。
//   - 播放：play_parse+lazy 的 js: 免嗅片段（input 变量进出），直链直接
//     返回，网页地址走嗅探（页面里找 m3u8/mp4 直链）。
//
// 未支持的官方特性（遇到时按空值兜底，不致命）：筛选 UI（filter/filter_url
// 只做占位清理）、pagecount、play_json、代理、二级 js: 重定向、图片替换。

import (
	rustDrpyRule "rust-anything.local/portapi_drpy_rule_rs"

	"context"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"regexp"
	"strings"
	"time"

	"github.com/dop251/goja"

	"duanjuapp/native/provider"
)

//go:embed drpy_muban.js
var drpyMubanJS string

// drpyRuleDeclPattern 识别规则对象风格脚本（官方规定 js 源必须含 var rule）。
var drpyRuleDeclPattern = regexp.MustCompile(`var\s+rule\s*=`)

// drpyIsRuleStyleScript 判断脚本是否规则对象风格。
func drpyIsRuleStyleScript(script string) bool{
	// 已切 Rust（portapi-drpy-rule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDrpyRule.PortDrpyIsRuleStyleScript(script)
}

// drpyUAConstants 是规则 headers 里允许的 UA 常量名 → 真实 UA。
var drpyUAConstants = map[string]string{
	"MOBILE_UA": "Mozilla/5.0 (Linux; Android 11; M2007J3SC Build/RKQ1.200826.002; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/77.0.3865.120 MQQBrowser/6.2 TBS/045714 Mobile Safari/537.36",
	"PC_UA":     "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/95.0.4638.54 Safari/537.36",
	"UC_UA":     "Mozilla/5.0 (Linux; U; Android 13; zh-CN; M2007J3SC Build/RKQ1.200826.002) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/100.0.4896.58 UCBrowser/15.5.5.1242 Mobile Safari/537.36",
	"IOS_UA":    "Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1",
	"UA":        duanjuUserAgent,
}

// drpyRuleDef 是规则对象里本引擎消费的字段（官方字段名的 JSON 直映）。
type drpyRuleDef struct {
	Title       string            `json:"title"`
	Host        string            `json:"host"`
	HomeURL     string            `json:"homeUrl"`
	URL         string            `json:"url"`
	SearchURL   string            `json:"searchUrl"`
	ClassName   string            `json:"class_name"`
	ClassURL    string            `json:"class_url"`
	ClassParse  string            `json:"class_parse"`
	CateExclude string            `json:"cate_exclude"`
	TabExclude  string            `json:"tab_exclude"`
	Searchable  int               `json:"searchable"`
	PlayParse   bool              `json:"play_parse"`
	Lazy        string            `json:"lazy"`
	Double      bool              `json:"double"`
	// 官方字段名是中文（一级/搜索/二级），Go 里中文字段名首字符非大写
	// 视为未导出，encoding/json 不会填充，故用 ASCII 名 + JSON tag 映射。
	Catalog    string            `json:"一级"`
	Recommend  string            `json:"推荐"`
	SearchRule string            `json:"搜索"`
	DetailRule json.RawMessage   `json:"二级"`
	DetailURL  string            `json:"detailUrl"`
	Headers    map[string]string `json:"headers"`
}

// drpyRuleDetail 是二级对象式规则的字段。
type drpyRuleDetail struct {
	Title    string `json:"title"`
	Img      string `json:"img"`
	Desc     string `json:"desc"`
	Content  string `json:"content"`
	Tabs     string `json:"tabs"`
	TabText  string `json:"tab_text"`
	Lists    string `json:"lists"`
	ListText string `json:"list_text"`
	ListURL  string `json:"list_url"`
}

// drpyRuleRuntime 是规则对象风格源的运行时：复用函数风格的宿主原语基建，
// 环节逻辑在 Go 侧按官方语义实现，js: 片段才进 goja。
type drpyRuleRuntime struct {
	*drpyRuntime
	rule    drpyRuleDef
	detail  *drpyRuleDetail // 二级对象式规则（二级 === "*" 时为 nil）
	headers map[string]string
}

// drpyEngine 是两种风格运行时的统一环节接口，drpySource 按脚本风格分发。
type drpyEngine interface {
	Categories(ctx context.Context) ([]provider.CatalogCategory, error)
	CatalogPage(ctx context.Context, page int, category, query string) ([]Drama, bool, error)
	SearchPage(ctx context.Context, query string, page int) ([]Drama, bool, error)
	Detail(ctx context.Context, sourceID string) (Drama, []Chapter, error)
	ResolveMedia(ctx context.Context, task Task) (provider.Media, error)
}

// newDRPYRuleRuntime 加载规则对象风格脚本并提取规范化后的规则。
func newDRPYRuleRuntime(d *Downloader, sourceID, base, script string) (*drpyRuleRuntime, error) {
	runtime := &drpyRuleRuntime{drpyRuntime: &drpyRuntime{
		vm:         goja.New(),
		downloader: d,
		sourceID:   sourceID,
		base:       strings.TrimRight(strings.TrimSpace(base), "/"),
	}}
	vm := runtime.vm
	for name, value := range map[string]any{
		"SOURCE_ID": sourceID,
		"BASE":      runtime.base,
		"UA":        duanjuUserAgent,
	} {
		if err := vm.Set(name, value); err != nil {
			return nil, err
		}
	}
	for name, primitive := range runtime.hostPrimitives() {
		if err := vm.Set(name, primitive); err != nil {
			return nil, err
		}
	}
	// 官方 UA 常量：js: 片段里可能直接引用。
	for name, agent := range drpyUAConstants {
		if err := vm.Set(name, agent); err != nil {
			return nil, err
		}
	}
	// 同步抓取原语与解析三件套命名空间（jsp.pdfh/pdfa/pd）。
	if err := vm.Set("request", runtime.primitiveRequest); err != nil {
		return nil, err
	}
	if err := vm.Set("post", runtime.primitivePost); err != nil {
		return nil, err
	}
	// $js.toString(fn)：官方 drpy2 运行时辅助，把箭头函数转成源码字符串
	// 存进规则字段（hostJs/lazy/proxy_rule 等），运行时再按 js 片段求值。
	// goja 对函数值取 String() 即按 Function.prototype.toString 语义返回源码。
	if err := vm.Set("$js", map[string]any{
		"toString": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(call.Argument(0).String())
		},
	}); err != nil {
		return nil, err
	}
	if err := vm.Set("jsp", map[string]any{
		"pdfh": runtime.primitivePDFH,
		"pdfa": runtime.primitivePDFA,
		"pd":   runtime.primitivePD,
	}); err != nil {
		return nil, err
	}
	// 官方运行时里源脚本可用的杂项全局：日志、缓存、jinja2 渲染。
	// MVP 全部按空操作/透传兜底。
	for name, value := range map[string]any{
		"print": func(args ...any) {},
		"log":   func(args ...any) {},
		"setItem": func(key, value string) {},
		"getItem": func(key string) string { return "" },
		"cheerio": map[string]any{
			"jinja2": func(template string, data any) string { return template },
		},
	} {
		if err := vm.Set(name, value); err != nil {
			return nil, err
		}
	}
	// setResult(d)：js: 片段把结果数组交给宿主（官方语义为设置 VODS 全局）。
	if err := vm.Set("setResult", func(value goja.Value) {
		_ = vm.Set("VODS", value)
	}); err != nil {
		return nil, err
	}
	// 模板库先于源脚本加载：脚本序言可能改模板字段（如 muban.短视.二级.title）。
	if _, err := vm.RunString(drpyMubanJS); err != nil {
		return nil, fmt.Errorf("drpy 模板库加载失败: %w", err)
	}
	// 源脚本。
	if _, err := vm.RunString(script); err != nil {
		return nil, fmt.Errorf("drpy 源脚本加载失败: %w", err)
	}
	// 模板继承 + 字段规范化（对齐官方 init 的处理顺序），导出规则。
	// 模板取全局 muban（官方运行时同款）：源脚本序言对 muban.模板.xxx 的
	// 改动能带进继承；getMubans() 每次返回新副本，不能用。
	rawRule, err := vm.RunString(`(function(){
		var mubans = (typeof muban !== 'undefined' && muban) ? muban :
			((typeof getMubans === 'function') ? getMubans() : {});
		var r = (typeof rule === 'undefined' || rule === null) ? {} : rule;
		if (r.模板 && mubans[r.模板]) {
			r = Object.assign(JSON.parse(JSON.stringify(mubans[r.模板])), r);
		}
		r.host = (r.host || '').replace(/\/+$/, '');
		r.homeUrl = r.homeUrl || '';
		r.url = r.url || '';
		r.searchUrl = r.searchUrl || '';
		r.detailUrl = r.detailUrl || '';
		r.lazy = r.lazy || '';
		r.一级 = r.一级 || '';
		r.搜索 = r.搜索 || '';
		r.二级 = r.二级 === undefined ? '' : r.二级;
		return JSON.stringify(r);
	})()`)
	if err != nil {
		return nil, fmt.Errorf("drpy 规则导出失败: %w", err)
	}
	var rule drpyRuleDef
	if err := json.Unmarshal([]byte(rawRule.String()), &rule); err != nil {
		return nil, fmt.Errorf("drpy 规则解析失败: %w", err)
	}
	if strings.TrimSpace(rule.Host) == "" {
		return nil, errors.New("drpy 规则缺少 host")
	}
	// homeUrl 兜底 host；url/searchUrl 相对地址按 host 补全（官方 init 逻辑）。
	if rule.HomeURL == "" {
		rule.HomeURL = rule.Host
	} else if !strings.HasPrefix(rule.HomeURL, "http") {
		rule.HomeURL = duanjuAbsolute(rule.Host, rule.HomeURL)
	}
	if rule.URL != "" && !strings.HasPrefix(rule.URL, "http") {
		rule.URL = duanjuAbsolute(rule.Host, rule.URL)
	}
	if rule.SearchURL != "" && !strings.HasPrefix(rule.SearchURL, "http") {
		rule.SearchURL = duanjuAbsolute(rule.Host, rule.SearchURL)
	}
	runtime.rule = rule
	// 二级：字符串 "*" 表示无详情页（一级链接直连播放）；对象式解析字段。
	if len(rule.DetailRule) > 0 && rule.DetailRule[0] == '{' {
		var detail drpyRuleDetail
		if err := json.Unmarshal(rule.DetailRule, &detail); err != nil {
			return nil, fmt.Errorf("drpy 二级规则解析失败: %w", err)
		}
		runtime.detail = &detail
	}
	// 请求头：UA 常量替换为真实 UA（官方 init 同款处理）。
	runtime.headers = map[string]string{}
	for key, value := range rule.Headers {
		if actual, ok := drpyUAConstants[strings.TrimSpace(value)]; ok {
			value = actual
		}
		runtime.headers[key] = value
	}
	if len(runtime.headers) > 0 {
		runtime.ruleHeaders = runtime.headers
	}
	return runtime, nil
}

// fetchPage 按规则请求头抓取页面；失败返回空串（官方 getHtml 语义）。
func (r *drpyRuleRuntime) fetchPage(ctx context.Context, address string) string {
	request := duanjuRequest{
		Method:  "GET",
		Address: address,
		Referer: r.rule.Host + "/",
		Agent:   duanjuUserAgent,
		Headers: r.headers,
	}
	payload, err := r.downloader.duanjuDo(ctx, request)
	if err != nil {
		return ""
	}
	return string(payload)
}

// buildPageURL 构造分页地址：fyclass/fyfilter/fypage 占位 + [首页链接] 语法
// （第 1 页取 [] 内地址，之后取 [] 前地址，官方 categoryParse 语义）。
func (r *drpyRuleRuntime) buildPageURL(template, category string, page int) string {
	address := strings.ReplaceAll(template, "fyclass", category)
	// 筛选占位：MVP 无筛选 UI，fyfilter 与 {{fl...}} 表达式清空，
	// 形如 /vodshow/fyclassfyfilter.html 退化为 /vodshow/{id}.html。
	address = strings.ReplaceAll(address, "fyfilter", "")
	address = drpyJinjaExpr.ReplaceAllString(address, "")
	if bracket := strings.Index(address, "["); bracket >= 0 && strings.Contains(address, "]") {
		if page == 1 {
			inner := address[bracket+1 : strings.Index(address, "]")]
			address = address[:bracket] + inner
		} else {
			address = address[:bracket]
		}
	}
	return r.expandPage(address, page)
}

// expandPage 展开 fypage：支持 (fypage+1) 这类算术（官方用 eval，这里
// 借 goja 求值，失败按字面替换兜底）。
func (r *drpyRuleRuntime) expandPage(address string, page int) string {
	if !strings.Contains(address, "fypage") {
		return address
	}
	if open := strings.Index(address, "("); open >= 0 && strings.Contains(address, ")") {
		expr := address[open+1 : strings.Index(address, ")")]
		if strings.Contains(expr, "fypage") {
			if value, err := r.evalInt(strings.ReplaceAll(expr, "fypage", fmt.Sprintf("%d", page))); err == nil {
				return strings.ReplaceAll(strings.ReplaceAll(address, expr, fmt.Sprintf("%d", value)), "(", "")
			}
		}
	}
	return strings.ReplaceAll(address, "fypage", fmt.Sprintf("%d", page))
}

// evalInt 在 goja 里求值一个算术表达式（fypage 算术用）。
func (r *drpyRuleRuntime) evalInt(expression string) (int, error) {
	value, err := r.vm.RunString("(" + expression + ")")
	if err != nil {
		return 0, err
	}
	return int(value.ToInteger()), nil
}

// drpyJinjaExpr 匹配 {{...}} 模板表达式（筛选占位清理用）。
var drpyJinjaExpr = regexp.MustCompile(`\{\{[^}]*\}\}`)

// drpyCleanText 去掉规则取出的标题/备注里的换行与首尾空白（官方同款清洗）。
func drpyCleanText(text string) string{
	// 已切 Rust（portapi-drpy-rule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDrpyRule.PortDrpyCleanText(text)
}

// drpyCateAllowed 判断分类名是否被 cate_exclude 过滤。
func (r *drpyRuleRuntime) drpyCateAllowed(name string) bool {
	if strings.TrimSpace(r.rule.CateExclude) == "" {
		return true
	}
	pattern, err := regexp.Compile(r.rule.CateExclude)
	if err != nil {
		return true
	}
	return !pattern.MatchString(name)
}

// drpyRegexGroup 用正则从链接里提取分类 ID（官方取第 1 个捕获组，
// 无捕获组时退回整段匹配）。
func drpyRegexGroup(pattern, value string) string{
	// 已切 Rust（portapi-drpy-rule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDrpyRule.PortDrpyRegexGroup(pattern, value)
}

func (r *drpyRuleRuntime) Categories(ctx context.Context) ([]provider.CatalogCategory, error) {
	categories := make([]provider.CatalogCategory, 0, 8)
	// 静态分类（class_name/class_url 按 & 对齐）优先。
	if strings.TrimSpace(r.rule.ClassName) != "" && strings.TrimSpace(r.rule.ClassURL) != "" {
		names := strings.Split(r.rule.ClassName, "&")
		ids := strings.Split(r.rule.ClassURL, "&")
		for index := 0; index < len(names) && index < len(ids); index++ {
			name := strings.TrimSpace(names[index])
			id := strings.TrimSpace(ids[index])
			if name == "" || id == "" {
				continue
			}
			categories = append(categories, provider.CatalogCategory{ID: id, Name: name})
		}
		if len(categories) > 0 {
			return categories, nil
		}
	}
	parse := strings.TrimSpace(r.rule.ClassParse)
	if parse == "" {
		return categories, nil
	}
	r.callMu.Lock()
	defer r.callMu.Unlock()
	r.ctx = ctx
	if strings.HasPrefix(parse, "js:") {
		// js: 片段：input 为首页地址，执行后 input 变成分类数组。
		_ = r.vm.Set("input", r.rule.HomeURL)
		if _, err := r.runSnippet(parse); err != nil {
			return categories, nil // 官方对 js 分类失败按空分类兜底
		}
		raw := r.vm.Get("input")
		if raw == nil || goja.IsUndefined(raw) || goja.IsNull(raw) {
			return categories, nil
		}
		exported, ok := raw.Export().([]any)
		if !ok {
			return categories, nil
		}
		for _, item := range exported {
			entry, ok := item.(map[string]any)
			if !ok {
				continue
			}
			id, _ := entry["type_id"].(string)
			name, _ := entry["type_name"].(string)
			if id == "" || name == "" || !r.drpyCateAllowed(name) {
				continue
			}
			categories = append(categories, provider.CatalogCategory{ID: id, Name: name})
		}
		return categories, nil
	}
	parts := strings.Split(parse, ";")
	if len(parts) < 3 {
		return categories, nil
	}
	pageHTML := r.fetchPage(ctx, r.rule.HomeURL)
	if pageHTML == "" {
		return categories, nil
	}
	for _, element := range drpyPDFA(pageHTML, parts[0]) {
		name := drpyCleanText(drpyPDFH(element, parts[1]))
		link := drpyPDFH(element, parts[2])
		if link != "" && !strings.HasPrefix(link, "http") {
			link = duanjuAbsolute(r.rule.Host, link)
		}
		if len(parts) > 3 && strings.TrimSpace(parts[3]) != "" {
			link = drpyRegexGroup(parts[3], link)
		}
		if name == "" || link == "" || !r.drpyCateAllowed(name) {
			continue
		}
		categories = append(categories, provider.CatalogCategory{ID: link, Name: name})
	}
	return categories, nil
}

// runSnippet 执行 js: 片段（调用方需已持锁），带超时熔断。
func (r *drpyRuleRuntime) runSnippet(snippet string) (goja.Value, error) {
	code := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(snippet), "js:"))
	timeout := r.phaseTimeout
	if timeout <= 0 {
		timeout = drpyPhaseTimeout
	}
	timer := time.AfterFunc(timeout, func() { r.vm.Interrupt("片段执行超时") })
	defer timer.Stop()
	return r.vm.RunString(code)
}

// drpyRuleVodsToDramas 把 js: 片段返回的条目（title/url 或 vod_name/vod_id
// 两种键风格）映射成本地 Drama。
func drpyRuleVodsToDramas(source string, items []any) []Drama {
	// 已切 Rust（portapi-drpy-rule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	itemsJSON, err := json.Marshal(items)
	if err != nil {
		return nil
	}
	out := rustDrpyRule.PortDrpyRuleVodsToDramas(source, string(itemsJSON))
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil
	}
	var dramas []Drama
	if err := json.Unmarshal([]byte(out), &dramas); err != nil {
		return nil
	}
	return dramas
}


// drpyListRuleToDramas 按五段式列表规则（列表;标题;图片;描述;链接）解析页面。
// 链接段可含 + 连接的多段（官方用 $ 连接，MVP 只取第一段作为详情链接）。
func (r *drpyRuleRuntime) drpyListRuleToDramas(ctx context.Context, pageHTML, listRule string) []Drama {
	parts := strings.Split(strings.TrimSpace(listRule), ";")
	if len(parts) < 5 {
		return nil
	}
	listSelector, titleRule, imgRule, descRule, linkRule := parts[0], parts[1], parts[2], parts[3], parts[4]
	dramas := make([]Drama, 0, 24)
	for _, element := range drpyPDFA(pageHTML, listSelector) {
		title := drpyCleanText(drpyPDFH(element, titleRule))
		if title == "" {
			continue
		}
		pic := drpyPDFH(element, imgRule)
		if pic != "" && !strings.HasPrefix(pic, "http") {
			pic = duanjuAbsolute(r.rule.Host, pic)
		}
		remark := drpyCleanText(drpyPDFH(element, descRule))
		link := drpyPDFH(element, strings.Split(linkRule, "+")[0])
		if link == "" {
			continue
		}
		if !strings.HasPrefix(link, "http") {
			link = duanjuAbsolute(r.rule.Host, link)
		}
		drama := Drama{
			ID: providerDramaID(r.sourceID, link), Source: r.sourceID, SourceID: link,
			Title: title, Cover: pic, Remark: remark,
			ChannelName: duanjuSourceName(r.sourceID),
		}
		// 二级 === "*"：无详情页，标题/封面随链接一起带进详情（官方 @@ 附加语义）。
		if r.detail == nil {
			drama.Intro = title
		}
		dramas = append(dramas, drama)
	}
	return dramas
}

func (r *drpyRuleRuntime) CatalogPage(ctx context.Context, page int, category, query string) ([]Drama, bool, error) {
	if strings.TrimSpace(query) != "" {
		items, _, err := r.SearchPage(ctx, query, page)
		return items, false, err
	}
	listRule := strings.TrimSpace(r.rule.Catalog)
	if listRule == "" {
		return nil, false, errors.New("drpy 规则缺少一级")
	}
	address := r.buildPageURL(r.rule.URL, category, page)
	pageHTML := r.fetchPage(ctx, address)
	if pageHTML == "" {
		return nil, false, fmt.Errorf("drpy 源分类页抓取失败: %s", address)
	}
	dramas := r.drpyListRuleToDramas(ctx, pageHTML, listRule)
	// 官方 pagecount 默认 999（永远可翻页）；MVP 按本页有数据判断还有下一页。
	return dramas, len(dramas) > 0, nil
}

func (r *drpyRuleRuntime) Search(ctx context.Context, host provider.Host, query string) ([]Drama, error) {
	items, _, err := r.SearchPage(ctx, query, 1)
	return items, err
}

func (r *drpyRuleRuntime) SearchPage(ctx context.Context, query string, page int) ([]Drama, bool, error) {
	if r.rule.Searchable == 0 {
		return nil, false, errors.New("drpy 源未开启搜索")
	}
	searchRule := strings.TrimSpace(r.rule.SearchRule)
	if searchRule == "*" && strings.TrimSpace(r.rule.Catalog) != "" {
		searchRule = strings.TrimSpace(r.rule.Catalog)
	}
	if searchRule == "" {
		return nil, false, errors.New("drpy 规则缺少搜索")
	}
	r.callMu.Lock()
	defer r.callMu.Unlock()
	r.ctx = ctx
	// 搜索地址：** 为关键词；[...] 首页语法同分类（官方 searchParse 语义）。
	address := strings.ReplaceAll(r.rule.SearchURL, "**", url.QueryEscape(query))
	address = r.buildPageURL(address, "", page)
	if strings.HasPrefix(searchRule, "js:") {
		_ = r.vm.Set("input", address)
		_ = r.vm.Set("MY_PAGE", page)
		_ = r.vm.Set("KEY", query)
		_ = r.vm.Set("VODS", goja.Undefined())
		if _, err := r.runSnippet(searchRule); err != nil {
			return nil, false, fmt.Errorf("drpy 搜索片段执行失败: %w", err)
		}
		raw := r.vm.Get("VODS")
		if raw == nil || goja.IsUndefined(raw) || goja.IsNull(raw) {
			return nil, false, nil
		}
		items, ok := raw.Export().([]any)
		if !ok {
			return nil, false, nil
		}
		return drpyRuleVodsToDramas(r.sourceID, items), len(items) > 0, nil
	}
	pageHTML := r.fetchPage(ctx, address)
	if pageHTML == "" {
		return nil, false, fmt.Errorf("drpy 源搜索页抓取失败: %s", address)
	}
	dramas := r.drpyListRuleToDramas(ctx, pageHTML, searchRule)
	return dramas, len(dramas) > 0, nil
}

// drpySplitDetailID 拆详情 ID：官方把「链接@@标题@@封面」或「分类$链接」
// 打包进 vod_id，这里还原出真实链接与附加信息。
func drpySplitDetailID(sourceID string) (link, title, pic string) {
	// 已切 Rust（portapi-drpy-rule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustDrpyRule.PortDrpySplitDetailID(sourceID)
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return "", "", ""
	}
	var parts []string
	if err := json.Unmarshal([]byte(out), &parts); err != nil || len(parts) != 3 {
		return "", "", ""
	}
	return parts[0], parts[1], parts[2]
}


func (r *drpyRuleRuntime) Detail(ctx context.Context, sourceID string) (Drama, []Chapter, error) {
	link, packedTitle, packedPic := drpySplitDetailID(sourceID)
	if link == "" {
		return Drama{}, nil, errors.New("drpy 源详情链接为空")
	}
	drama := Drama{
		ID: providerDramaID(r.sourceID, sourceID), Source: r.sourceID, SourceID: sourceID,
		Title: packedTitle, Cover: packedPic,
		ChannelName: duanjuSourceName(r.sourceID),
	}
	// 二级 === "*"：一级链接就是播放地址，直接出单集。
	if r.detail == nil {
		if packedTitle != "" {
			drama.Title = packedTitle
		}
		drama.EpisodeCount = json.Number("1")
		chapter := duanjuChapter(r.sourceID, sourceID, 1, "正片", link, link, r.rule.Host+"/")
		return drama, []Chapter{chapter}, nil
	}
	r.callMu.Lock()
	defer r.callMu.Unlock()
	r.ctx = ctx
	pageHTML := r.fetchPage(ctx, link)
	if pageHTML == "" {
		return Drama{}, nil, fmt.Errorf("drpy 源详情页抓取失败: %s", link)
	}
	detail := r.detail
	if title := drpyCleanText(drpyPDFH(pageHTML, strings.Split(detail.Title, ";")[0])); title != "" {
		drama.Title = title
	}
	if pic := drpyPDFH(pageHTML, detail.Img); pic != "" {
		if !strings.HasPrefix(pic, "http") {
			pic = duanjuAbsolute(r.rule.Host, pic)
		}
		drama.Cover = pic
	}
	if content := drpyCleanText(drpyPDFH(pageHTML, strings.Split(detail.Content, ";")[0])); content != "" {
		drama.Intro = content
		drama.Desc = content
	}
	// 备注取 desc 第一段（官方 desc 依次是 备注/年份/地区/主演/导演）。
	if descParts := strings.Split(detail.Desc, ";"); len(descParts) > 0 {
		if remark := drpyCleanText(drpyPDFH(pageHTML, descParts[0])); remark != "" {
			drama.Remark = remark
		}
	}
	// 线路名列表：tabs 选择器 + tab_text 取名，重名自动加序号（官方语义）。
	tabSelector := strings.TrimSpace(strings.Split(detail.Tabs, ";")[0])
	tabTextRule := strings.TrimSpace(detail.TabText)
	if tabTextRule == "" {
		tabTextRule = "body&&Text"
	}
	var tabNames []string
	if tabSelector != "" && tabSelector != "*" {
		seen := map[string]int{}
		for _, element := range drpyPDFA(pageHTML, tabSelector) {
			name := drpyCleanText(drpyPDFH(element, tabTextRule))
			if name == "" {
				name = "线路空"
			}
			if r.rule.TabExclude != "" {
				if pattern, err := regexp.Compile(r.rule.TabExclude); err == nil && pattern.MatchString(name) {
					continue
				}
			}
			seen[name]++
			if seen[name] > 1 {
				name = fmt.Sprintf("%s%d", name, seen[name]-1)
			}
			tabNames = append(tabNames, name)
		}
	}
	if len(tabNames) == 0 {
		tabNames = []string{"默认线路"}
	}
	// 选集：lists 选择器按线路序号替换 :eq(#id)，逐线路解析「文本$链接」。
	listTextRule := strings.TrimSpace(detail.ListText)
	if listTextRule == "" {
		listTextRule = "body&&Text"
	}
	listURLRule := strings.TrimSpace(detail.ListURL)
	if listURLRule == "" {
		listURLRule = "a&&href"
	}
	var best []Chapter
	for index := range tabNames {
		lineSelector := strings.ReplaceAll(detail.Lists, "#idv", tabNames[index])
		lineSelector = strings.ReplaceAll(lineSelector, "#id", fmt.Sprintf("%d", index))
		var chapters []Chapter
		number := 0
		for _, element := range drpyPDFA(pageHTML, lineSelector) {
			title := drpyCleanText(drpyPDFH(element, listTextRule))
			address := drpyPDFH(element, listURLRule)
			if address == "" {
				continue
			}
			if !strings.HasPrefix(address, "http") {
				address = duanjuAbsolute(r.rule.Host, address)
			}
			number++
			chapters = append(chapters, duanjuChapter(r.sourceID, sourceID, number, title, address, address, r.rule.Host+"/"))
		}
		if len(chapters) > len(best) {
			best = chapters
		}
	}
	if len(best) == 0 {
		return Drama{}, nil, errors.New("drpy 源详情未解析到分集")
	}
	sortDuanjuChapters(best)
	drama.EpisodeCount = json.Number(fmt.Sprintf("%d", len(best)))
	return drama, best, nil
}

// drpyIsDirectMedia 判断地址是否可直接播放的媒体直链。
func drpyIsDirectMedia(address string) bool{
	// 已切 Rust（portapi-drpy-rule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDrpyRule.PortDrpyIsDirectMedia(address)
}

// drpySniffMedia 从播放页 HTML 里嗅探媒体直链（官方靠壳子嗅探，这里用
// 正则扫 m3u8/mp4 等直链，取第一个）。
var drpyMediaPattern = regexp.MustCompile(`https?://[^\s"'<>\\]+?\.(?:m3u8|mp4|mkv|flv|ts)[^\s"'<>\\]*`)

func drpySniffMedia(pageHTML string) string{
	// 已切 Rust（portapi-drpy-rule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDrpyRule.PortDrpySniffMedia(pageHTML)
}

func (r *drpyRuleRuntime) ResolveMedia(ctx context.Context, task Task) (provider.Media, error) {
	address := strings.TrimSpace(task.Chapter.VideoURL)
	if address == "" {
		return provider.Media{}, errors.New("drpy 源播放地址为空")
	}
	r.callMu.Lock()
	defer r.callMu.Unlock()
	r.ctx = ctx
	// 免嗅片段：input 进出，返回对象 {url, parse, jx} 或字符串。
	if r.rule.PlayParse && strings.TrimSpace(r.rule.Lazy) != "" {
		_ = r.vm.Set("input", address)
		_ = r.vm.Set("MY_FLAG", task.Chapter.Title)
		if _, err := r.runSnippet(r.rule.Lazy); err == nil {
			if value := r.vm.Get("input"); value != nil && !goja.IsUndefined(value) && !goja.IsNull(value) {
				if exported, ok := value.Export().(map[string]any); ok {
					if text, ok := exported["url"].(string); ok && strings.TrimSpace(text) != "" {
						address = strings.TrimSpace(text)
					}
				} else if text, ok := value.Export().(string); ok && strings.TrimSpace(text) != "" {
					address = strings.TrimSpace(text)
				}
			}
		}
		// 片段失败按原地址继续（官方 lazy_play 兜底语义）。
	}
	if drpyIsDirectMedia(address) {
		return provider.Media{URL: address, Referer: r.rule.Host + "/"}, nil
	}
	// 网页地址：抓播放页嗅探直链。
	pageHTML := r.fetchPage(ctx, address)
	if pageHTML != "" {
		if found := drpySniffMedia(pageHTML); found != "" {
			return provider.Media{URL: found, Referer: r.rule.Host + "/"}, nil
		}
	}
	return provider.Media{}, fmt.Errorf("drpy 源未嗅探到播放直链: %s", address)
}
