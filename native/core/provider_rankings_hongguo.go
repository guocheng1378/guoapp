package core

// 红果榜单抓取：从第 64 单元 Rust 迁移前的 provider_rankings_hongguo.go 恢复。
// 解析主路径（loader/merge/延迟脚本）已切 Rust（portapi-rankings-hongguo-rs），
// 经 PortParseHongguoRankingData 桥接调用；桥接返回 found:false 时回落
// Go 侧 HTML 文档解析（该回退依赖 html.Parse，未迁移）。

import (
	"context"
	"encoding/json"
	"errors"
	"html"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"

	nethtml "golang.org/x/net/html"

	rustRankings "rust-anything.local/portapi_rankings_hongguo_rs"
)

var hongguoRankingMetric = regexp.MustCompile(`^[0-9]+(?:\.[0-9]+)?[万亿]?热度$`)

// hongguoNumericID 红果剧集 ID 全为纯数字（原定义在已删的 provider_hongguo_playback.go）。
var hongguoNumericID = regexp.MustCompile(`^[0-9]{1,32}$`)

var rankingScriptTags = regexp.MustCompile(`(?is)<script\b[^>]*>`)

// 动态拼出来的正则数量有界，用缓存避免反复编译（原定义在已删的 provider_huangguo.go）。
var dynamicRegexCache sync.Map

func cachedPattern(pattern string) *regexp.Regexp {
	if value, ok := dynamicRegexCache.Load(pattern); ok {
		return value.(*regexp.Regexp)
	}
	re := regexp.MustCompile(pattern)
	dynamicRegexCache.Store(pattern, re)
	return re
}

// extractAttr 从 HTML 片段里取第一个命中的属性值（原定义在已删的 provider_huangguo.go）。
func extractAttr(block string, names ...string) string {
	for _, name := range names {
		re := cachedPattern(`(?is)\b` + regexp.QuoteMeta(name) + `\s*=\s*["']([^"']+)["']`)
		if m := re.FindStringSubmatch(block); len(m) > 1 {
			return strings.TrimSpace(html.UnescapeString(m[1]))
		}
	}
	return ""
}

func (d *Downloader) fetchHongguoRankingPage(ctx context.Context, board rankingBoard, page int) (rankingPage, error) {
	ctx, cancel := context.WithTimeout(ctx, 18*time.Second)
	defer cancel()
	var lastErr error
	for attempt := 0; attempt < 3; attempt++ {
		if attempt > 0 {
			timer := time.NewTimer(time.Duration(attempt*attempt) * 300 * time.Millisecond)
			select {
			case <-timer.C:
			case <-ctx.Done():
				timer.Stop()
				return rankingPage{}, ctx.Err()
			}
		}
		base := d.providerBaseURL(sourceHongguo)
		address := base + "/rank/" + board.path
		if page > 1 {
			address += "?page=" + strconv.Itoa(page)
		}
		requestCtx := ctx
		if attempt > 0 {
			requestCtx = context.WithValue(ctx, providerTextNoCacheKey{}, true)
		}
		body, err := d.fetchProviderText(requestCtx, address, base+"/")
		if err != nil {
			return rankingPage{}, err
		}
		result, err := parseHongguoRanking(body, board, page)
		if err == nil {
			return result, nil
		}
		if !errors.Is(err, errHongguoRankingIncomplete) {
			return rankingPage{}, err
		}
		lastErr = err
	}
	return rankingPage{}, lastErr
}

// parseHongguoRanking 先走 Rust 桥接（loader/merge/延迟脚本三条路径），
// 桥接报 found:false 时回落 HTML 文档解析。
func parseHongguoRanking(body string, board rankingBoard, page int) (rankingPage, error) {
	out := rustRankings.PortParseHongguoRankingData(body, board.path, board.upstreamKey, page)
	var bridge struct {
		Found bool        `json:"found"`
		Error string      `json:"error"`
		Page  rankingPage `json:"page"`
	}
	if err := json.Unmarshal([]byte(out), &bridge); err == nil && bridge.Found {
		if bridge.Error != "" {
			return rankingPage{}, errHongguoRankingFormat
		}
		result := bridge.Page
		result.Page = page
		return result, nil
	}
	// found:false：站内数据没走脚本注入，回落 HTML 文档解析。
	loaderKey := "rank_" + board.path + "/page"
	loader := nestedMap(parseRouterData(body), "loaderData", loaderKey)
	return parseHongguoRankingDocument(body, board, page, loader)
}

func hongguoRankingURLPage(address string, board rankingBoard) (int, bool) {
	parsed, err := url.Parse(address)
	if err != nil || parsed.User != nil || strings.TrimRight(parsed.Path, "/") != "/rank/"+board.path {
		return 0, false
	}
	if parsed.Host != "" && parsed.Hostname() != "hongguoduanju.com" && parsed.Hostname() != "www.hongguoduanju.com" {
		return 0, false
	}
	value := parsed.Query().Get("page")
	if value == "" {
		return 1, true
	}
	page, err := strconv.Atoi(value)
	return page, err == nil && page >= 1 && page <= 500
}

func hongguoRankingDramaID(address string) string {
	parsed, err := url.Parse(address)
	if err != nil || parsed.User != nil || parsed.Path != "/detail" {
		return ""
	}
	if parsed.Host != "" && parsed.Hostname() != "hongguoduanju.com" && parsed.Hostname() != "www.hongguoduanju.com" {
		return ""
	}
	id := parsed.Query().Get("series_id")
	if !hongguoNumericID.MatchString(id) {
		return ""
	}
	return id
}

func parseHongguoRankingDocument(body string, board rankingBoard, page int, loader map[string]any) (rankingPage, error) {
	if len(body) > 4<<20 {
		return rankingPage{}, errHongguoRankingFormat
	}
	document, err := nethtml.Parse(strings.NewReader(body))
	if err != nil {
		return rankingPage{}, errHongguoRankingIncomplete
	}
	identified := len(loader) > 0
	for _, node := range providerHTMLNodes(document, func(node *nethtml.Node) bool {
		return node.Data == "link" && providerHTMLAttr(node, "rel") == "canonical"
	}) {
		actual, valid := hongguoRankingURLPage(providerHTMLAttr(node, "href"), board)
		if !valid || actual != page {
			return rankingPage{}, errHongguoRankingFormat
		}
		identified = true
	}
	if !identified {
		return rankingPage{}, errHongguoRankingIncomplete
	}
	pagination := providerHTMLNodes(document, func(node *nethtml.Node) bool {
		return node.Data == "nav" && providerHTMLAttr(node, "aria-label") == "榜单分页"
	})
	if len(pagination) != 1 {
		return rankingPage{}, errHongguoRankingIncomplete
	}
	current := providerHTMLNodes(pagination[0], func(node *nethtml.Node) bool {
		return providerHTMLAttr(node, "aria-current") == "page"
	})
	if len(current) != 1 || providerHTMLText(current[0]) != strconv.Itoa(page) {
		return rankingPage{}, errHongguoRankingFormat
	}
	result := rankingPage{Items: []rankingItem{}, UpdatedText: mapString(loader, "updatedText")}
	maximumPage := page
	for _, link := range providerHTMLNodes(pagination[0], func(node *nethtml.Node) bool { return node.Data == "a" }) {
		actual, valid := hongguoRankingURLPage(providerHTMLAttr(link, "href"), board)
		if !valid {
			return rankingPage{}, errHongguoRankingFormat
		}
		if actual > maximumPage {
			maximumPage = actual
		}
		if providerHTMLAttr(link, "rel") == "next" {
			if actual != page+1 {
				return rankingPage{}, errHongguoRankingFormat
			}
			result.HasMore = true
		}
	}
	if !result.HasMore {
		if maximumPage != page {
			return rankingPage{}, errHongguoRankingFormat
		}
		result.TotalPages = page
	}
	if items, found := parseHongguoRankingJSONLD(body, board, page); found {
		result.Items = items
	} else {
		for _, list := range providerHTMLNodes(document, func(node *nethtml.Node) bool {
			return node.Data == "ol" && providerHTMLAttr(node, "aria-label") != ""
		}) {
			articles := providerHTMLNodes(list, func(node *nethtml.Node) bool {
				return node.Data == "article" && strings.HasPrefix(providerHTMLAttr(node, "aria-labelledby"), "rank-title-")
			})
			if len(articles) == 0 {
				continue
			}
			if len(result.Items) != 0 || len(articles) > 20 {
				return rankingPage{}, errHongguoRankingFormat
			}
			for _, article := range articles {
				item, valid := parseHongguoRankingArticle(article)
				if !valid {
					return rankingPage{}, errHongguoRankingIncomplete
				}
				result.Items = append(result.Items, item)
			}
		}
	}
	if len(result.Items) == 0 {
		return rankingPage{}, errHongguoRankingIncomplete
	}
	seen, previous := map[string]bool{}, (page-1)*20
	for _, item := range result.Items {
		if !hongguoNumericID.MatchString(item.Drama.SourceID) || item.Drama.Title == "" || item.Rank <= previous || item.Rank > page*20 || seen[item.Drama.SourceID] {
			return rankingPage{}, errHongguoRankingFormat
		}
		seen[item.Drama.SourceID], previous = true, item.Rank
	}
	if result.HasMore && len(result.Items) != 20 {
		return rankingPage{}, errHongguoRankingIncomplete
	}
	return result, nil
}

func parseHongguoRankingJSONLD(body string, board rankingBoard, page int) ([]rankingItem, bool) {
	for _, match := range rankingJSONLD.FindAllStringSubmatch(body, -1) {
		var value struct {
			Type  string `json:"@type"`
			URL   string `json:"url"`
			Items []struct {
				Position int    `json:"position"`
				Name     string `json:"name"`
				URL      string `json:"url"`
			} `json:"itemListElement"`
		}
		if json.Unmarshal([]byte(match[1]), &value) != nil || value.Type != "ItemList" {
			continue
		}
		actual, valid := hongguoRankingURLPage(value.URL, board)
		if !valid || actual != page || len(value.Items) == 0 || len(value.Items) > 20 {
			continue
		}
		items := make([]rankingItem, 0, len(value.Items))
		for _, row := range value.Items {
			id := hongguoRankingDramaID(row.URL)
			title := strings.TrimSpace(row.Name)
			items = append(items, rankingItem{Rank: row.Position, Drama: Drama{
				ID: providerDramaID(sourceHongguo, id), Source: sourceHongguo, SourceID: id,
				Title: title, Name: title, ChannelName: "红果",
			}})
		}
		return items, true
	}
	return nil, false
}

func parseHongguoRankingArticle(article *nethtml.Node) (rankingItem, bool) {
	label := providerHTMLAttr(article, "aria-labelledby")
	id := strings.TrimPrefix(label, "rank-title-")
	if !hongguoNumericID.MatchString(id) {
		return rankingItem{}, false
	}
	headings := providerHTMLNodes(article, func(node *nethtml.Node) bool {
		return (node.Data == "h2" || node.Data == "h3") && providerHTMLAttr(node, "id") == label
	})
	if len(headings) != 1 || headings[0].Parent == nil || hongguoRankingDramaID(providerHTMLAttr(headings[0].Parent, "href")) != id {
		return rankingItem{}, false
	}
	title := providerHTMLText(headings[0])
	if title == "" || len([]rune(title)) > 200 {
		return rankingItem{}, false
	}
	drama := Drama{ID: providerDramaID(sourceHongguo, id), Source: sourceHongguo, SourceID: id, Title: title, Name: title, ChannelName: "红果"}
	rank := 0
	for _, link := range providerHTMLNodes(article, func(node *nethtml.Node) bool {
		return node.Data == "a" && strings.HasPrefix(providerHTMLAttr(node, "aria-label"), "查看")
	}) {
		if hongguoRankingDramaID(providerHTMLAttr(link, "href")) != id {
			return rankingItem{}, false
		}
		value, err := strconv.Atoi(providerHTMLText(link))
		if err == nil && value > 0 && (rank == 0 || rank == value) {
			rank = value
		}
		for _, image := range providerHTMLNodes(link, func(node *nethtml.Node) bool { return node.Data == "img" }) {
			cover := hongguoCoverAddress(providerHTMLAttr(image, "src"))
			if cover != "" {
				drama.Cover, drama.CoverURL = cover, cover
				break
			}
		}
	}
	for _, node := range providerHTMLNodes(article, func(node *nethtml.Node) bool { return node.Type == nethtml.TextNode }) {
		text := strings.TrimSpace(node.Data)
		if hongguoRankingMetric.MatchString(text) {
			drama.Heat = text
		}
		if strings.HasPrefix(text, "评分") {
			drama.Score = strings.TrimSpace(strings.TrimPrefix(text, "评分"))
		}
	}
	for _, paragraph := range providerHTMLNodes(article, func(node *nethtml.Node) bool { return node.Data == "p" }) {
		var tags []string
		for child := paragraph.FirstChild; child != nil; child = child.NextSibling {
			if child.Data == "span" && child.FirstChild != nil && child.FirstChild == child.LastChild && child.FirstChild.Type == nethtml.TextNode {
				value := providerHTMLText(child)
				if value != "" && len([]rune(value)) <= 20 && !strings.Contains(value, "热度") {
					tags = append(tags, value)
				}
			}
		}
		if len(tags) > 0 {
			drama.Tags, drama.CategoryName = tags, tags[0]
		} else if paragraph.FirstChild != nil && paragraph.FirstChild == paragraph.LastChild && paragraph.FirstChild.Type == nethtml.TextNode {
			drama.Desc = providerHTMLText(paragraph)
			drama.Intro = drama.Desc
		}
	}
	return rankingItem{Rank: rank, Drama: drama, Metric: drama.Heat}, rank > 0
}
