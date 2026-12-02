package core

import (
	rustConfigSource "rust-anything.local/portapi_config_source_rs"

	"context"
	"encoding/json"
	"fmt"
)

// 远端主页板块：App 不再内置首页板块清单，整份结构与顺序都来自站点
// /v1/feed/home（见 provider_dongpiandi_home.go 的真值注释）。

// nativeHomeSection 是给 UI 的一个首页区块：标题/副标题/顺序来自站点，
// items 是该区块的预览卡片（站点每块给 12 条）。
type nativeHomeSection struct {
	ID       string `json:"id"`
	Title    string `json:"title"`
	Subtitle string `json:"subtitle"`
	Type     string `json:"type"`
	Role     string `json:"role"`
	Priority int    `json:"priority"`
	Count    int    `json:"count"`
	// MoreLabel 是站点的「查看更多 / 查看完整榜单」文案；hasMore 表示该
	// 区块确实给了 browse 请求描述，可以点进去看完整榜单。
	MoreLabel string        `json:"moreLabel,omitempty"`
	HasMore   bool          `json:"hasMore"`
	Items     []nativeDrama `json:"items"`
	ExpiresAt int64         `json:"expiresAt,omitempty"`
}

func (engine *nativeEngine) nativeHomeFeed(ctx context.Context, input nativeInput) (any, error) {
	if canonicalProviderSource(input.Source) != sourceDongpiandi {
		return nil, fmt.Errorf("当前站源不支持主页板块")
	}
	// 模块接管时优先用模块组装好的首页板块（已含真实字段与剧卡），失败回落 Go。
	if home, ok := moduleCapabilityProvider(canonicalProviderSource(input.Source)).(moduleHomeProvider); ok {
		if raw, err := home.ModuleHomeFeed(ctx, engine.downloader.host(), input.Force); err == nil && len(raw) > 0 {
			var result map[string]any
			if json.Unmarshal(raw, &result) == nil && len(result) > 0 {
				return result, nil
			}
		}
	}
	// 动皮地内置首页实现已删（改由在线 JS 模块提供，模块未装时该源不可用）。
	return nil, fmt.Errorf("该站源暂不支持主页板块")
}

// nativeHomeSection 拉某个板块的完整榜单（点击「查看更多」），
// input.Category 是板块 id，input.Page 从 1 开始。
func (engine *nativeEngine) nativeHomeSection(ctx context.Context, input nativeInput) (any, error) {
	if canonicalProviderSource(input.Source) != sourceDongpiandi {
		return nil, fmt.Errorf("当前站源不支持主页板块")
	}
	page := max(1, input.Page)
	if home, ok := moduleCapabilityProvider(canonicalProviderSource(input.Source)).(moduleHomeProvider); ok {
		if raw, err := home.ModuleHomeSection(ctx, engine.downloader.host(), input.Category, page); err == nil && len(raw) > 0 {
			var result map[string]any
			if json.Unmarshal(raw, &result) == nil && len(result) > 0 {
				return result, nil
			}
		}
	}
	// 动皮地内置板块实现已删（改由在线 JS 模块提供，模块未装时该源不可用）。
	return nil, fmt.Errorf("该站源暂不支持主页板块")
}

// dongpiandiHomeExpiryUnix 原按缓存到期时间返回过期戳；缓存已随内置实现删除，
// 恒返回 0（无过期语义）。包装文件 PortDongpiandiHomeExpiryUnix 保留兼容。
func dongpiandiHomeExpiryUnix() int64{
	// 已切 Rust（portapi-config-source-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustConfigSource.PortDongpiandiHomeExpiryUnix()
}
