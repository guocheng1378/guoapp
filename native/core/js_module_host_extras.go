package core

// 上游模块（guoapp-modules）用到的 host 原语补充实现。
// 这些原语在早期红果单模块里未出现，14 个官方模块全量接入时需要：
//   - preserveIntegers：JSON 解析前保护 >2^53 的整数（goja 数字精度）。
//   - prepareWebMedia：网页型取流地址 → 核心 providerMedia（含 m3u8 抓取）。
//   - fetchPlaylist：抓 m3u8 返回 {playlist,url}。
//   - saveState/loadState：模块级持久化（token/站点池）落盘（已随第 79 单元
//     收拢至 portapi_jsmodule.go）。
//   - preferredSite：宿主优选域名覆盖。
//   - log：调试日志（no-op 保留接口）。

import (
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/dop251/goja"
)

func jsMediaValue(vm *goja.Runtime, media providerMedia) goja.Value {
	return vm.ToValue(jsMediaMap(media))
}

// hostPrepareWebMedia：网页型模块取流统一出口。
func (runtime *jsModuleRuntime) hostPrepareWebMedia(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	media := jsProviderMediaFromValue(vm, call.Argument(0), 0)
	name := call.Argument(1).String()
	if name == "" {
		name = runtime.manifest.displayName()
	}
	prepared, err := runtime.downloader.prepareWebProviderMedia(runtime.parentContext(), media, name)
	if err != nil {
		panic(vm.NewGoError(err))
	}
	return jsMediaValue(vm, prepared)
}

// hostFetchPlaylist：抓 m3u8，返回 {playlist,url}（url 为跟随重定向后的最终地址）。
func (runtime *jsModuleRuntime) hostFetchPlaylist(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	argument := call.Argument(0)
	address, referer := "", ""
	var validation jsPlaylistValidation
	if obj, ok := argument.Export().(map[string]any); ok {
		address, _ = obj["url"].(string)
		referer, _ = obj["referer"].(string)
		// validate 是可选校验参数（P0 下沉）：不传时行为与旧版完全一致。
		if raw, ok := obj["validate"].(map[string]any); ok {
			validation = jsPlaylistValidationFromMap(raw)
		}
	} else {
		address = argument.String()
	}
	if address == "" {
		panic(vm.NewGoError(errors.New("fetchPlaylist 缺少 url")))
	}
	ctx := runtime.parentContext()
	if credsObj := argument.ToObject(vm).Get("credentials"); credsObj != nil && !goja.IsUndefined(credsObj) && !goja.IsNull(credsObj) {
		creds := jsProviderMediaFromValue(vm, vm.ToValue(map[string]any{"credentials": credsObj.Export()}), 0).credentials
		if creds != nil {
			ctx = providerMediaContext(ctx, creds)
		}
	}
	playlist, finalURL, err := runtime.downloader.fetchMediaPlaylist(ctx, address, referer)
	if err != nil {
		panic(vm.NewGoError(fmt.Errorf("获取播放列表失败: %w", err)))
	}
	// 可选校验：识别「看起来合法的推广/兜底播放列表」，让模块当本线路失败
	// 去换线，而不是照单全收播到推广视频。语义对齐 cloudfront 模块的
	// isPromoPlaylist（特征路径命中 + 段数下限，主清单豁免）。
	if issue := playlistValidationIssue(playlist, validation); issue != "" {
		panic(vm.NewGoError(fmt.Errorf("播放列表校验未通过: %s", issue)))
	}
	return vm.ToValue(map[string]any{"playlist": playlist, "url": finalURL})
}

// jsPlaylistValidation 是 fetchPlaylist 的可选校验参数（P0 下沉）。
// 零值表示不校验——老模块不传 validate，行为与历史版本逐字节一致。
type jsPlaylistValidation struct {
	// MinSegments 是 http 开头分段行数下限：段数落在 (0, MinSegments) 且不是
	// 主清单（#EXT-X-STREAM-INF）时判为推广/兜底。对齐 cloudfront 模块的
	// 阈值 5（a700ffd：防推广换资源路径绕过）。
	MinSegments int `json:"minSegments"`
	// PromoPatterns 是特征路径列表：播放列表含任一特征即判推广（如 bktadminup）。
	PromoPatterns []string `json:"promoPatterns"`
}

// jsPlaylistValidationFromMap 把 goja 导出的 validate 对象转成校验参数；
// 字段缺失或类型不符按零值处理，不让坏参数炸掉整个调用。
func jsPlaylistValidationFromMap(raw map[string]any) jsPlaylistValidation {
	validation := jsPlaylistValidation{}
	if min, ok := raw["minSegments"].(float64); ok && min > 0 {
		validation.MinSegments = int(min)
	}
	if patterns, ok := raw["promoPatterns"].([]any); ok {
		for _, pattern := range patterns {
			if text, ok := pattern.(string); ok && text != "" {
				validation.PromoPatterns = append(validation.PromoPatterns, text)
			}
		}
	}
	return validation
}

// playlistValidationIssue 校验播放列表是否疑似推广/兜底内容：返回空串表示
// 通过，非空串为失败原因（直接拼进模块可见的错误信息）。纯函数，便于表驱动
// 测试锁定语义；判定规则与 cloudfront 模块 isPromoPlaylist 保持同构：
//   - 特征路径命中即判推广（站点把推广分段落在 bktadminup 等管理路径）；
//   - 分段行数落在 (0, MinSegments) 且不是主清单时判推广（正片 70+ 段，
//     推广只有个位数段；#EXT-X-STREAM-INF 表示主清单，段数规则不适用）；
//   - 段数为 0 不判推广（无法判断形态，交给后续播放环节报错）。
func playlistValidationIssue(playlist string, validation jsPlaylistValidation) string {
	if playlist == "" {
		return ""
	}
	for _, pattern := range validation.PromoPatterns {
		if strings.Contains(playlist, pattern) {
			return fmt.Sprintf("命中推广特征 %q", pattern)
		}
	}
	if validation.MinSegments <= 0 || strings.Contains(playlist, "#EXT-X-STREAM-INF") {
		return ""
	}
	segments := 0
	for _, line := range strings.Split(playlist, "\n") {
		if strings.HasPrefix(strings.TrimSpace(line), "http") {
			segments++
		}
	}
	if segments > 0 && segments < validation.MinSegments {
		return fmt.Sprintf("分段数 %d 低于下限 %d，疑似推广/兜底内容", segments, validation.MinSegments)
	}
	return ""
}

// hostPreferredSite：宿主优选域名（运营热更覆盖），未配置返回空串让模块用内置基址。
func (runtime *jsModuleRuntime) hostPreferredSite() string {
	if runtime.host == nil {
		return ""
	}
	return strings.TrimSpace(runtime.host.BaseURL(runtime.manifest.ID))
}

// ---- P1 站点池：preferredSites + reportSite ----
//
// 模块层此前各自实现「逐个探活、缓存赢家、失败强制重探」，重复且没有健康
// 记忆。站点池把候选收集与健康排序下沉到宿主：模块拿 preferredSites() 的
// 顺序逐个探活，探测/使用结果用 reportSite(url, ok) 回喂，失败站点在冷却期
// 内沉到池尾，冷却过后回到原位重试。健康记忆只存进程内——跨启动的记忆由
// 模块按需 saveState 自持，宿主不代管。

// siteFailureCooldown 是失败站点的沉底冷却：冷却期内排到池尾，过了冷却回到
// 原位重试（站点可能已恢复）。
const siteFailureCooldown = 10 * time.Minute

// jsModuleSiteHealth 是单个候选站点的健康记忆。
type jsModuleSiteHealth struct {
	Fails    int       // 连续失败次数（成功即清零）
	LastFail time.Time // 最近一次失败时间
	LastOK   time.Time // 最近一次成功时间
}

// normalizeSiteCandidate 清洗候选站点：去空白与尾斜杠、缺协议补 https://、
// 只接受 http(s) 绝对地址；非法输入返回空串。纯函数，便于表驱动测试。
func normalizeSiteCandidate(raw string) string {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return ""
	}
	lower := strings.ToLower(trimmed)
	if !strings.HasPrefix(lower, "http://") && !strings.HasPrefix(lower, "https://") {
		// 首个路径分隔符前含冒号即视为带协议（如 javascript:alert(1)），
		// 非 http(s) 协议直接拒绝，避免误补成 https://javascript:alert(1)。
		head := trimmed
		if slash := strings.Index(trimmed, "/"); slash >= 0 {
			head = trimmed[:slash]
		}
		if strings.Contains(head, ":") {
			return ""
		}
		trimmed = "https://" + trimmed
	}
	return strings.TrimRight(trimmed, "/")
}

// orderSitesByHealth 按健康记忆排序候选池：近期失败（冷却期内）的站点沉底，
// 其余保持原顺序；沉底组内按失败次数升序、再按原顺序。纯函数，便于表驱动测试。
func orderSitesByHealth(candidates []string, health map[string]jsModuleSiteHealth, now time.Time, cooldown time.Duration) []string {
	healthy := make([]string, 0, len(candidates))
	failed := make([]string, 0, len(candidates))
	for _, site := range candidates {
		record, found := health[site]
		if found && record.Fails > 0 && now.Sub(record.LastFail) < cooldown {
			failed = append(failed, site)
			continue
		}
		healthy = append(healthy, site)
	}
	// 沉底组按失败次数升序（插入排序：候选池最多个位数，不必引 sort 稳定性）。
	for i := 1; i < len(failed); i++ {
		for j := i; j > 0; j-- {
			fi, fj := health[failed[j]].Fails, health[failed[j-1]].Fails
			if fi >= fj {
				break
			}
			failed[j], failed[j-1] = failed[j-1], failed[j]
		}
	}
	return append(healthy, failed...)
}

// sitePoolCandidates 收集模块的候选站点池：宿主覆盖优先，清单基址次之，
// 清单 hosts 兜底；全部清洗、去重、保序。纯函数，便于表驱动测试。
func sitePoolCandidates(override, manifestBase string, manifestHosts []string) []string {
	candidates := make([]string, 0, 1+len(manifestHosts))
	for _, raw := range append([]string{override, manifestBase}, manifestHosts...) {
		site := normalizeSiteCandidate(raw)
		if site == "" {
			continue
		}
		duplicated := false
		for _, existing := range candidates {
			if strings.EqualFold(existing, site) {
				duplicated = true
				break
			}
		}
		if !duplicated {
			candidates = append(candidates, site)
		}
	}
	return candidates
}

// hostPreferredSites 返回按健康记忆排序的候选站点池（P1）。候选来源：宿主
// 覆盖（preferredSite）→ 清单基址 → 清单 hosts。没有任何候选时返回空数组。
func (runtime *jsModuleRuntime) hostPreferredSites(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	override := ""
	if runtime.host != nil {
		override = strings.TrimSpace(runtime.host.BaseURL(runtime.manifest.ID))
	}
	candidates := sitePoolCandidates(override, runtime.manifest.baseURL(), runtime.manifest.Hosts)
	runtime.siteMu.Lock()
	ordered := orderSitesByHealth(candidates, runtime.siteHealth, time.Now(), siteFailureCooldown)
	runtime.siteMu.Unlock()
	return vm.ToValue(ordered)
}

// hostReportSite 回喂站点探测/使用结果：reportSite(url, ok)。成功清零失败
// 计数并记成功时间；失败累加计数并记失败时间。未知站点也照记——模块可能
// 探测清单外的发现域名。参数非法时静默忽略，不让坏参数炸掉模块。
func (runtime *jsModuleRuntime) hostReportSite(call goja.FunctionCall) goja.Value {
	site := normalizeSiteCandidate(call.Argument(0).String())
	if site == "" {
		return goja.Undefined()
	}
	ok := call.Argument(1).ToBoolean()
	runtime.siteMu.Lock()
	defer runtime.siteMu.Unlock()
	record := runtime.siteHealth[site]
	if ok {
		record.Fails = 0
		record.LastOK = time.Now()
	} else {
		record.Fails++
		record.LastFail = time.Now()
	}
	runtime.siteHealth[site] = record
	return goja.Undefined()
}

// hostLog：模块调试日志。生产静默，保留接口避免模块抛 "not a function"。
func (runtime *jsModuleRuntime) hostLog(call goja.FunctionCall) goja.Value {
	_ = call.Argument(0).String()
	return goja.Undefined()
}
