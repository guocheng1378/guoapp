package core

import (
	"context"

	"duanjuapp/native/provider"
)

func (d *Downloader) fetchProviderRankingPage(ctx context.Context, board rankingBoard, page int, ranker provider.Ranker) (rankingPage, error) {
	items, err := ranker.RankingPage(ctx, d.host(), board.path, page)
	if err != nil {
		return rankingPage{}, err
	}
	return providerRankingPageFrom(items, page), nil
}

// providerRankingPageFrom：把站源榜单条目组装成 rankingPage（纯函数，供迁移）。
// 序号按页内偏移连续编号；满 20 条视为还有下一页；榜单卡片不带图（榜单页
// 复用目录条目，图片由详情页给出，避免榜单页重复拉图）。
func providerRankingPageFrom(items []provider.Drama, page int) rankingPage {
	result := rankingPage{Items: make([]rankingItem, 0, len(items)), HasMore: len(items) >= 20}
	for index, drama := range items {
		result.Items = append(result.Items, rankingItem{
			Rank:   (page-1)*20 + index + 1,
			Drama:  rankingDramaWithoutImages(drama),
			Metric: drama.Heat,
		})
	}
	return result
}
