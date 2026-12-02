package core

// drpy 自定义源的站源包装器：按脚本风格分发到两个引擎。
//
//   - 规则对象风格（var rule = {...}，真实世界主流）→ drpyRuleRuntime，
//     环节逻辑在 Go 侧按官方 drpy2 语义实现（provider_drpy_rule.go）。
//   - 函数风格（function home(){...}，本引擎自定义契约）→ drpyFuncEngine，
//     六环节由脚本自己实现（provider_drpy.go 运行时 + 本文件映射）。
//
// 自定义源条目带 script 字段时，不再走 maccmsapi 模板家族。脚本本体随
// customSources 段由 Dart 每次启动全量下发，进程内保存即可；运行时在首次
// 调用时惰性创建（注册时还没有 Downloader），创建失败缓存错误，后续调用
// 直接返回。

import (
	rustDrpySource "rust-anything.local/portapi_drpy_source_rs"
	"encoding/hex"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"regexp"
	"strconv"
	"strings"
	"sync"

	"duanjuapp/native/provider"
)

// drpySource 把 drpy 脚本源包装成 provider 契约。
type drpySource struct {
	spec   provider.Spec
	script string // drpy JS 爬虫脚本原文

	mu      sync.Mutex
	engine  drpyEngine
	initErr error // 运行时创建失败时缓存，后续调用直接返回
}

var (
	_ provider.Cataloguer    = (*drpySource)(nil)
	_ provider.Detailer      = (*drpySource)(nil)
	_ provider.Searcher      = (*drpySource)(nil)
	_ provider.MediaResolver = (*drpySource)(nil)
)

func (s *drpySource) Spec() provider.Spec { return s.spec }

// 以下四个方法把 provider 契约委托给按脚本风格选出的引擎。

func (s *drpySource) Categories(ctx context.Context, host provider.Host) ([]provider.CatalogCategory, error) {
	engine, err := s.engineFor(host)
	if err != nil {
		return nil, err
	}
	return engine.Categories(ctx)
}

func (s *drpySource) CatalogPage(ctx context.Context, host provider.Host, page int, category, query string) ([]Drama, bool, error) {
	engine, err := s.engineFor(host)
	if err != nil {
		return nil, false, err
	}
	return engine.CatalogPage(ctx, page, category, query)
}

func (s *drpySource) Search(ctx context.Context, host provider.Host, query string) ([]Drama, error) {
	engine, err := s.engineFor(host)
	if err != nil {
		return nil, err
	}
	items, _, err := engine.SearchPage(ctx, query, 1)
	return items, err
}

func (s *drpySource) Detail(ctx context.Context, host provider.Host, sourceID string) (Drama, []Chapter, error) {
	engine, err := s.engineFor(host)
	if err != nil {
		return Drama{}, nil, err
	}
	return engine.Detail(ctx, sourceID)
}

func (s *drpySource) ResolveMedia(ctx context.Context, host provider.Host, task Task) (provider.Media, error) {
	engine, err := s.engineFor(host)
	if err != nil {
		return provider.Media{}, err
	}
	return engine.ResolveMedia(ctx, task)
}

// engineFor 惰性创建引擎（注册时还没有 Downloader，首次调用才有）。
func (s *drpySource) engineFor(host provider.Host) (drpyEngine, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.engine != nil {
		return s.engine, nil
	}
	if s.initErr != nil {
		return nil, s.initErr
	}
	d := xbpqSourceDownloader(host)
	if d == nil {
		return nil, errors.New("引擎不可用")
	}
	var engine drpyEngine
	var err error
	script := drpyNormalizeScript(s.script)
	if drpyIsRuleStyleScript(script) {
		// 规则对象风格：Go 侧解释器驱动。
		engine, err = newDRPYRuleRuntime(d, s.spec.ID, s.spec.Base, script)
	} else {
		// 函数风格：脚本自实现六环节。
		engine, err = newDRPYFuncEngine(d, s.spec.ID, s.spec.Base, script)
	}
	if err != nil {
		s.initErr = err
		return nil, err
	}
	s.engine = engine
	return engine, nil
}

// drpyNormalizeScript 兼容编码脚本正文（TVBox 常见做法）：
// 单行 base64（可再套 gzip）且能解出 drpy 脚本特征时返回解码文本，否则原样返回。
func drpyNormalizeScript(script string) string {
	trimmed := strings.TrimSpace(script)
	if len(trimmed) < 16 || strings.Contains(trimmed, "\n") {
		return script
	}
	for _, r := range trimmed {
		valid := r >= 'A' && r <= 'Z' || r >= 'a' && r <= 'z' ||
			r >= '0' && r <= '9' || r == '+' || r == '/' || r == '='
		if !valid {
			return script
		}
	}
	decoded, err := base64.StdEncoding.DecodeString(trimmed)
	if err != nil {
		return script
	}
	// base64(gzip(脚本))：官方 drpy2 运行时支持的常见打包形态。
	if len(decoded) > 2 && decoded[0] == 0x1f && decoded[1] == 0x8b {
		if text, ok := drpyGunzipScript(decoded); ok {
			return text
		}
	}
	text := string(decoded)
	if drpyIsRuleStyleScript(text) || drpyIsFuncStyleScript(text) {
		return text
	}
	return script
}

// drpyGunzipScript 解压 gzip 脚本正文，解出 drpy 脚本特征才算成功；
// 解压上限 2MB，防止异常数据撑爆内存。
func drpyGunzipScript(data []byte) (string, bool) {
	// 已切 Rust（portapi-drpy-source-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustDrpySource.PortDrpySourceGunzipScript(hex.EncodeToString(data))
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return "", false
	}
	var parsed struct {
		OK   bool   `json:"ok"`
		Text string `json:"text"`
	}
	if err := json.Unmarshal([]byte(out), &parsed); err != nil {
		return "", false
	}
	return parsed.Text, parsed.OK
}


// drpyIsFuncStyleScript 判断脚本是否函数风格（导出任一环节函数）。
func drpyIsFuncStyleScript(script string) bool {
	return drpyFuncPhasePattern.MatchString(script)
}

// drpyFuncPhasePattern 匹配函数风格的环节函数定义。
var drpyFuncPhasePattern = regexp.MustCompile(`function\s+(home|category|search|detail|play|init)\s*\(`)

// drpyVod 是 TVBox 列表条目的通用形态（目录/搜索/详情共用字段名）。
type drpyVod struct {
	VodID       string `json:"vod_id"`
	VodName     string `json:"vod_name"`
	VodPic      string `json:"vod_pic"`
	VodRemarks  string `json:"vod_remarks"`
	VodContent  string `json:"vod_content"`
	VodPlayFrom string `json:"vod_play_from"`
	VodPlayURL  string `json:"vod_play_url"`
}

// drpyHome 是 home 环节的返回结构。
type drpyHome struct {
	Class []struct {
		TypeID   string `json:"type_id"`
		TypeName string `json:"type_name"`
	} `json:"class"`
}

// drpyList 是 category/search 环节的返回结构。
type drpyList struct {
	List      []drpyVod `json:"list"`
	PageCount int       `json:"pagecount"`
}

// drpyDetail 是 detail 环节的返回结构。
type drpyDetail struct {
	List []drpyVod `json:"list"`
}

// drpyPlay 是 play 环节的返回结构。
type drpyPlay struct {
	Parse  int               `json:"parse"`
	URL    string            `json:"url"`
	JX     string            `json:"jx"`
	Header map[string]string `json:"header"`
}

// drpyVodsToDramas 把 TVBox 列表条目映射成本地 Drama。
func drpyVodsToDramas(source string, vods []drpyVod) []Drama {
	dramas := make([]Drama, 0, len(vods))
	for _, vod := range vods {
		vodID := strings.TrimSpace(vod.VodID)
		title := strings.TrimSpace(vod.VodName)
		if vodID == "" || title == "" {
			continue
		}
		dramas = append(dramas, Drama{
			ID: providerDramaID(source, vodID), Source: source, SourceID: vodID,
			Title: title, Cover: vod.VodPic, Remark: vod.VodRemarks,
			ChannelName: duanjuSourceName(source),
		})
	}
	return dramas
}

// drpyFuncEngine 是函数风格脚本的环节引擎：六环节由脚本导出的
// init/home/category/search/detail/play 函数实现，这里只做调用与映射。
type drpyFuncEngine struct {
	runtime *drpyRuntime
	spec    provider.Spec
}

// newDRPYFuncEngine 创建函数风格引擎：加载脚本并调用可选的 init 环节。
func newDRPYFuncEngine(d *Downloader, sourceID, base, script string) (*drpyFuncEngine, error) {
	runtime, err := newDRPYRuntime(d, sourceID, base, script)
	if err != nil {
		return nil, err
	}
	// init 环节可选：导出了就调一次（drpy 源常用它初始化配置）。
	if runtime.hasPhase("init") {
		if _, err := runtime.callPhase(context.Background(), "init", ""); err != nil {
			return nil, err
		}
	}
	return &drpyFuncEngine{runtime: runtime, spec: provider.Spec{ID: sourceID, Base: base}}, nil
}

func (e *drpyFuncEngine) Categories(ctx context.Context) ([]provider.CatalogCategory, error) {
	runtime := e.runtime
	if !runtime.hasPhase("home") {
		return nil, errors.New("drpy 源未导出 home")
	}
	var home drpyHome
	if err := runtime.callPhaseInto(ctx, "home", &home, map[string]any{}); err != nil {
		return nil, err
	}
	categories := make([]provider.CatalogCategory, 0, len(home.Class))
	for _, class := range home.Class {
		if strings.TrimSpace(class.TypeID) == "" {
			continue
		}
		categories = append(categories, provider.CatalogCategory{ID: class.TypeID, Name: class.TypeName})
	}
	return categories, nil
}

func (e *drpyFuncEngine) CatalogPage(ctx context.Context, page int, category, query string) ([]Drama, bool, error) {
	if strings.TrimSpace(query) != "" {
		items, _, err := e.SearchPage(ctx, query, page)
		return items, false, err
	}
	runtime := e.runtime
	if !runtime.hasPhase("category") {
		return nil, false, errors.New("drpy 源未导出 category")
	}
	var list drpyList
	if err := runtime.callPhaseInto(ctx, "category", &list, category, page, map[string]any{}, map[string]any{}); err != nil {
		return nil, false, err
	}
	return drpyVodsToDramas(e.spec.ID, list.List), list.PageCount > page, nil
}

func (e *drpyFuncEngine) Search(ctx context.Context, host provider.Host, query string) ([]Drama, error) {
	items, _, err := e.SearchPage(ctx, query, 1)
	return items, err
}

// SearchPage 是分页搜索：drpy 的 search 签名为 (wd, quick, pg)。
func (e *drpyFuncEngine) SearchPage(ctx context.Context, query string, page int) ([]Drama, bool, error) {
	runtime := e.runtime
	if !runtime.hasPhase("search") {
		return nil, false, errors.New("drpy 源未导出 search")
	}
	var list drpyList
	if err := runtime.callPhaseInto(ctx, "search", &list, query, false, page); err != nil {
		return nil, false, err
	}
	return drpyVodsToDramas(e.spec.ID, list.List), list.PageCount > page, nil
}

func (e *drpyFuncEngine) Detail(ctx context.Context, sourceID string) (Drama, []Chapter, error) {
	runtime := e.runtime
	if !runtime.hasPhase("detail") {
		return Drama{}, nil, errors.New("drpy 源未导出 detail")
	}
	var detail drpyDetail
	if err := runtime.callPhaseInto(ctx, "detail", &detail, sourceID); err != nil {
		return Drama{}, nil, err
	}
	if len(detail.List) == 0 {
		return Drama{}, nil, errors.New("drpy 源未返回详情")
	}
	vod := detail.List[0]
	intro := strings.TrimSpace(vod.VodContent)
	drama := Drama{
		ID: providerDramaID(e.spec.ID, sourceID), Source: e.spec.ID, SourceID: sourceID,
		Title: strings.TrimSpace(vod.VodName), Cover: vod.VodPic,
		Intro: intro, Desc: intro, ChannelName: duanjuSourceName(e.spec.ID),
	}
	chapters, err := drpyChapters(e.spec.ID, e.spec.Base, sourceID, vod)
	if err != nil {
		return Drama{}, nil, err
	}
	sortDuanjuChapters(chapters)
	drama.EpisodeCount = json.Number(strconv.Itoa(len(chapters)))
	return drama, chapters, nil
}

func (e *drpyFuncEngine) ResolveMedia(ctx context.Context, task Task) (provider.Media, error) {
	runtime := e.runtime
	if !runtime.hasPhase("play") {
		return provider.Media{}, errors.New("drpy 源未导出 play")
	}
	var play drpyPlay
	// flag 传空（MVP 单线路，源按 id 自行判断）；id 是详情阶段记录的播放链接。
	if err := runtime.callPhaseInto(ctx, "play", &play, "", task.Chapter.VideoURL, []string{}); err != nil {
		return provider.Media{}, err
	}
	address := strings.TrimSpace(play.URL)
	if address == "" {
		return provider.Media{}, errors.New("drpy 源未返回播放地址")
	}
	if !strings.HasPrefix(address, "http://") && !strings.HasPrefix(address, "https://") {
		address = duanjuAbsolute(e.spec.Base, address)
	}
	media := provider.Media{URL: address}
	if referer, ok := play.Header["Referer"]; ok && referer != "" {
		media.Referer = referer
	}
	return media, nil
}

// drpyChapters 解析播放串：$$$ 分线路、# 分集、标题$链接。MVP 与 XBPQ 一致：
// 本地 Chapter 暂无多线路字段，只保留「集数最多的那条线路」作为主线路。
func drpyChapters(source, base, sourceID string, vod drpyVod) ([]Chapter, error) {
	// 已切 Rust（portapi-drpy-source-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	vodJSON, err := json.Marshal(vod)
	if err != nil {
		return nil, err
	}
	out := rustDrpySource.PortDrpySourceChapters(source, base, sourceID, string(vodJSON))
	if strings.HasPrefix(out, "ERR:") {
		return nil, errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	var chapters []Chapter
	if err := json.Unmarshal([]byte(out), &chapters); err != nil {
		return nil, err
	}
	return chapters, nil
}

