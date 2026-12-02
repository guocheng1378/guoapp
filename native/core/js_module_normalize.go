package core

import (
	"strconv"
	"strings"

	"duanjuapp/native/provider"
)

// 模块返回数据的兜底归一。
//
// 站源模块由第三方编写，drama.source 写漏、id 不带「模块ID:」前缀都很常见。
// 上层按 Drama.Source / ID 前缀定位站源与详情，留空或裸 id 会让剧「查无此源」：
// 轻则详情打不开、播放取流落不到模块通道，重则整页结果点不动。
//
// 这里在宿主侧统一补全：模块没写 source 就用模块自己的 ID，id 缺前缀就补上。
// 补全只在缺失时进行，模块自己写对的值原样保留（对齐上游 module_normalize.go）。

// normalizeModuleDrama 补全单个剧的 source 与 id。
func normalizeModuleDrama(moduleID string, drama *provider.Drama) {
	if drama == nil || strings.TrimSpace(moduleID) == "" {
		return
	}
	moduleID = strings.TrimSpace(moduleID)
	if strings.TrimSpace(drama.Source) == "" {
		drama.Source = moduleID
	}
	// 先定出干净的「源内 ID」：模块写的 sourceId 优先；否则从带前缀的 id 里拆；
	// 再否则 id 本身就是源内 ID。
	sourceID := strings.TrimSpace(drama.SourceID)
	if sourceID == "" {
		if _, inner, ok := splitModulePrefixedID(drama.ID, moduleID); ok {
			sourceID = inner
		}
	}
	if sourceID == "" {
		sourceID = strings.TrimSpace(drama.ID)
	}
	drama.SourceID = sourceID
	// id 统一成「模块ID:源内ID」；有干净源内 ID 时以它为准重写。
	if sourceID == "" {
		drama.ID = ensureModulePrefixedID(moduleID, drama.ID, "")
	} else {
		drama.ID = moduleID + ":" + sourceID
	}
}

// normalizeModuleChapters 补全分集的 source 与 id，并把来源剧的 ID 写进分集。
func normalizeModuleChapters(moduleID, dramaID string, chapters []provider.Chapter) {
	if strings.TrimSpace(moduleID) == "" {
		return
	}
	moduleID = strings.TrimSpace(moduleID)
	for index := range chapters {
		chapter := &chapters[index]
		if strings.TrimSpace(chapter.Source) == "" {
			chapter.Source = moduleID
		}
		chapter.ID = ensureModulePrefixedID(moduleID, chapter.ID, "")
		if chapter.ID == "" {
			// 连 id 都没有时用「剧 ID + 序号」兜一个，避免空 id 互相覆盖。
			chapter.ID = provider.ChapterID(moduleID, dramaID, moduleChapterKey(index))
		}
	}
}

// normalizeModuleDramas 批量补全一页剧的 source 与 id。
func normalizeModuleDramas(moduleID string, dramas []provider.Drama) {
	if strings.TrimSpace(moduleID) == "" {
		return
	}
	for index := range dramas {
		normalizeModuleDrama(moduleID, &dramas[index])
	}
}

// ensureModulePrefixedID 保证 id 带「模块ID:」前缀。
//
// 已有正确前缀时原样返回；裸 id（模块只写了源内 ID）补上模块前缀。
func ensureModulePrefixedID(moduleID, id, sourceID string) string {
	trimmed := strings.TrimSpace(id)
	if trimmed == "" {
		trimmed = strings.TrimSpace(sourceID)
	}
	if trimmed == "" {
		return ""
	}
	prefix := moduleID + ":"
	if strings.HasPrefix(trimmed, prefix) {
		return trimmed
	}
	return prefix + trimmed
}

// splitModulePrefixedID 把「模块ID:源内ID」拆开；前缀不匹配时返回 false。
func splitModulePrefixedID(id, moduleID string) (source, sourceID string, ok bool) {
	trimmed := strings.TrimSpace(id)
	prefix := strings.TrimSpace(moduleID) + ":"
	if !strings.HasPrefix(trimmed, prefix) {
		return "", "", false
	}
	return moduleID, strings.TrimSpace(strings.TrimPrefix(trimmed, prefix)), true
}

// moduleChapterKey 给没有 id 的分集生成一个稳定的键。
func moduleChapterKey(index int) string {
	return "ep-" + strconv.Itoa(index+1)
}
