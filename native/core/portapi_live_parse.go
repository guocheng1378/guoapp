package core

import "encoding/json"

// 迁移试点导出包装，录制包装，已随仓库入库。直播播放列表解析纯函数集群（app_live.go）。

// PortParseLiveExtinf 包装 parseLiveExtinf（EXTINF 行解析）。
func PortParseLiveExtinf(rest string) (string, string, string, string) {
	return parseLiveExtinf(rest)
}

// PortParseLivePlaylist 包装 parseLivePlaylist（m3u/txt/json 自动识别）。
func PortParseLivePlaylist(body string) string {
	return marshalLiveChannels(parseLivePlaylist(body))
}

// PortParseLiveJSON 包装 parseLiveJSON（JSON 订阅解析）。
func PortParseLiveJSON(body string) string {
	return marshalLiveChannels(parseLiveJSON(body))
}

// PortParseLiveM3U 包装 parseLiveM3U。
func PortParseLiveM3U(body string) string {
	return marshalLiveChannels(parseLiveM3U(body))
}

// PortParseLiveTXT 包装 parseLiveTXT。
func PortParseLiveTXT(body string) string {
	return marshalLiveChannels(parseLiveTXT(body))
}

// PortLiveNameFromURL 包装 liveNameFromURL（URL 推频道名）。
func PortLiveNameFromURL(raw string) string {
	return liveNameFromURL(raw)
}

// PortFilterLiveChannels 包装 filterLiveChannels（广告净化），JSON 串入参出参。
func PortFilterLiveChannels(channelsJSON string) string {
	var channels []liveChannel
	if err := json.Unmarshal([]byte(channelsJSON), &channels); err != nil {
		return "ERR:" + err.Error()
	}
	return marshalLiveChannels(filterLiveChannels(channels))
}

// PortMergeLiveChannels 包装 mergeLiveChannels（同组同名合并），JSON 串入参出参。
func PortMergeLiveChannels(channelsJSON string) string {
	var channels []liveChannel
	if err := json.Unmarshal([]byte(channelsJSON), &channels); err != nil {
		return "ERR:" + err.Error()
	}
	return marshalLiveChannels(mergeLiveChannels(channels))
}

// marshalLiveChannels 把频道列表序列化为 JSON（与缓存落盘同布局）。
func marshalLiveChannels(channels []liveChannel) string {
	data, err := json.Marshal(channels)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(data)
}
