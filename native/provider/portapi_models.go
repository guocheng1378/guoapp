package provider

import "encoding/json"

// 迁移试点导出包装（models 数据集群）：把 models.go 的纯函数包成导出形式
// 供 rust-anything 识别。录制包装，已随仓库入库。
//
// 桥接限制：any/map/struct 参数不能跨桥，统一用 JSON 字符串入参（Go 侧
// encoding/json 解码），返回值也回 JSON 串（Go json.Marshal 语义）。
// Drama 的 UnmarshalJSON 兼容逻辑整体作为一个导出函数迁移。

// PortSanitizeText 包装 SanitizeText。
func PortSanitizeText(s string) string { return SanitizeText(s) }

// PortDisplayTitle 包装 Drama.DisplayTitle（JSON 入参取 title/name 字段）。
func PortDisplayTitle(dramaJSON string) string {
	var d Drama
	if err := json.Unmarshal([]byte(dramaJSON), &d); err != nil {
		return ""
	}
	return d.DisplayTitle()
}

// PortUnmarshalDrama 包装 Drama.UnmarshalJSON：入参任意 JSON，返回 Go 侧
// 解码后重新 Marshal 的结果（actors 兼容逻辑在此生效）。
func PortUnmarshalDrama(data string) (string, error) {
	var d Drama
	if err := json.Unmarshal([]byte(data), &d); err != nil {
		return "", err
	}
	out, err := json.Marshal(d)
	if err != nil {
		return "", err
	}
	return string(out), nil
}

// PortChapterEpisodeString 包装 Chapter.EpisodeString。
func PortChapterEpisodeString(chapterJSON string, fallback int) string {
	var c Chapter
	if err := json.Unmarshal([]byte(chapterJSON), &c); err != nil {
		return ""
	}
	return c.EpisodeString(fallback)
}

// PortNewChapter 包装 NewChapter（含 ChapterID 与 RawEpisode 组装）。
func PortNewChapter(source, sourceID string, number int, title, videoURL, pageURL, referer string) string {
	c := NewChapter(source, sourceID, number, title, videoURL, pageURL, referer)
	out, err := json.Marshal(c)
	if err != nil {
		return ""
	}
	return string(out)
}

// PortSortChapters 包装 SortChapters：入参章节 JSON 数组，返回排序后 JSON 数组。
func PortSortChapters(chaptersJSON string) (string, error) {
	var chapters []Chapter
	if err := json.Unmarshal([]byte(chaptersJSON), &chapters); err != nil {
		return "", err
	}
	SortChapters(chapters)
	out, err := json.Marshal(chapters)
	if err != nil {
		return "", err
	}
	return string(out), nil
}

// PortRawEpisode 包装 RawEpisode。
func PortRawEpisode(n int) string { return string(RawEpisode(n)) }
