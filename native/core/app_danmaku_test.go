package core

import (
	"encoding/json"
)

const danmakuTestSeries = "1111111111111111111"
const danmakuTestVideo = "2222222222222222222"

func danmakuTestRow(video, id, text string, offset any) map[string]any {
	return map[string]any{"comment": map[string]any{
		"comment_id": id, "common": map[string]any{"group_id": video, "status": 1, "content": map[string]any{"text": text}},
		"expand": map[string]any{"offset_time": offset},
	}}
}

func danmakuTestResult(next int, rows []any) map[string]any {
	return map[string]any{"code": 0, "data": map[string]any{
		"data_list": rows, "extra": map[string]any{"next_query_danmaku_list_time": next},
		"common_list_info": map[string]any{"cursor": `{"danmaku_count":250}`, "has_more": false, "total": len(rows)},
	}}
}

func danmakuTestJSON(next int, rows ...any) string {
	if rows == nil {
		rows = []any{}
	}
	raw, _ := json.Marshal(danmakuTestResult(next, rows))
	return string(raw)
}






