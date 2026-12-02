package core

import (
	rustXbpq "rust-anything.local/portapi_xbpq_rs"

	"context"
	"encoding/json"
	"strings"
	"sync"
	"time"
)

// XBPQ 令牌自动续期。
//
// 规则字段（都可省略，省略即不启用）：
//
//	刷新地址     换取新令牌的接口。可写绝对地址，也可写相对路径（/api/auth/refresh）
//	刷新令牌     refresh token 本体
//	令牌路径     从刷新响应里取新 access token 的 JSON 路径，默认 data.token
//	刷新令牌路径  从刷新响应里取新 refresh token 的路径，默认 data.refreshToken
//
// 触发时机：播放直链解析失败时，用 refresh token 换一套新令牌，改写「头部集合」里的
// Authorization 后重试一次。成功后新令牌会写回源存储，下次启动仍然有效。
//
// 注意：refresh token 本身也可能过期，且多数站点刷新后会轮换它。这里把轮换结果落盘，
// 因此不会因为反复使用旧值而失效；但绝对有效期到了仍需要用户重新登录。

const (
	// xbpqTokenCacheTTL 同一 endpoint 的刷新结果复用窗口，避免连续播放多集时
	// 并发刷新互相顶掉（refresh token 轮换后旧值立即作废）。
	xbpqTokenCacheTTL = 10 * time.Minute
	// xbpqDefaultAccessPath / xbpqDefaultRefreshPath 与常见站点（如青空次元）对齐。
	xbpqDefaultAccessPath  = "data.token"
	xbpqDefaultRefreshPath = "data.refreshToken"
)

type xbpqTokenEntry struct {
	access  string
	refresh string
	at      time.Time
}

var (
	xbpqTokenMu    sync.Mutex
	xbpqTokenCache = map[string]xbpqTokenEntry{}
)

// tokenRefreshEndpoint 刷新接口地址；未配置或非法时返回空。
func (r xbpqRule) tokenRefreshEndpoint(base string) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqTokenRefreshEndpoint(xbpqRuleBridgeJSON(r.fields), base)
}

// tokenRefreshValue 规则里配置的 refresh token。
func (r xbpqRule) tokenRefreshValue() string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqTokenRefreshValue(xbpqRuleBridgeJSON(r.fields))
}

func (r xbpqRule) tokenAccessPath() string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqTokenAccessPath(xbpqRuleBridgeJSON(r.fields))
}

func (r xbpqRule) tokenRefreshPath() string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqTokenRefreshPath(xbpqRuleBridgeJSON(r.fields))
}

// xbpqFormatHeaderSet 将头部表还原成 `名$值#名$值` 规则写法（与解析侧对称）。
func xbpqFormatHeaderSet(headers map[string]string) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	encoded, err := json.Marshal(headers)
	if err != nil {
		return ""
	}
	return rustXbpq.PortXbpqFormatHeaderSet(string(encoded))
}

// xbpqHeaderSetWithToken 把头部集合里的 Authorization 换成新令牌，其余头保持不动。
func xbpqHeaderSetWithToken(raw, access string) string {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustXbpq.PortXbpqHeaderSetWithToken(raw, access)
}

// xbpqRuleWithToken 返回替换了新令牌的规则副本（不改原规则）。
func xbpqRuleWithToken(rule xbpqRule, access, refresh string) xbpqRule {
	// 已切 Rust（portapi-xbpq-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustXbpq.PortXbpqRuleWithToken(xbpqRuleBridgeJSON(rule.fields), access, refresh)
	fields, ok := portXbpqFields(out)
	if !ok {
		return rule
	}
	return xbpqRule{fields: fields, order: rule.order}
}

// headerSetRaw 规则里「头部集合」字段的原始写法。
func (r xbpqRule) headerSetRaw() string {
	return r.field("头部集合", "头部集合")
}

// xbpqRefreshAccessToken 用 refresh token 换一套新令牌。
// 返回的新规则已带上新 Authorization；未配置或刷新失败时返回 (rule, false)。
func (d *Downloader) xbpqRefreshAccessToken(ctx context.Context, source string, rule xbpqRule, base string) (xbpqRule, bool) {
	refresh := rule.tokenRefreshValue()
	endpoint := rule.tokenRefreshEndpoint(base)
	if refresh == "" || endpoint == "" {
		return rule, false
	}

	cacheKey := endpoint + "|" + canonicalProviderSource(source)

	// 整段串行化：refresh token 会轮换，并发刷新必然有一方用旧值失败。
	xbpqTokenMu.Lock()
	defer xbpqTokenMu.Unlock()

	// 命中窗口内直接复用，不再比对传入的 refresh token：刷新会轮换它，
	// 而同一批连续播放请求手里攥着的仍是旧规则，比对必然落空、再用旧值重刷必然失败。
	if entry, found := xbpqTokenCache[cacheKey]; found && time.Since(entry.at) < xbpqTokenCacheTTL {
		return xbpqRuleWithToken(rule, entry.access, entry.refresh), true
	}

	headers := map[string]string{
		"Authorization": "Bearer " + refresh,
		"Accept":        "application/json",
	}
	// `;post` 复用现有抓取通道；body 为空，令牌走 Authorization 头。
	body, err := d.xbpqFetchWithHeaders(ctx, endpoint+";post", firstNonEmpty(base, rule.homeURL())+"/", rule.userAgent(), headers)
	if err != nil {
		return rule, false
	}

	access := strings.TrimSpace(xbpqJSONStringValue(body, rule.tokenAccessPath()))
	if access == "" || access == refresh {
		// 取不到新令牌：多半是 refresh token 已失效，或响应结构与默认路径不符。
		return rule, false
	}
	nextRefresh := strings.TrimSpace(xbpqJSONStringValue(body, rule.tokenRefreshPath()))
	if nextRefresh == "" {
		nextRefresh = refresh
	}

	xbpqTokenCache[cacheKey] = xbpqTokenEntry{access: access, refresh: nextRefresh, at: time.Now()}
	xbpqPersistRuleTokens(source, access, nextRefresh)
	return xbpqRuleWithToken(rule, access, nextRefresh), true
}

// xbpqPersistRuleTokens 把新令牌写回进程内规则存储，避免本次会话内又用旧值。
// 规则本体以 Dart 每次启动下发的为准，这里只更新进程内副本。
func xbpqPersistRuleTokens(source, access, refresh string) {
	raw, found := customXBPQRuleGet(source)
	if !found || strings.TrimSpace(raw) == "" {
		return
	}
	var doc map[string]any
	if json.Unmarshal([]byte(raw), &doc) != nil {
		return
	}
	headerRaw := ""
	if value, exists := doc["头部集合"]; exists {
		headerRaw, _ = value.(string)
	}
	doc["头部集合"] = xbpqHeaderSetWithToken(headerRaw, access)
	doc["刷新令牌"] = refresh
	body, err := json.Marshal(doc)
	if err != nil || len(body) > customSourceMaxBytes {
		return
	}
	customXBPQRuleSet(source, string(body))
}
