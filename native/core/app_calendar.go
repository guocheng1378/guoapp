package core

import (
	"context"
	"encoding/json"
	"fmt"
)

// nativeHomeCalendar 输出站点追剧周表（App 内的「本周追剧」）：按天分组，
// 每天一组条目；站点没给星期标签时本地按日期推。
func (engine *nativeEngine) nativeHomeCalendar(ctx context.Context, input nativeInput) (map[string]any, error) {
	source := canonicalProviderSource(input.Source)
	// 长期缓存命中：TTL 内不跑模块脚本（周表一天最多变一次，进页就
	// 联网没有必要；刷新按钮走 force 绕过）。
	if !input.Force {
		if raw, ok := engine.cachedCalendar(source); ok {
			var result map[string]any
			if json.Unmarshal(raw, &result) == nil && len(result) > 0 {
				return result, nil
			}
		}
	}
	// 模块接管时优先用模块组装好的周表，失败回落 Go。
	if home, ok := moduleCapabilityProvider(source).(moduleHomeProvider); ok {
		raw, err := home.ModuleHomeCalendar(ctx, engine.downloader.host(), input.Force)
		if err == nil && len(raw) > 0 {
			var result map[string]any
			if json.Unmarshal(raw, &result) == nil && len(result) > 0 {
				engine.saveCalendarCache(source, raw)
				return result, nil
			}
		}
		// 模块这趟失败（网络抖动/站点限流）：回退未过保的旧表，
		// 比整条「本周追剧」消失强。
		if stale, ok := engine.staleCalendar(source); ok {
			var result map[string]any
			if json.Unmarshal(stale, &result) == nil && len(result) > 0 {
				return result, nil
			}
		}
	}
	// 动皮地内置周表实现已删（改由在线 JS 模块提供，模块未装时该源不可用）。
	return nil, fmt.Errorf("该站源暂不支持本周追剧")
}
