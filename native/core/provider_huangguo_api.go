package core

// 黄果 AI 站点 API 客户端：从第 64 单元 Rust 迁移前的 provider_huangguo_api.go
// 恢复（该次迁移把编排层连同调用方一起删了，黄果 AI 的榜单/详情/搜索/取流全断）。
// 所有接口统一经 /api/edge/request 转发：
//
//	POST {"method":"GET","path":"/api/videos/12","body":"","content_type":""}
//	→ {"status":1,"msg":"","data":{...}}
//
// 这样只需一个入口域名（镜像可轮换），不再解析网页，也不再依赖
// epPlaySrcs 只下发前两集地址的惰性加载。
// 目录/详情/搜索/榜单是 GET；按集播放地址是 POST .../episodes/{ep}/playback，
// 信封的 body/content_type 必须留空，服务端会自行构造请求体。

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"html"
	"net/http"
	"net/url"
	"regexp"
	"strconv"
	"strings"

	rustRankingsHuangdou "rust-anything.local/portapi_rankings_huangdou_rs"
)

const huangguoAISearchPageSize = 20

func (d *Downloader) huangguoAIAPI(ctx context.Context, path string, out any) error {
	return d.huangguoAIAPICall(ctx, http.MethodGet, path, out)
}

// huangguoAIAPICall 把 method/path 包成 edge 信封转发。
// 播放地址接口是 POST，但 edge 转发要求 body/content_type 保持空串——
// 服务端会自行构造请求体，传 "{}" 会被判「请求无法处理」(400)。
func (d *Downloader) huangguoAIAPICall(ctx context.Context, method, path string, out any) error {
	envelope, err := json.Marshal(map[string]string{
		"method": method, "path": path, "body": "", "content_type": "",
	})
	if err != nil {
		return err
	}
	base := d.providerBaseURL(sourceHuangguoAI)
	body, err := d.fetchProviderRequest(ctx, base+"/api/edge/request", base+"/", envelope)
	if err != nil {
		return err
	}
	var reply struct {
		Status int             `json:"status"`
		Msg    string          `json:"msg"`
		Data   json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal([]byte(body), &reply); err != nil {
		return fmt.Errorf("黄果接口返回格式无效：%w", err)
	}
	if reply.Status != 1 {
		return fmt.Errorf("黄果接口返回失败：%s", firstNonEmpty(reply.Msg, "未知错误"))
	}
	if err := json.Unmarshal(reply.Data, out); err != nil {
		return fmt.Errorf("黄果接口数据格式已变化：%w", err)
	}
	return nil
}

// fetchHuangguoAIAPIDetail 读 /api/videos/{id}，episodes 数组即完整分集表。
// 分集 ID 沿用旧网页解析版的纯数字 key，已有追剧/下载记录不会失效。
func (d *Downloader) fetchHuangguoAIAPIDetail(ctx context.Context, sourceID string) (Drama, []Chapter, error) {
	sourceID = strings.Trim(strings.TrimSpace(sourceID), "/")
	sourceID = strings.TrimPrefix(sourceID, "detail/")
	sourceID = strings.TrimPrefix(sourceID, "d/")
	if !rankingSourceID.MatchString(sourceID) {
		return Drama{}, nil, errors.New("无效的黄果剧集 ID")
	}
	var detail map[string]any
	if err := d.huangguoAIAPI(ctx, "/api/videos/"+url.PathEscape(sourceID), &detail); err != nil {
		return Drama{}, nil, err
	}
	base := d.providerBaseURL(sourceHuangguoAI)
	drama, ok := dramaFromAIMap(detail, base+"/", "")
	if !ok || drama.SourceID != sourceID {
		return Drama{}, nil, errors.New("黄果详情与请求剧集不符")
	}
	rows, _ := detail["episodes"].([]any)
	var chapters []Chapter
	for _, value := range rows {
		row, _ := value.(map[string]any)
		episode, err := strconv.Atoi(mapString(row, "ep_num"))
		if err != nil || episode < 1 {
			continue
		}
		chapters = append(chapters, huangguoAIChapter(base, sourceID, episode, mapString(row, "title")))
	}
	if len(rows) == 0 {
		chapters = append(chapters, huangguoAIChapter(base, sourceID, 1, drama.DisplayTitle()))
	}
	sortProviderChapters(chapters)
	return drama, uniqueChapters(chapters), nil
}

func huangguoAIChapter(base, sourceID string, episode int, title string) Chapter {
	pageURL := base + "/video/" + sourceID + "/"
	if episode > 1 {
		pageURL += "ep-" + strconv.Itoa(episode) + "/"
	}
	return Chapter{
		ID:             providerChapterID(sourceHuangguoAI, sourceID, strconv.Itoa(episode)),
		Source:         sourceHuangguoAI,
		Title:          firstNonEmpty(title, fmt.Sprintf("第%d集", episode)),
		PageURL:        pageURL,
		Referer:        base + "/",
		CurrentEpisode: rawEpisode(episode),
	}
}

// fetchHuangguoAIPlayURL 按集号取播放地址。
//
// 2026-11 站点把签名地址迁到了 POST /api/videos/{id}/episodes/{ep}/playback
// 的 data.streams.main：旧的 GET /api/videos/{id}/play?ep=N 仍返回 200，
// 但 video_url 恒为空字符串，继续读它必然报「未返回有效播放地址」，
// 表现就是整个黄果 AI 源「能看列表、点开没画面」。
func (d *Downloader) fetchHuangguoAIPlayURL(ctx context.Context, sourceID string, episode int) (string, error) {
	if !rankingSourceID.MatchString(sourceID) || episode < 1 {
		return "", errors.New("黄果集数无效")
	}
	base := d.providerBaseURL(sourceHuangguoAI) + "/"
	path := fmt.Sprintf("/api/videos/%s/episodes/%d/playback", url.PathEscape(sourceID), episode)
	var playback struct {
		Streams struct {
			Main string `json:"main"`
		} `json:"streams"`
		VideoURL string `json:"video_url"`
	}
	primaryErr := d.huangguoAIAPICall(ctx, http.MethodPost, path, &playback)
	if primaryErr == nil {
		if address := firstNonEmpty(playback.Streams.Main, playback.VideoURL); address != "" {
			return normalizeProviderMediaURL(base, address), nil
		}
	}
	// 站点回滚到旧接口格式时的兜底：GET play 再次下发 video_url。
	var legacy struct {
		VideoURL string `json:"video_url"`
	}
	legacyPath := fmt.Sprintf("/api/videos/%s/play?ep=%d&page_texts=0", url.PathEscape(sourceID), episode)
	if err := d.huangguoAIAPI(ctx, legacyPath, &legacy); err == nil && legacy.VideoURL != "" {
		return normalizeProviderMediaURL(base, legacy.VideoURL), nil
	}
	if primaryErr != nil {
		return "", primaryErr
	}
	return "", errors.New("黄果未返回有效播放地址")
}

func (d *Downloader) searchHuangguoAI(ctx context.Context, page int, query string) ([]Drama, bool, error) {
	query = strings.TrimSpace(query)
	if query == "" || len(query) > 256 {
		return nil, false, errors.New("黄果搜索关键词无效")
	}
	var result struct {
		Items      json.RawMessage `json:"items"`
		Pagination struct {
			Pages int `json:"pages"`
		} `json:"pagination"`
	}
	path := "/api/search?" + url.Values{
		"q": {query}, "page": {strconv.Itoa(page)}, "size": {strconv.Itoa(huangguoAISearchPageSize)},
	}.Encode()
	if err := d.huangguoAIAPI(ctx, path, &result); err != nil {
		return nil, false, err
	}
	items := parseHuangguoAIJSONCards(result.Items, d.providerBaseURL(sourceHuangguoAI)+"/", "")
	return items, page < result.Pagination.Pages, nil
}

// huangguoRankingAPIPath 把本地榜单 board.path 映射到站点 /api/ranks/{type}。
// 真网 2026-11-08 实测：hot/recommend/potential 有效，ranks/hot 与分类名会 404。
func huangguoRankingAPIPath(boardPath string) string {
	switch boardPath {
	case "ranks/hot":
		return "hot"
	case "ai-duanju":
		return "recommend"
	case "ai-manju":
		return "potential"
	default:
		return strings.Trim(boardPath, "/")
	}
}

// parseHuangguoAIAPIRanking 解析 /api/ranks/{type} 的 items。
func parseHuangguoAIAPIRanking(rows []map[string]any, pageURL string) (rankingPage, error) {
	failure := errors.New("黄果未返回有效榜单")
	if len(rows) == 0 || len(rows) > 100 {
		return rankingPage{}, failure
	}
	result := rankingPage{Items: make([]rankingItem, 0, len(rows)), TotalPages: 1}
	seen := map[string]bool{}
	for index, row := range rows {
		// 只在 id 缺失时用 video_id 补位：榜单里 id 有值而 video_id 缺失时，
		// 直接赋值会用 nil 把正确的 id 抹掉。
		if mapString(row, "id") == "" && mapString(row, "video_id") != "" {
			row["id"] = row["video_id"]
		}
		drama, ok := dramaFromAIMap(row, pageURL, mapString(row, "cate_name"))
		if !ok || !rankingSourceID.MatchString(drama.SourceID) || seen[drama.SourceID] {
			return rankingPage{}, failure
		}
		seen[drama.SourceID] = true
		rank, err := strconv.Atoi(mapString(row, "rank"))
		if err != nil || rank < 1 {
			rank = index + 1
		}
		result.Items = append(result.Items, rankingItem{Rank: rank, Drama: drama, Metric: huangguoRankingMetric(row)})
	}
	return result, nil
}

func huangguoRankingMetric(row map[string]any) string {
	label := mapString(row, "metric_label")
	value, err := strconv.ParseFloat(mapString(row, "metric_value"), 64)
	if label == "" || err != nil {
		return ""
	}
	if value >= 10000 {
		return label + " " + strconv.FormatFloat(value/10000, 'f', 1, 64) + "万"
	}
	return label + " " + strconv.FormatFloat(value, 'f', -1, 64)
}

// ---------- AI 卡片/详情字段解析辅助（从已删的 provider_huangguo.go 恢复） ----------

func parseHuangguoAIJSONCards(raw []byte, pageURL, category string) []Drama {
	var decoded any
	if err := json.Unmarshal(raw, &decoded); err != nil {
		return nil
	}
	seen := map[string]bool{}
	var out []Drama
	var walk func(any)
	walk = func(v any) {
		switch x := v.(type) {
		case []any:
			for _, item := range x {
				walk(item)
			}
		case map[string]any:
			if dr, ok := dramaFromAIMap(x, pageURL, category); ok {
				if !seen[dr.SourceID] {
					seen[dr.SourceID] = true
					out = append(out, dr)
				}
				return
			}
			for _, child := range x {
				walk(child)
			}
		}
	}
	walk(decoded)
	return out
}

func dramaFromAIMap(m map[string]any, pageURL, category string) (Drama, bool) {
	sourceID := firstNonEmpty(mapString(m, "id"), mapString(m, "videoId"), mapString(m, "video_id"), mapString(m, "vid"), mapString(m, "slug"))
	if sourceID == "" {
		for _, v := range m {
			if s, ok := v.(string); ok {
				if id := detailIDFromString(s); id != "" {
					sourceID = id
					break
				}
			}
		}
	}
	if detailID := detailIDFromString(sourceID); detailID != "" {
		sourceID = detailID
	}
	sourceID = cleanID(sourceID)
	if sourceID == "" {
		return Drama{}, false
	}
	title := firstNonEmpty(mapString(m, "title"), mapString(m, "name"), mapString(m, "videoTitle"), mapString(m, "video_title"), mapString(m, "videoName"), mapString(m, "video_name"))
	if huangguoTitleNeedsRepair(title, sourceID) {
		return Drama{}, false
	}
	cover := resolveProviderURL(pageURL, firstNonEmpty(mapString(m, "cover"), mapString(m, "coverUrl"), mapString(m, "cover_url"), mapString(m, "coverImage"), mapString(m, "cover_image"), mapString(m, "image"), mapString(m, "imageUrl"), mapString(m, "thumbnail"), mapString(m, "poster"), mapString(m, "posterUrl")))
	desc := firstNonEmpty(mapString(m, "desc"), mapString(m, "description"), mapString(m, "intro"), mapString(m, "summary"))
	eps := huangguoMapEpisodes(m)
	remark := firstNonEmpty(mapString(m, "vod_remarks"), mapString(m, "remark"), mapString(m, "remarks"))
	if remark == "" && eps != "" {
		if strings.EqualFold(mapString(m, "is_finished"), "true") || mapString(m, "is_finished") == "1" {
			remark = "全" + eps + "集"
		} else {
			remark = "更新至 " + eps + " 集"
		}
	}
	score := firstNonEmpty(mapString(m, "score"), mapString(m, "rating"))
	if score != "" && !strings.Contains(score, "分") {
		score += "分"
	}
	views := normalizeViews(firstNonEmpty(mapString(m, "views"), mapString(m, "view_count"), mapString(m, "viewCount"), mapString(m, "view_num"), mapString(m, "viewNum"), mapString(m, "views_text"), mapString(m, "view_count_text"), mapString(m, "play_count"), mapString(m, "playCount"), mapString(m, "play_num"), mapString(m, "playNum"), mapString(m, "play_count_text"), mapString(m, "hits"), mapString(m, "hit_count"), mapString(m, "plays"), mapString(m, "play")))
	online := providerReleaseDate(firstNonEmpty(mapString(m, "onlineDate"), mapString(m, "online_date"), mapString(m, "online_time"), mapString(m, "onlineTime"), mapString(m, "publish_date"), mapString(m, "publishDate"), mapString(m, "publish_time"), mapString(m, "publishTime"), mapString(m, "release_date"), mapString(m, "releaseDate")))
	tags := mapStringSlice(m, "tags", "tag", "categories", "category")
	return Drama{ID: providerDramaID(sourceHuangguoAI, sourceID), Source: sourceHuangguoAI, SourceID: sourceID, Title: title, Name: title, Desc: desc, Intro: desc, Cover: cover, CoverURL: cover, TotalEpisode: eps, EpisodeCount: eps, CategoryName: category, ChannelName: "黄果 AI", Remark: remark, Score: score, Views: views, OnlineDate: online, Tags: tags}, true
}

// detailIDFromString 从 /video/{id}/、/detail/{id}/ 形态的地址或字符串里抽剧集 ID。
func detailIDFromString(s string) string {
	u, err := url.Parse(html.UnescapeString(s))
	path := s
	if err == nil {
		path = u.Path
	}
	parts := strings.Split(strings.Trim(path, "/"), "/")
	for i := 0; i+1 < len(parts); i++ {
		if parts[i] == "detail" || parts[i] == "d" || parts[i] == "video" {
			return cleanID(parts[i+1])
		}
	}
	return ""
}

func cleanID(s string) string {
	s = strings.TrimSpace(html.UnescapeString(s))
	s = strings.Trim(s, " /\t\r\n\"'")
	if q := strings.IndexAny(s, "?#"); q >= 0 {
		s = s[:q]
	}
	return s
}

var huangguoTitleFragment = regexp.MustCompile(`(?i)(?:\b(?:class|type|title|aria-label)\s*=|(?:data|ata)-search-input|hg-search(?:__|-))`)

func huangguoTitleNeedsRepair(title, sourceID string) bool {
	title = strings.TrimSpace(title)
	return title == "" || title == sourceID || title == "短剧" || title == "搜索" ||
		huangguoTitleFragment.MatchString(title) || strings.Contains(title, "搜索记录") && strings.Contains(title, "暂无搜索记录")
}

func huangguoMapEpisodes(row map[string]any) string {
	for _, key := range []string{"episode_count", "episodeCount", "total_episodes", "totalEpisodes", "totalEpisode", "total_episode", "episodes", "total"} {
		if count, err := strconv.Atoi(mapString(row, key)); err == nil && count > 0 {
			return strconv.Itoa(count)
		}
	}
	return ""
}

// normalizeViews 浏览量归一（纯函数已切 Rust，经桥接调用）。
func normalizeViews(s string) string {
	// 已切 Rust（portapi-rankings-huangdou-rs）：行为以迁移期对拍用例为准。
	return rustRankingsHuangdou.PortNormalizeViews(s)
}

// normalizeProviderMediaURL 归一媒体地址：解 HTML 转义与 JSON 转义，补全相对地址，
// 只接受 .m3u8/.mp4 直链（原定义在已删的 provider_huangguo.go）。
func normalizeProviderMediaURL(pageURL, raw string) string {
	raw = strings.TrimSpace(html.UnescapeString(raw))
	raw = strings.Trim(raw, " \t\r\n\"'")
	if raw == "" {
		return ""
	}
	if unquoted, err := strconv.Unquote("\"" + strings.ReplaceAll(raw, "\"", "\\\"") + "\""); err == nil {
		raw = unquoted
	}
	raw = strings.ReplaceAll(raw, `\/`, `/`)
	resolved := resolveProviderURL(pageURL, raw)
	if !strings.Contains(strings.ToLower(resolved), ".m3u8") && !strings.Contains(strings.ToLower(resolved), ".mp4") {
		return ""
	}
	return resolved
}
