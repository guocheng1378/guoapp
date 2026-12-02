package maccmsapi

import (
	rustMaccmsapi "rust-anything.local/portapi_maccmsapi_rs"

	"context"
	"encoding/json"
	"errors"
	"fmt"

	"net/url"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode"
	"unicode/utf8"

	"duanjuapp/native/provider"
)

const (
	sourceSep  = "$$$"
	episodeSep = "$"
	playSep    = "#"
)

type vod struct {
	VodID       any             `json:"vod_id"`
	VodName     string          `json:"vod_name"`
	TypeID      any             `json:"type_id"`
	TypeName    string          `json:"type_name"`
	VodPic      string          `json:"vod_pic"`
	VodContent  string          `json:"vod_content"`
	VodRemarks  string          `json:"vod_remarks"`
	VodActor    string          `json:"vod_actor"`
	VodTime     json.RawMessage `json:"vod_time"`
	VodArea     any             `json:"vod_area"`
	VodYear     any             `json:"vod_year"`
	VodScore    any             `json:"vod_score"`
	VodDuration json.RawMessage `json:"vod_duration"`
	VodPlayFrom string          `json:"vod_play_from"`
	VodPlayURL  string          `json:"vod_play_url"`
}

type flexInt int

func (f *flexInt) UnmarshalJSON(data []byte) error {
	var value any
	if err := json.Unmarshal(data, &value); err != nil {
		return err
	}
	switch n := value.(type) {
	case float64:
		*f = flexInt(int(n))
	case int:
		*f = flexInt(n)
	case string:
		var i int
		if _, err := fmt.Sscanf(n, "%d", &i); err == nil {
			*f = flexInt(i)
		}
	case json.Number:
		if i, err := n.Int64(); err == nil {
			*f = flexInt(int(i))
		}
	}
	return nil
}

type response struct {
	// maccms 系站点常把 code 写成字符串 "1"，强类型会让整页解析失败。
	Code      flexInt `json:"code"`
	Msg       string  `json:"msg"`
	Page      flexInt `json:"page"`
	PageCount flexInt `json:"pagecount"`
	Total     flexInt `json:"total"`
	List      []vod   `json:"list"`
}

type Source struct {
	spec    provider.Spec
	typeID  string
	catalog func(base, typeID string, page int) string

	hitMu sync.Mutex
	hit   baseHit
}

func New(spec provider.Spec, typeID string) *Source {
	return &Source{spec: spec, typeID: typeID}
}

func (s *Source) Spec() provider.Spec { return s.spec }

func (s *Source) baseURL(host provider.Host) string {
	if host == nil {
		return s.spec.Base
	}
	if base := host.BaseURL(s.spec.ID); base != "" {
		return base
	}
	return s.spec.Base
}

// bases 返回请求 base 候选：运行时覆盖值优先，内置 spec.Base 兜底。
// 源站换域名时运营可先下发新域；新域半死或未生效时仍能回退内置域，
// 不至于让整个源直接不可用（单 base 语义下覆盖即等于砍掉原域）。
func (s *Source) bases(host provider.Host) []string {
	primary := strings.TrimRight(s.baseURL(host), "/")
	builtin := strings.TrimRight(s.spec.Base, "/")
	switch {
	case primary == "":
		return []string{builtin}
	case builtin == "" || strings.EqualFold(primary, builtin):
		return []string{primary}
	}
	return []string{primary, builtin}
}

// baseHitTTL 是命中域复用的有效期。过期后重新按「覆盖域优先」试一次，
// 避免覆盖域修好之后仍被永久降级到内置域。
const baseHitTTL = 10 * time.Minute

// baseHit 记录最近一次成功的请求域，用于跨调用复用。
// primary 是记录当时的覆盖值：远程换了域名就作废，不能让旧判断压过新配置。
type baseHit struct {
	base    string
	primary string
	at      time.Time
}

// orderedBases 返回本次请求的 base 顺序。最近命中的域排最前，
// 使分页/详情/搜索这些逐次调用的请求不必每轮都重试一次死域；
// 命中域失败后仍会继续试其余候选，成功后由 rememberHit 改写。
func (s *Source) orderedBases(host provider.Host) []string {
	candidates := s.bases(host)
	primary := strings.TrimRight(s.baseURL(host), "/")
	s.hitMu.Lock()
	hit := s.hit
	s.hitMu.Unlock()
	if hit.base == "" || hit.primary != primary || time.Since(hit.at) > baseHitTTL {
		return candidates
	}
	ordered := make([]string, 0, len(candidates)+1)
	ordered = append(ordered, hit.base)
	for _, base := range candidates {
		if base != hit.base {
			ordered = append(ordered, base)
		}
	}
	return ordered
}

func (s *Source) rememberHit(host provider.Host, base string) {
	if base == "" {
		return
	}
	s.hitMu.Lock()
	s.hit = baseHit{base: base, primary: strings.TrimRight(s.baseURL(host), "/"), at: time.Now()}
	s.hitMu.Unlock()
}

// text 按 base 候选顺序发请求，任一成功即返回（同时返回命中的 base）。
// locked 非空时只用该 base：分页等多步请求复用首次命中的域，避免每页重复试错。
// 返回的 base 必须用于 Referer/章节地址，保证与实际请求域一致。
func (s *Source) text(ctx context.Context, host provider.Host, locked string, build func(base string) provider.Request) (string, string, error) {
	if host == nil {
		return "", "", errors.New("maccms-api 源未配置")
	}
	bases := s.orderedBases(host)
	if locked != "" {
		bases = []string{locked}
	}
	var lastErr error
	for _, base := range bases {
		if base == "" {
			continue
		}
		if err := ctx.Err(); err != nil {
			return "", "", err
		}
		request := build(base)
		if len(s.spec.Headers) > 0 {
			request.Headers = s.spec.Headers
		}
		raw, err := host.Text(ctx, request)
		if err == nil {
			s.rememberHit(host, base)
			return raw, base, nil
		}
		lastErr = err
	}
	if lastErr == nil {
		lastErr = errors.New("maccms-api 源未配置")
	}
	return "", "", lastErr
}

func (s *Source) Categories(ctx context.Context, host provider.Host) ([]provider.CatalogCategory, error) {
	if s.baseURL(host) == "" {
		return nil, errors.New("maccms-api 源未配置")
	}
	seen := map[string]string{}
	base := ""
	for page := 1; page <= 2; page++ {
		raw, used, err := s.text(ctx, host, base, func(candidate string) provider.Request {
			return provider.Request{
				Source:  s.spec.ID,
				Address: catalogURL(candidate, "", page),
				Referer: candidate + "/",
			}
		})
		if err != nil {
			break
		}
		base = used
		var decoded response
		if json.Unmarshal([]byte(raw), &decoded) != nil {
			break
		}
		for _, item := range decoded.List {
			if id := vodIDString(item.TypeID); id != "" {
				if _, dup := seen[id]; !dup {
					seen[id] = strings.TrimSpace(item.TypeName)
				}
			}
		}
		if page >= int(decoded.PageCount) {
			break
		}
	}
	out := make([]provider.CatalogCategory, 0, len(seen)+1)
	out = append(out, provider.CatalogCategory{ID: "", Name: "全部"})
	typeOrder := map[string]int{}
	for i, key := range []string{
		"12", "13", "14", "15", "16", "21", "22", "24",
		"25", "26", "27", "28", "29", "30",
		"5", "6", "7", "8", "9", "10", "11", "20",
	} {
		typeOrder[key] = i
	}
	keys := make([]string, 0, len(seen))
	for k := range seen {
		keys = append(keys, k)
	}
	sort.Slice(keys, func(i, j int) bool {
		ai, oki := typeOrder[keys[i]]
		aj, okj := typeOrder[keys[j]]
		if oki && okj {
			return ai < aj
		}
		if oki {
			return true
		}
		if okj {
			return false
		}
		return strings.Compare(seen[keys[i]], seen[keys[j]]) < 0
	})
	for _, k := range keys {
		out = append(out, provider.CatalogCategory{ID: k, Name: seen[k]})
	}
	return out, nil
}

func (s *Source) CatalogPage(ctx context.Context, host provider.Host, page int, category, query string) ([]provider.Drama, bool, error) {
	if s.baseURL(host) == "" {
		return nil, false, errors.New("maccms-api 源未配置")
	}
	keyword := strings.TrimSpace(category)
	raw, used, err := s.text(ctx, host, "", func(base string) provider.Request {
		return provider.Request{
			Source:  s.spec.ID,
			Address: catalogURL(base, keyword, page),
			Referer: base + "/",
		}
	})
	if err != nil {
		return nil, false, err
	}
	var decoded response
	if err := json.Unmarshal([]byte(raw), &decoded); err != nil {
		return nil, false, fmt.Errorf("maccms-api 解析失败: %w", err)
	}
	if int(decoded.Code) != 1 && len(decoded.List) == 0 {
		return nil, false, errors.New("maccms-api 无数据")
	}
	// 站点 2026-11 起陆续把 vod_pic 从 ac=list 精简掉（仅 ac=detail 保留）：
	// 列表能出数据但封面全空，用户看到整页灰图。整页都无封面时转投
	// detail 端点重取同页（t= 分类与 pg= 页码语义不变）；失败仍回落原
	// 列表结果，不让兜底请求把正常翻页拖失败。有封面的站点不触发，零变化。
	if listMissingCovers(decoded.List) {
		if retried, ok := s.refetchAsDetail(ctx, host, catalogURL(used, keyword, page)); ok {
			decoded = retried
		}
	}
	return s.dramas(decoded), page < int(decoded.PageCount), nil
}

// listMissingCovers 判断列表响应是否整体缺封面：只要有一条带封面就返回
// false（维持原行为），只有非空列表且全部无封面才触发 detail 兜底。
func listMissingCovers(items []vod) bool {
	if len(items) == 0 {
		return false
	}
	for i := range items {
		if strings.TrimSpace(items[i].VodPic) != "" {
			return false
		}
	}
	return true
}

// refetchAsDetail 把 ac=list 地址原样换成 ac=detail 重取同页：detail 端点
// 字段更全（保留 vod_pic），分类与页码参数语义不变。网络失败、解析失败
// 或空列表都返回 ok=false，由调用方继续用原列表结果。
func (s *Source) refetchAsDetail(ctx context.Context, host provider.Host, address string) (response, bool) {
	detailAddress := strings.Replace(address, "ac=list", "ac=detail", 1)
	if detailAddress == address {
		return response{}, false
	}
	raw, _, err := s.text(ctx, host, "", func(candidate string) provider.Request {
		return provider.Request{
			Source:  s.spec.ID,
			Address: detailAddress,
			Referer: candidate + "/",
		}
	})
	if err != nil {
		return response{}, false
	}
	var decoded response
	if json.Unmarshal([]byte(raw), &decoded) != nil || len(decoded.List) == 0 {
		return response{}, false
	}
	return decoded, true
}

// dramas 把 vod 列表归一化为完整 Drama。目录与在线搜索共用同一套映射，
// 搜索结果才不会缺简介/评分/地区/年份/时长/主演而让筛选与排序失效。
// dramas 把 vod 列表归一化为完整 Drama。目录与在线搜索共用同一套映射，
// 搜索结果才不会缺简介/评分/地区/年份/时长/主演而让筛选与排序失效。
func (s *Source) dramas(decoded response) []provider.Drama {
	return dramasForSpec(decoded, s.spec, provider.SourceName(s.spec.ID))
}

func (s *Source) Detail(ctx context.Context, host provider.Host, sourceID string) (provider.Drama, []provider.Chapter, error) {
	if s.baseURL(host) == "" {
		return provider.Drama{}, nil, errors.New("maccms-api 源未配置")
	}
	raw, base, err := s.text(ctx, host, "", func(candidate string) provider.Request {
		return provider.Request{
			Source:  s.spec.ID,
			Address: fmt.Sprintf("%s/api.php/provide/vod/?ac=detail&ids=%s", candidate, url.QueryEscape(sourceID)),
			Referer: candidate + "/",
		}
	})
	if err != nil {
		return provider.Drama{}, nil, err
	}
	var decoded response
	if err := json.Unmarshal([]byte(raw), &decoded); err != nil {
		return provider.Drama{}, nil, err
	}
	if len(decoded.List) == 0 {
		return provider.Drama{}, nil, errors.New("maccms-api detail 无数据")
	}
	item := decoded.List[0]
	vodID := vodIDString(item.VodID)

	fromList := strings.Split(item.VodPlayFrom, sourceSep)
	urlList := strings.Split(item.VodPlayURL, sourceSep)

	var chapters []provider.Chapter
	type maccmsPlayLine struct {
		direct bool
	}
	lines := make([]maccmsPlayLine, 0, len(urlList))
	for i := 0; i < len(fromList) && i < len(urlList); i++ {
		lines = append(lines, maccmsPlayLine{direct: provider.LooksLikeMedia(firstMediaURL(urlList[i]))})
	}
	hasDirect := false
	for _, line := range lines {
		if line.direct {
			hasDirect = true
			break
		}
	}
	for i, line := range lines {
		if hasDirect && !line.direct {
			continue
		}
		parts := strings.FieldsFunc(urlList[i], func(r rune) bool {
			return r == '$' || r == '#'
		})
		var clean []string
		for _, part := range parts {
			if strings.TrimSpace(part) != "" {
				clean = append(clean, part)
			}
		}
		for j := 0; j+1 < len(clean); j += 2 {
			episodeURL := strings.TrimSpace(clean[j+1])
			if episodeURL == "" {
				continue
			}
			chapter := provider.Chapter{
				ID:             provider.ChapterID(s.spec.ID, vodID, strconv.Itoa(len(chapters)+1)),
				Source:         s.spec.ID,
				Title:          strings.TrimSpace(clean[j]),
				Referer:        base + "/",
				CurrentEpisode: provider.RawEpisode(len(chapters) + 1),
			}
			if line.direct {
				chapter.VideoURL = episodeURL
			} else {
				chapter.PageURL = episodeURL
			}
			chapters = append(chapters, chapter)
		}
	}

	intro := provider.Truncate(strings.TrimSpace(stripHTMLTags(item.VodContent)), 2000)
	drama := provider.Drama{
		ID:           provider.DramaID(s.spec.ID, vodID),
		Source:       s.spec.ID,
		SourceID:     vodID,
		Title:        strings.TrimSpace(item.VodName),
		Name:         strings.TrimSpace(item.VodName),
		Desc:         intro,
		Intro:        intro,
		Cover:        item.VodPic,
		CoverURL:     item.VodPic,
		CategoryName: item.TypeName,
		Remark:       strings.TrimSpace(item.VodRemarks),
		OnlineDate:   vodTimeOnlineDate(item.VodTime),
		Area:         vodText(item.VodArea),
		Year:         vodText(item.VodYear),
		Score:        vodText(item.VodScore),
		Duration:     vodDurationSeconds(item.VodDuration),
		Actors:       vodActors(item.VodActor),
		ChannelName:  provider.SourceName(s.spec.ID),
	}
	return drama, chapters, nil
}

// vodActors 拆分 vod_actor：采集站常见逗号/顿号/斜杠分隔，空格兜底；
// 只保留前 8 位主演（「主演推荐」只需要首个），脏值丢弃。
func vodActors(raw string) []string {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return nil
	}
	fields := strings.FieldsFunc(raw, func(r rune) bool {
		return r == ',' || r == '，' || r == '、' || r == '/' || r == '|'
	})
	var out []string
	for _, name := range fields {
		name = strings.TrimSpace(name)
		if name == "" {
			continue
		}
		out = append(out, name)
		if len(out) >= 8 {
			break
		}
	}
	return out
}

// maccms 无热度/播放量数据（采集站 vod_hits 恒空），「上线日期」即源站 vod_time。
// 列表默认顺序就是 vod_time 降序，date 服务端排序与源站顺序天然一致；
// 热度/播放量在 Dart 侧因字段缺失被置灰，正常不可达，万一传入按源站顺序返回。
func (s *Source) CatalogPageSorted(ctx context.Context, host provider.Host, page int, category, sort string) ([]provider.Drama, bool, error) {
	return s.CatalogPage(ctx, host, page, category, "")
}

// vodTimeOnlineDate 把 maccms vod_time 解析为 2006-01-02。源站两种格式并存：
// unix 秒（数字）或 "2006-01-02 15:04:05" 字符串。非法值返回空串，
// 让 Dart 侧日期排序保持置灰而不是全量假日期。
func vodTimeOnlineDate(raw json.RawMessage) string {
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMaccmsapi.PortVodTimeOnlineDate(string(raw))
}

// vodDurationSeconds 把 maccms vod_duration 解析为秒。采集站常见三种形态：
// 数字秒（2712）、"45:12"（分:秒）、"1:05:30"（时:分:秒）；无法识别返回 0，
// 让 Dart 侧短剧/长剧判定走兜底规则而不是拿到假时长。
func vodDurationSeconds(raw json.RawMessage) float64 {
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMaccmsapi.PortVodDurationSeconds(string(raw))
}

// vodText 把 vod_area/vod_year/vod_score 等松散类型字段统一为字符串。
// 采集站同一字段字符串与数字并存（年份/评分常见数字），零值返回空串。
func vodText(value any) string {
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	encoded, err := json.Marshal(value)
	if err != nil {
		return ""
	}
	return rustMaccmsapi.PortVodText(string(encoded))
}

// SearchPage 是在线搜索的分页实现：与目录共用 `ac=list` 端点，只把
// 分类参数换成 `wd`，页码透传给 `pg`，并由源站 pagecount 决定 hasMore。
// 上游 fork 的搜索同样统一走「带 page+query 的目录请求」，避免单页搜索
// 在声明可分页的源上反复返回第一页。
func (s *Source) SearchPage(ctx context.Context, host provider.Host, query string, page int) ([]provider.Drama, bool, error) {
	if s.baseURL(host) == "" {
		return nil, false, errors.New("maccms-api 源未配置")
	}
	keyword := strings.TrimSpace(query)
	if keyword == "" {
		return nil, false, errors.New("搜索词不能为空")
	}
	if utf8.RuneCountInString(keyword) > 80 || strings.IndexFunc(keyword, unicode.IsControl) >= 0 {
		return nil, false, errors.New("搜索词过长或包含非法字符")
	}
	page = max(1, page)
	raw, used, err := s.text(ctx, host, "", func(base string) provider.Request {
		return provider.Request{
			Source:  s.spec.ID,
			Address: searchURL(base, keyword, page),
			Referer: base + "/",
		}
	})
	if err != nil {
		return nil, false, err
	}
	var decoded response
	if err := json.Unmarshal([]byte(raw), &decoded); err != nil {
		return nil, false, fmt.Errorf("maccms-api 搜索解析失败: %w", err)
	}
	// 与目录同模式：搜索共用 ac=list 端点，列表精简掉 vod_pic 的站点
	// 搜索结果同样全灰，整页无封面时转投 detail 端点重取同页。
	if listMissingCovers(decoded.List) {
		if retried, ok := s.refetchAsDetail(ctx, host, searchURL(used, keyword, page)); ok {
			decoded = retried
		}
	}
	// 搜索无命中是正常空态（源站常返回 code!=1 + 空 list），不当错误抛出。
	return s.dramas(decoded), page < int(decoded.PageCount), nil
}

func (s *Source) Search(ctx context.Context, host provider.Host, query string) ([]provider.Drama, error) {
	items, _, err := s.SearchPage(ctx, host, query, 1)
	return items, err
}

func searchURL(base, query string, page int) string{
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMaccmsapi.PortSearchURL(base, query, page)
}

func catalogURL(base, typeID string, page int) string{
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMaccmsapi.PortCatalogURL(base, typeID, page)
}

func vodIDString(value any) string {
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	encoded, err := json.Marshal(value)
	if err != nil {
		return ""
	}
	return rustMaccmsapi.PortVodIDString(string(encoded))
}

var stripTags = regexp.MustCompile(`<[^>]+>`)

func stripHTMLTags(s string) string{
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMaccmsapi.PortStripHTMLTags(s)
}

func firstMediaURL(play string) string{
	// 已切 Rust（portapi-maccmsapi-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMaccmsapi.PortFirstMediaURL(play)
}
