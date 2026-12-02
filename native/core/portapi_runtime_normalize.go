package core

import (
	rustRuntimeHosts "rust-anything.local/portapi_runtime_hosts_rs"
	rustRuntimeNormalize "rust-anything.local/portapi_runtime_normalize_rs"
	rustRuntime "rust-anything.local/portapi_runtime_rs"

	"duanjuapp/native/provider"
	"encoding/json"

	"strconv"
	"strings"
)

// 迁移导出包装（运行时归一化集群）：app_runtime.go 的 nativeText/
// nativeNormalize/flexDurationSeconds/nativeDramaCategory/
// sanitizeSourceMirrorList/validSourceBaseURL，外加 provider_sort_details.go
// 的 providerReleaseDate（归一化依赖，一并导出便于覆盖）。
// 不迁：applySourceConfig（全局 setter 副作用，纯校验已由本单元各导出覆盖）、
// nativeMoveLegacyCache 等文件系统操作；sanitizeProviderHosts 已随第 50
// 单元 portapi-runtime-hosts-rs 迁移（函数本体随本文件入库，供其包装调用）。
//
// 桥接口径：
//   - 布尔导出输出 "true"/"false"。
//   - any 入参以 JSON 文本传入，按 Go json.Unmarshal 语义解码（数字一律
//     float64，无 json.Number 分支）；解码失败按零值 nil 处理。
//   - Drama 入参解码错误以 "ERR:"+msg 普通返回（触发 Drama.UnmarshalJSON
//     的 actors 兼容逻辑，与真实调用点一致）。
//   - PortFlexDurationSeconds 输出 strconv.FormatFloat('g',-1,64) 文本。
//   - PortNativeNormalize 成功输出 nativeDrama 的 json.Marshal 结果
//     （字段声明序 + omitempty）。
//   - sanitize 两个导出失败输出 {"ok":false,...}，成功带结果。

// PortSanitizeText 包装 provider.SanitizeText。
func PortSanitizeText(s string) string { return provider.SanitizeText(s) }

// PortNativeText 包装 nativeText（any 入参走 JSON 解码）。
func PortNativeText(value string) string {
	var v any
	_ = json.Unmarshal([]byte(value), &v)
	return nativeText(v)
}

// PortFlexDurationSeconds 包装 flexDurationSeconds。
func PortFlexDurationSeconds(value string) string {
	var v any
	_ = json.Unmarshal([]byte(value), &v)
	return strconv.FormatFloat(flexDurationSeconds(v), 'g', -1, 64)
}

// PortNativeDramaCategory 包装 nativeDramaCategory（分类字段归一）。
// 解码错误以 "ERR:"+msg 普通返回。
func PortNativeDramaCategory(dramaJSON string) string {
	var drama Drama
	if err := json.Unmarshal([]byte(dramaJSON), &drama); err != nil {
		return "ERR:" + err.Error()
	}
	return nativeDramaCategory(drama)
}

// PortProviderReleaseDate 包装 providerReleaseDate。
func PortProviderReleaseDate(value string) string { return providerReleaseDate(value) }

// PortNativeNormalize 包装 nativeNormalize（Drama JSON → nativeDrama JSON）。
// 与真实调用点一致：普通 Unmarshal 解码 Drama（触发 Drama.UnmarshalJSON 的
// actors 兼容逻辑）；解码错误以 "ERR:"+msg 普通返回（非 Rust error）。
// 出参为 nativeDrama 的 json.Marshal 结果（字段声明序 + omitempty）。
func PortNativeNormalize(dramaJSON string) string {
	var drama Drama
	if err := json.Unmarshal([]byte(dramaJSON), &drama); err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(nativeNormalize(drama))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortValidSourceBaseURL 包装 validSourceBaseURL。
func PortValidSourceBaseURL(text string) string {
	if validSourceBaseURL(text) {
		return "true"
	}
	return "false"
}

// mirrorListOut 是 PortSanitizeSourceMirrorList 的输出信封。
type mirrorListOut struct {
	OK   bool     `json:"ok"`
	List []string `json:"list"`
}

// PortSanitizeSourceMirrorList 包装 sanitizeSourceMirrorList。
func PortSanitizeSourceMirrorList(list string) string {
	var raw []any
	_ = json.Unmarshal([]byte(list), &raw)
	if mirrors, ok := sanitizeSourceMirrorList(raw); ok {
		body, _ := json.Marshal(mirrorListOut{OK: true, List: mirrors})
		return string(body)
	}
	return "{\"ok\":false,\"list\":null}"
}

func nativeText(value any) string {
	return provider.NativeText(value)
}

func nativeNormalize(drama Drama) nativeDrama {
	cover := ""
	for _, value := range []any{drama.Cover, drama.CoverURL, drama.CoverURLSnake, drama.Image, drama.ImageURL, drama.ImageURLSnake, drama.Img, drama.Pic, drama.Picture, drama.Poster, drama.Thumb, drama.Thumbnail} {
		candidate := nativeText(value)
		if strings.HasPrefix(candidate, "//") {
			candidate = "https:" + candidate
		}
		if isProviderHTTPMediaURL(candidate) {
			cover = candidate
			break
		}
	}
	episodes := 0
	// 正规集数字段（totalEpisode/episodeCount/episodes）直接信任；上限防脏大值溢出。
	for _, value := range []any{drama.TotalEpisode, drama.TotalEpisodeSnake, drama.EpisodeCount, drama.EpisodeCountSnake, drama.Episodes} {
		if count, _ := strconv.Atoi(nativeText(value)); count > episodes && count <= 100000 {
			episodes = count
		}
	}
	// ChapterCount/Total 在部分站点是分页总数/播放量/合集数（legacy 行数据透传），
	// 只能当弱证据：正规字段全空时兜底且上限 999，脏大值直接丢弃，
	// 否则榜单会显示「更新至数万集」。
	if episodes == 0 {
		for _, value := range []any{drama.ChapterCount, drama.ChapterCountSnake, drama.Total} {
			if count, _ := strconv.Atoi(nativeText(value)); count > episodes && count <= 999 {
				episodes = count
			}
		}
	}
	source, sourceID, ok := splitProviderDramaID(drama.ID)
	if !ok && drama.Source != "" {
		// 榜单专用源（豆瓣）不注册 provider，条目 ID 反解必然失败；
		// 此类条目构造时已显式带 Source/SourceID，直接采信。
		source, sourceID = drama.Source, drama.SourceID
		if sourceID == "" {
			sourceID = strings.TrimPrefix(drama.ID, source+":")
		}
	}
	// 简介/标题/演员/标签等文本在各源 JSON/HTML 里偶带 HTML 片段或实体
	// （&nbsp; 等），统一在此一处清洗，避免播放器里出现「&nbsp;, &nbsp;」乱码
	// （真机实拍多源复现，含黄果类）。app_runtime 是唯一出 FFI 的转换点，
	// 覆盖全部源，不必逐个 provider 改。
	description := provider.SanitizeText(firstNonEmpty(drama.Desc, drama.Intro))
	title := provider.SanitizeText(drama.DisplayTitle())
	tags := make([]string, len(drama.Tags))
	for i, t := range drama.Tags {
		tags[i] = provider.SanitizeText(t)
	}
	actors := make([]string, len(drama.Actors))
	for i, a := range drama.Actors {
		actors[i] = provider.SanitizeText(a)
	}
	return nativeDrama{MetadataSchema: nativeDramaMetadataSchema, ID: drama.ID, Source: source, SourceID: sourceID, Title: title,
		Description: description, Cover: cover, Episodes: episodes,
		Category: provider.SanitizeText(nativeDramaCategory(drama)), VIP: drama.VIP,
		Heat: drama.Heat, Views: drama.Views, OnlineDate: providerReleaseDate(drama.OnlineDate),
		Area: drama.Area, Year: drama.Year, Score: drama.Score,
		Duration: flexDurationSeconds(drama.Duration),
		Tags:     tags, Actors: actors, ReleaseStatus: provider.SanitizeText(drama.ReleaseStatus),
		ContentKind: drama.ContentKind}
}

// flexDurationSeconds 把 provider 层的时长松散值统一为秒（单集时长）：
// 数字=秒；字符串支持 "1:05:30"/"45:12" 冒号分级与纯数字秒；无效返回 0，
// Dart 侧短剧/长剧判定对 0 走兜底规则。
func flexDurationSeconds(value any) float64 {
	switch typed := value.(type) {
	case float64:
		return typed
	case float32:
		return float64(typed)
	case int:
		return float64(typed)
	case int64:
		return float64(typed)
	case json.Number:
		if n, err := typed.Float64(); err == nil {
			return n
		}
	case string:
		text := strings.TrimSpace(typed)
		if text == "" {
			return 0
		}
		if n, err := strconv.ParseFloat(text, 64); err == nil {
			return n
		}
		parts := strings.Split(text, ":")
		if len(parts) < 2 || len(parts) > 3 {
			return 0
		}
		total := 0.0
		for _, part := range parts {
			n, err := strconv.ParseFloat(strings.TrimSpace(part), 64)
			if err != nil || n < 0 {
				return 0
			}
			total = total*60 + n
		}
		return total
	}
	return 0
}

func nativeDramaCategory(drama Drama) string {
	// 已切 Rust（portapi-runtime-normalize-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	raw, err := json.Marshal(drama)
	if err != nil {
		return ""
	}
	return rustRuntimeNormalize.PortNativeDramaCategory(string(raw))
}

// sanitizeSourceMirrorList 校验镜像列表：字符串、http/https 根地址、去重、上限 8；
// 任一项非法即整体失败（调用方整段丢弃），重复项仅去重不拒绝。
func sanitizeSourceMirrorList(list []any) ([]string, bool) {
	// 已切 Rust（portapi-runtime-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	raw, err := json.Marshal(list)
	if err != nil {
		return nil, false
	}
	out, ok := rustRuntime.PortSanitizeSourceMirrorList(string(raw))
	if !ok {
		return nil, false
	}
	var mirrors []string
	if err := json.Unmarshal([]byte(out), &mirrors); err != nil {
		return nil, false
	}
	return mirrors, true
}

// sanitizeProviderHosts 校验远程下发的通用源站域名覆盖表（providerHosts 键）：
// 键必须是核心已知的规范站源——douban 等榜单专用源未注册 provider，无法消费；
// 剧果的站点域已由 providerBaseURL 消费（其 API 域另走 sourceConfig.huangjuAPIBaseURL）；
// 野果有自发现且被媒体候选链排除，覆盖只会是死配置，仍拒收；值必须是合法根地址，
// 自动去空白与尾斜杠。任一条目非法即整体失败（调用方整段丢弃）；
// 空表合法，语义为清空覆盖回落内置域名。
func sanitizeProviderHosts(table map[string]any) (map[string]string, bool) {
	// 已切 Rust（portapi-runtime-hosts-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	raw, err := json.Marshal(table)
	if err != nil {
		return nil, false
	}
	out, ok := rustRuntimeHosts.PortSanitizeProviderHosts(string(raw))
	if !ok {
		return nil, false
	}
	var hosts map[string]string
	if err := json.Unmarshal([]byte(out), &hosts); err != nil {
		return nil, false
	}
	return hosts, true
}

// validSourceBaseURL 校验远程下发的源站根地址：http/https scheme + 非空 host。
func validSourceBaseURL(text string) bool{
	// 已切 Rust（portapi-runtime-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustRuntime.PortValidSourceBaseURL(text)
}
