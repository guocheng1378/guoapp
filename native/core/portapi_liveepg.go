package core

// 迁移导出包装（录制包装，已随仓库入库）：app_live_epg.go 纯函数集群。
// 时间统一走 RFC3339 字符串进出，包装层负责与 time.Time 互转。

import (
	"encoding/json"
	"time"
)

func PortLiveEpgHalfWidth(text string) string { return liveEpgHalfWidth(text) }

func PortLiveChannelNormalize(name string) string { return liveChannelNormalize(name) }

func PortLiveChannelKey(name string) string { return liveChannelKey(name) }

func PortLiveEpgFirstText(values []string) string { return liveEpgFirstText(values) }

// PortLiveEpgParseTime 返回 (RFC3339, ok)；解析失败时 ok=false、时间串为空。
func PortLiveEpgParseTime(raw string) (string, bool) {
	parsed, ok := liveEpgParseTime(raw)
	if !ok {
		return "", false
	}
	return parsed.Format(time.RFC3339), true
}

type portLiveEpgRow struct {
	Title string `json:"title"`
	Desc  string `json:"desc"`
	Start string `json:"start"`
	Stop  string `json:"stop"`
}

func portParseRowTime(raw string) time.Time {
	if raw == "" {
		return time.Time{}
	}
	parsed, err := time.Parse(time.RFC3339, raw)
	if err != nil {
		return time.Time{}
	}
	return parsed
}

// PortLiveEpgProgramOf 入参为行 JSON（start/stop 为 RFC3339，stop 空串表示零值）。
func PortLiveEpgProgramOf(rowJSON string) string {
	var row portLiveEpgRow
	if err := json.Unmarshal([]byte(rowJSON), &row); err != nil {
		return ""
	}
	program := liveEpgProgramOf(liveEpgRow{
		title: row.Title,
		desc:  row.Desc,
		start: portParseRowTime(row.Start),
		stop:  portParseRowTime(row.Stop),
	})
	body, err := json.Marshal(program)
	if err != nil {
		return ""
	}
	return string(body)
}

// PortLiveEpgBuildChannel 入参：行 JSON 数组 + now/dayStart/until（RFC3339）。
// 返回 liveEpgChannelResult 的 JSON；未命中返回 ""。
func PortLiveEpgBuildChannel(rowsJSON, now, dayStart, until string) string {
	var rows []portLiveEpgRow
	if err := json.Unmarshal([]byte(rowsJSON), &rows); err != nil {
		return ""
	}
	parsed := make([]liveEpgRow, 0, len(rows))
	for _, row := range rows {
		parsed = append(parsed, liveEpgRow{
			title: row.Title,
			desc:  row.Desc,
			start: portParseRowTime(row.Start),
			stop:  portParseRowTime(row.Stop),
		})
	}
	nowT := portParseRowTime(now)
	dayStartT := portParseRowTime(dayStart)
	untilT := portParseRowTime(until)
	result, ok := liveEpgBuildChannel(parsed, nowT, dayStartT, untilT)
	if !ok {
		return ""
	}
	body, err := json.Marshal(result)
	if err != nil {
		return ""
	}
	return string(body)
}

// PortLiveEpgRequestRefs 入参/出参均为 liveEpgRef 数组 JSON。
func PortLiveEpgRequestRefs(refsJSON string) string {
	var raw []liveEpgRef
	if err := json.Unmarshal([]byte(refsJSON), &raw); err != nil {
		return ""
	}
	refs := liveEpgRequestRefs(raw)
	body, err := json.Marshal(refs)
	if err != nil {
		return ""
	}
	return string(body)
}

// PortLiveEpgCacheKey 入参：源数组 JSON + 频道数组 JSON，返回 24 字符十六进制键。
func PortLiveEpgCacheKey(sourcesJSON, refsJSON string) string {
	var sources []liveSourceInput
	if err := json.Unmarshal([]byte(sourcesJSON), &sources); err != nil {
		return ""
	}
	var refs []liveEpgRef
	if err := json.Unmarshal([]byte(refsJSON), &refs); err != nil {
		return ""
	}
	return liveEpgCacheKey(sources, refs)
}

// PortLiveHeaderCacheSuffix 入参：请求头 map JSON。
func PortLiveHeaderCacheSuffix(headersJSON string) string {
	var headers map[string]string
	if err := json.Unmarshal([]byte(headersJSON), &headers); err != nil {
		return ""
	}
	return liveHeaderCacheSuffix(headers)
}
