package core

import (
	rustCategories "rust-anything.local/portapi_categories_rs"
	"encoding/json"

	"context"
	"duanjuapp/native/provider"
	"errors"
	"regexp"
	"strings"

	// Rust 迁移切换（2026-11-24）：目录键纯函数改走 Rust 实现，
	// 行为以迁移期 18 万条对拍用例为准；Go 原实现随切换删除。
	rustcatalogkey "rust-anything.local/portapi_catalog_key_rs"
)

type nativeCategory = provider.CatalogCategory

// 黄果 AI 站点 2026-11 的 edge 接口按 slug 取分类，真网实测：
//
//	/api/home 的 cate_rec 只有「短剧」「漫剧」两类（数字 id 24/25）；
//	/api/videos/category/{slug} 仅 ai-duanju / ai-manju 稳定返回；
//	chigua 明确返回「分类不存在」，ai-huanlian / ai-mogai 常见 410。
//
// 名称与上游 a93d452 后的真值对齐（不带「成人」字样），也和 Dart
// categoryName() 归一化后的 chip 名一致，避免菜单名与卡片分类名错位。
var nativeAICategories = []nativeCategory{
	{ID: "ai-duanju", Name: "AI 短剧"},
	{ID: "ai-manju", Name: "AI 漫剧"},
	{ID: "ai-huanlian", Name: "AI 换脸"},
	{ID: "ai-mogai", Name: "AI 魔改"},
}

// normalizeNativeSort 归一化客户端排序枚举名（heat/views/date）。
// 仅白名单内的值参与缓存键与服务端请求，空串与其他值一律视为源站顺序。
// 已切 Rust（portapi-catalog-key-rs）：白名单归一化逻辑与迁移对拍版一致。
func normalizeNativeSort(sort string) string {
	return rustcatalogkey.PortNormalizeNativeSort(sort)
}

func nativeCatalogKey(source, category, sort string) string {
	// 已切 Rust（portapi-catalog-key-rs）：键拼装含 canonicalProviderSource
	// 归一化，与迁移对拍版一致；调用方语义不变。
	return rustcatalogkey.PortNativeCatalogKey(source, category, sort)
}

// huangdouModuleCategoryPattern 对齐黄豆 H5 模块 validCategory 的复合分类 id：
// f|{cat_id}|{order}|{source}。模块自己会再校验一遍，这里挡住注入与超长值。
var huangdouModuleCategoryPattern = regexp.MustCompile(`^f\|[0-9]{1,10}\|[a-z:._-]{0,32}\|[a-z0-9:._-]{0,32}$`)

func validNativeCategory(source, category string) bool {
	if category == "" {
		return true
	}
	// 黄豆由 JS 模块接管时分类 id 是 f|... 复合格式，通用规则会把 | 判非法。
	// 仅对该模块接管的源放行，且用同规格正则约束；模块未接管仍走下面的通用校验。
	if source == sourceHuangdou && moduleDeclaresCapability(source, "catalog") {
		return category == "@new" || category == "@hot" || huangdouModuleCategoryPattern.MatchString(category)
	}
	if len(category) > 128 || strings.ContainsAny(category, "|/\\\x00\r\n") {
		return false
	}
	switch source {
	case sourceCloudFront:
		return strings.TrimSpace(category) == category
	}
	if isDuanjuProviderSource(source) {
		return validDuanjuCategory(source, category)
	}
	return false
}

// providerModuleVersion 返回接管该站源的在线模块版本；非模块站源返回空串。
// 分类缓存按它失效：模块升级后版本变化，旧分类缓存不再命中，
// 新分类不会被旧缓存挡住（对齐上游 #169 的修复思路）。
func providerModuleVersion(source string) string {
	if p, ok := moduleCapabilityProvider(source).(*jsModuleProvider); ok && p != nil {
		return p.manifest.Version
	}
	return ""
}

// categoryVersionsCurrent 报告某站源缓存的分类是否仍对应当前模块版本。
// 调用方需持有 engine.mu（或确认无并发写）。
func (engine *nativeEngine) categoryVersionsCurrent(source, version string) bool {
	return engine.categoryVersions[source] == version
}

// rememberCategoryOptions 在引擎锁内写入分类缓存与对应模块版本并安排落盘。
func (engine *nativeEngine) rememberCategoryOptions(source string, version string, all []nativeCategory) {
	if engine.categoryOptions == nil {
		engine.categoryOptions = map[string][]nativeCategory{}
	}
	if engine.categoryVersions == nil {
		engine.categoryVersions = map[string]string{}
	}
	engine.categoryOptions[source] = all
	engine.categoryVersions[source] = version
	engine.writeCatalogDiskLocked()
}

func (engine *nativeEngine) nativeCategories(ctx context.Context, source string, force bool) ([]nativeCategory, error) {
	engine.ensureLoaded()
	source = canonicalProviderSource(source)
	all := []nativeCategory{{Name: "全部"}}
	// 模块版本在取锁前确定：模块升级后旧缓存自动失效。
	version := providerModuleVersion(source)
	switch source {
	case sourceHuangguoAI:
		return append(all, nativeAICategories...), nil
	case sourceHuangdou:
		// 黄豆由 JS 模块接管后走通用 duanju 分类路径拿站点真实分类
		// （最新/热门/黄豆原创/UP原创）；模块未接管时保持旧的静态「全部」。
		if !moduleDeclaresCapability(source, "catalog") {
			return all, nil
		}
	}
	engine.mu.Lock()
	cached := append([]nativeCategory{}, engine.categoryOptions[source]...)
	current := engine.categoryVersionsCurrent(source, version)
	engine.mu.Unlock()
	// 只缓存到「全部」也是有效结果（模块就只声明了一条「全部」），
	// 不必每次进分类页都重新问一遍模块。
	if len(cached) > 0 && current && !force {
		return cached, nil
	}
	d := engine.downloader
	var err error
	switch source {
	case sourceCloudFront:
		var tabs legacyTabList
		err = d.fetchAPI(ctx, "/api/app/playlet-tab/all", nil, &tabs)
		for _, tab := range tabs {
			if validNativeCategory(source, tab.ID) && tab.ID != "" && tab.Name != "" {
				all = append(all, nativeCategory{ID: tab.ID, Name: tab.Name})
			}
		}
	default:
		if isDuanjuProviderSource(source) {
			var categories []nativeCategory
			categories, err = d.fetchDuanjuCategories(ctx, source)
			if err == nil {
				// 模块返回的分类先过滤：很多 maccmsweb 模板模块的 categories()
				// 就是 [{id:"", name:"全部"}]，直接拼接会让菜单出现两个「全部」。
				all = append(all, filterDuanjuCategories(categories)...)
			}
			break
		}
		return nil, errors.New("请选择有效站源")
	}
	if err != nil {
		return nil, err
	}
	// 过滤后只剩预置「全部」也不是错误：空分类走全站列表本来就是可用状态，
	// 不该报「站源暂未返回内容分类」把站源显示成打不开。
	engine.mu.Lock()
	engine.rememberCategoryOptions(source, version, all)
	engine.mu.Unlock()
	return all, nil
}

// filterDuanjuCategories 去掉与预置「全部」重复、以及自身重复的分类项。
//
// 商店里 maccmsweb 模板模块的 categories() 常返回 [{id:"", name:"全部"}]，
// 直接拼接会让菜单出现两个「全部」；id 为空的条目点进去就是全站列表，
// 由预置项承担即可。其余按 id 去重，保留模块给出的顺序。
func filterDuanjuCategories(categories []nativeCategory) []nativeCategory {
	// 已切 Rust（portapi-categories-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	raw, err := json.Marshal(categories)
	if err != nil {
		return nil
	}
	out := rustCategories.PortFilterDuanjuCategories(string(raw))
	if strings.HasPrefix(out, "ERR:") {
		return nil
	}
	var result []nativeCategory
	if err := json.Unmarshal([]byte(out), &result); err != nil {
		return nil
	}
	return result
}

// hongguoCategories 在内置题材（全部 + hongguoAppGenres）基础上叠加站点真实
// 题材标签（tag:cate_*）。拉取失败时退回已缓存或纯内置分类，不影响首页加载。

var categoryAnchorPattern = regexp.MustCompile(`(?is)<a\b([^>]*)>(.*?)</a>`)
var categoryTextPattern = regexp.MustCompile(`(?s)<[^>]*>`)

