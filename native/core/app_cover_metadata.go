package core

import (
	rustRankings "rust-anything.local/portapi_rankings_hongguo_rs"
	"encoding/json"
	"context"
	"duanjuapp/native/provider"
	"errors"
	"net/url"
	"regexp"
	"strings"
)

var coverMetaTag = regexp.MustCompile(`(?is)<meta\b[^>]*>`)

// rankingSourceID：站源条目 ID 白名单（原 provider_rankings_parse.go，榜单
// 重建后由封面/详情元数据校验继续使用）。
var rankingSourceID = regexp.MustCompile(`^[a-zA-Z0-9_-]{1,100}$`)

// rankingJSONLD：页面内 JSON-LD script 块提取（黄果系详情元数据解析沿用）。
var rankingJSONLD = regexp.MustCompile(`(?is)<script\b[^>]*type=["']application/ld\+json["'][^>]*>(.*?)</script>`)

func (d *Downloader) nativeCoverAddress(ctx context.Context, drama nativeDrama) (string, error) {
	source, id, valid := splitProviderDramaID(drama.ID)
	if !valid {
		return "", errors.New("无效的剧集 ID")
	}
	// 模块站源：由模块给出封面地址（模块没提供则回退内置实现）。
	if cover, ok := moduleCapabilityProvider(source).(moduleCoverProvider); ok {
		address, err := cover.ModuleCoverAddress(ctx, d.host(), providerDramaFromNative(drama), id)
		if !errors.Is(err, errModuleCapabilityUnsupported) {
			if err != nil {
				return address, err
			}
			// 模块导出但返回空串（如黄果视频的 `cover || ""`）：回落内置取图，
			// 否则该源封面长期空白。
			if strings.TrimSpace(address) != "" {
				return address, nil
			}
		}
	}
	switch source {
	default:
		if isDuanjuProviderSource(source) {
			return "", errors.New("该站源暂未接入详情")
		}
	case sourceCloudFront:
		if !rankingSourceID.MatchString(id) {
			return "", errors.New("无效的黄果剧集 ID")
		}
		var raw Drama
		if err := d.fetchAPI(ctx, "/api/app/playlet/detail/"+url.PathEscape(id), nil, &raw); err != nil {
			return "", err
		}
		if raw.ID != "" && raw.ID != id && raw.ID != drama.ID {
			return "", errors.New("黄果详情与请求剧集不符")
		}
		for _, value := range []any{raw.Cover, raw.CoverURL, raw.CoverURLSnake, raw.Image, raw.ImageURL, raw.ImageURLSnake, raw.Img, raw.Pic, raw.Picture, raw.Poster, raw.Thumb, raw.Thumbnail} {
			if address := legacyCoverURL(value); address != "" {
				return address, nil
			}
		}
		return "", errors.New("详情暂未返回海报地址")
	}
	return "", errors.New("该站源暂无封面补齐接口")
}

func providerCoverAddress(value any, pageURL string) string {
	return provider.CoverAddress(value, pageURL)
}

func hongguoCoverAddress(values ...string) string {
	// 已切 Rust（portapi-rankings-hongguo-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	valuesJSON, err := json.Marshal(values)
	if err != nil {
		return ""
	}
	out := rustRankings.PortHongguoCoverAddress(string(valuesJSON))
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return ""
	}
	return out
}

