package core

import (
	rustSuggest "rust-anything.local/portapi_suggest_rs"

	"context"

	"errors"
	"strings"

)

func (engine *nativeEngine) suggestions(ctx context.Context, source, query string) ([]string, error) {
	if strings.TrimSpace(query) == "" {
		return []string{}, nil
	}
	// 模块站源：由模块提供搜索联想（模块没提供则回退内置实现）。
	if suggester, ok := moduleCapabilityProvider(source).(moduleSuggester); ok {
		items, err := suggester.ModuleSuggestions(ctx, engine.downloader.host(), query)
		if !errors.Is(err, errModuleCapabilityUnsupported) {
			return items, err
		}
	}
	return nil, nil
}

func nativeParseSuggestions(body []byte) ([]string, error){
	// 已切 Rust（portapi-suggest-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustSuggest.PortNativeParseSuggestions(body)
}
