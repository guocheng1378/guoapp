package core

import (
	"errors"
	"context"
	"strings"
	"sync"

	"duanjuapp/native/provider"
)

// XBPQ 自定义源的规则存储与站源包装器。
//
// 自定义源条目带 rule 字段（XBPQ 爬虫规则 JSON）时，不再走 maccmsapi 模板家族，
// 而是注册 xbpqSource：目录/详情/搜索/播放全部按规则截取页面。规则本体随
// customSources 段由 Dart 每次启动全量下发，进程内保存即可；令牌刷新等写回
// 也只更新进程内副本（下次启动以 Dart 下发为准）。

var customXBPQRuleStore = struct {
	sync.RWMutex
	rules map[string]string // 站源 ID（canonical）-> 规则 JSON
}{rules: map[string]string{}}

// customXBPQRuleGet 读取站源携带的规则原文；无规则返回 ok=false。
func customXBPQRuleGet(id string) (string, bool) {
	customXBPQRuleStore.RLock()
	defer customXBPQRuleStore.RUnlock()
	raw, found := customXBPQRuleStore.rules[canonicalProviderSource(id)]
	return raw, found
}

// customXBPQRuleSet 更新站源规则（空串语义为清除）。
func customXBPQRuleSet(id, rule string) {
	id = canonicalProviderSource(id)
	customXBPQRuleStore.Lock()
	defer customXBPQRuleStore.Unlock()
	if strings.TrimSpace(rule) == "" {
		delete(customXBPQRuleStore.rules, id)
		return
	}
	customXBPQRuleStore.rules[id] = rule
}

// xbpqSource 把 XBPQ 规则源包装成 provider 契约（目录/详情/搜索/播放）。
// 方法经 host 断言拿回 *Downloader，复用引擎的抓取与解析链路。
type xbpqSource struct {
	spec provider.Spec
	rule string // XBPQ 规则 JSON 原文
}

var (
	_ provider.Cataloguer   = (*xbpqSource)(nil)
	_ provider.Detailer     = (*xbpqSource)(nil)
	_ provider.Searcher     = (*xbpqSource)(nil)
	_ provider.MediaResolver = (*xbpqSource)(nil)
)

func (s *xbpqSource) Spec() provider.Spec { return s.spec }

// parsedRule 解析规则；规则损坏时返回 false（理论上注册时已校验过）。
func (s *xbpqSource) parsedRule() (xbpqRule, bool) {
	return parseXBPQRule(s.rule)
}

// downloader 从 host 取回引擎实例；断言失败返回 nil（方法内再判空兜底）。
func xbpqSourceDownloader(host provider.Host) *Downloader {
	if h, ok := host.(downloaderHost); ok {
		return h.downloader
	}
	return nil
}

func (s *xbpqSource) Categories(ctx context.Context, host provider.Host) ([]provider.CatalogCategory, error) {
	rule, ok := s.parsedRule()
	if !ok {
		return nil, errors.New("规则解析失败")
	}
	d := xbpqSourceDownloader(host)
	if d == nil {
		return nil, errors.New("引擎不可用")
	}
	return d.xbpqCategories(rule), nil
}

func (s *xbpqSource) CatalogPage(ctx context.Context, host provider.Host, page int, category, query string) ([]Drama, bool, error) {
	rule, ok := s.parsedRule()
	if !ok {
		return nil, false, errors.New("规则解析失败")
	}
	d := xbpqSourceDownloader(host)
	if d == nil {
		return nil, false, errors.New("引擎不可用")
	}
	return d.xbpqCatalog(ctx, s.spec.ID, s.spec.Base, page, category, rule)
}

func (s *xbpqSource) Detail(ctx context.Context, host provider.Host, sourceID string) (Drama, []Chapter, error) {
	rule, ok := s.parsedRule()
	if !ok {
		return Drama{}, nil, errors.New("规则解析失败")
	}
	d := xbpqSourceDownloader(host)
	if d == nil {
		return Drama{}, nil, errors.New("引擎不可用")
	}
	return d.xbpqDetail(ctx, s.spec.ID, s.spec.Base, sourceID, rule)
}

func (s *xbpqSource) Search(ctx context.Context, host provider.Host, query string) ([]Drama, error) {
	rule, ok := s.parsedRule()
	if !ok {
		return nil, errors.New("规则解析失败")
	}
	d := xbpqSourceDownloader(host)
	if d == nil {
		return nil, errors.New("引擎不可用")
	}
	return d.xbpqSearch(ctx, s.spec.ID, s.spec.Base, query, rule)
}

func (s *xbpqSource) ResolveMedia(ctx context.Context, host provider.Host, task Task) (provider.Media, error) {
	rule, ok := s.parsedRule()
	if !ok {
		return provider.Media{}, errors.New("规则解析失败")
	}
	d := xbpqSourceDownloader(host)
	if d == nil {
		return provider.Media{}, errors.New("引擎不可用")
	}
	media, err := d.xbpqResolveMedia(ctx, task, rule, s.spec.Base, duanjuSourceName(s.spec.ID))
	if err != nil {
		return provider.Media{}, err
	}
	return xbpqMediaToProvider(media), nil
}

// xbpqMediaToProvider 把内部媒体结构转成 provider 契约的 Media（与
// providerMediaFromResolved 对称，Variants 递归转换）。
func xbpqMediaToProvider(media providerMedia) provider.Media {
	converted := provider.Media{
		URL: media.URL, Referer: media.Referer, Playlist: media.Playlist,
		HLSKey: media.HLSKey, CENCKey: media.CENCKey, Quality: media.Quality,
		Duration: media.Duration,
	}
	for _, variant := range media.Variants {
		converted.Variants = append(converted.Variants, xbpqMediaToProvider(variant))
	}
	return converted
}
