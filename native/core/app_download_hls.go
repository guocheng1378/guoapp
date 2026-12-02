package core

import (
	"encoding/json"
	rustDownloadHls "rust-anything.local/portapi_download_hls_rs"

	"context"

	"encoding/base64"

	"errors"
	"net/url"
	"path"
	"regexp"
	"strings"
)

var nativeDownloadAttributes = regexp.MustCompile(`([A-Z0-9-]+)=("[^"]*"|[^,]*)`)

func nativeHLSAttributes(line string) map[string]string {
	result := map[string]string{}
	for _, match := range nativeDownloadAttributes.FindAllStringSubmatch(line, -1) {
		result[match[1]] = strings.Trim(match[2], "\"")
	}
	return result
}

func nativeHLSSelect(lines []string, quality int) ([]string, int, bool) {
	// 已切 Rust（portapi-download-hls-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustDownloadHls.PortNativeHLSSelect(lines, quality)
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil, 0, false
	}
	var parsed struct {
		Lines  []string `json:"lines"`
		Height int      `json:"height"`
		OK     bool     `json:"ok"`
	}
	if err := json.Unmarshal([]byte(out), &parsed); err != nil {
		return nil, 0, false
	}
	return parsed.Lines, parsed.Height, parsed.OK
}


func nativeDownloadAssetName(address, extension string) string{
	// 已切 Rust（portapi-download-hls-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDownloadHls.PortNativeDownloadAssetName(address, extension)
}

func (manager *nativeDownloads) downloadBundle(ctx context.Context, media providerMedia, quality int) (nativeDownloadBundle, error) {
	ctx = providerMediaContext(ctx, media.credentials)
	bundle := nativeDownloadBundle{quality: media.Quality, playlists: map[string][]byte{}}
	visited := map[string]string{}
	pending := map[string]bool{}
	assets := map[string]bool{}
	var walk func(string, string, string, int) (string, error)
	walk = func(address, body, name string, depth int) (string, error) {
		if err := ctx.Err(); err != nil {
			return "", err
		}
		if pending[address] {
			return "", errors.New("播放列表存在循环引用")
		}
		if previous := visited[address]; previous != "" {
			return previous, nil
		}
		if depth > 6 || len(visited) > 100 {
			return "", errors.New("播放列表嵌套过多")
		}
		pending[address] = true
		defer delete(pending, address)
		base := address
		if body == "" {
			var err error
			body, base, err = manager.downloadPlaylist(ctx, address, media.Referer)
			if err != nil {
				return "", err
			}
		}
		body = strings.TrimSpace(strings.TrimPrefix(body, "\ufeff"))
		if !strings.HasPrefix(body, "#EXTM3U") || len(body) > 4<<20 {
			return "", errors.New("下载播放列表无效")
		}
		lines, height, master := nativeHLSSelect(strings.Split(strings.ReplaceAll(body, "\r\n", "\n"), "\n"), quality)
		if !master {
			// 与播放一致：下载前剔除源站注入的广告分片段。
			lines = nativePruneAdSegments(lines, base)
		}
		if depth == 0 && height > 0 {
			bundle.quality = height
		}
		if !master && !strings.Contains(body, "#EXT-X-ENDLIST") {
			return "", errors.New("暂不支持下载直播或尚未结束的播放列表")
		}
		parsed, err := url.Parse(base)
		if err != nil {
			return "", errors.New("播放列表地址无效")
		}
		rewrite := func(reference string, playlist, key bool) (string, error) {
			relative, err := url.Parse(reference)
			if err != nil {
				return "", errors.New("分片地址无效")
			}
			resolved := parsed.ResolveReference(relative).String()
			if playlist {
				return walk(resolved, "", nativeDownloadAssetName(resolved, ".m3u8"), depth+1)
			}
			var data []byte
			if key && len(media.HLSKey) == 16 {
				data = append([]byte{}, media.HLSKey...)
			} else if strings.HasPrefix(resolved, "data:") && key {
				fields := strings.SplitN(resolved, ",", 2)
				if len(fields) != 2 {
					return "", errors.New("内嵌视频密钥无效")
				}
				if strings.HasSuffix(fields[0], ";base64") {
					data, err = base64.StdEncoding.DecodeString(fields[1])
				} else {
					var text string
					text, err = url.PathUnescape(fields[1])
					data = []byte(text)
				}
				if err != nil || len(data) != 16 {
					return "", errors.New("内嵌视频密钥无效")
				}
			} else if !isProviderHTTPMediaURL(resolved) {
				return "", errors.New("分片地址不支持下载")
			}
			extension := strings.ToLower(path.Ext(relative.Path))
			switch extension {
			case ".ts", ".mp4", ".m4s", ".aac", ".m4a", ".vtt", ".key":
			default:
				extension = ".bin"
			}
			if key {
				extension = ".key"
			}
			file := nativeDownloadAssetName(resolved, extension)
			if !assets[file] {
				if len(assets) >= 20000 {
					return "", errors.New("视频分片数量过多")
				}
				assets[file] = true
				bundle.assets = append(bundle.assets, nativeDownloadAsset{address: resolved, name: file, data: data, key: key})
			}
			return file, nil
		}
		var output []string
		nextPlaylist := false
		for _, line := range lines {
			text := strings.TrimSpace(line)
			if strings.HasPrefix(text, "#EXT-X-DEFINE:") || strings.Contains(text, "{$") {
				return "", errors.New("暂不支持下载使用变量地址的播放列表")
			}
			key := strings.HasPrefix(text, "#EXT-X-KEY:") || strings.HasPrefix(text, "#EXT-X-SESSION-KEY:")
			if key {
				attributes := nativeHLSAttributes(text)
				if method := attributes["METHOD"]; method != "AES-128" && method != "NONE" {
					return "", errors.New("暂不支持离线保存该视频的加密方式")
				}
				if format := attributes["KEYFORMAT"]; format != "" && format != "identity" {
					return "", errors.New("该视频需要源站授权，暂不支持离线保存")
				}
			}
			if text != "" && !strings.HasPrefix(text, "#") {
				line, err = rewrite(text, nextPlaylist, false)
				nextPlaylist = false
				if err != nil {
					return "", err
				}
			} else if strings.Contains(text, "URI=") {
				for _, match := range nativePlaylistURI.FindAllStringSubmatch(line, -1) {
					playlist := strings.HasPrefix(text, "#EXT-X-MEDIA:")
					local, err := rewrite(match[1], playlist, key)
					if err != nil {
						return "", err
					}
					line = strings.ReplaceAll(line, match[0], "URI=\""+local+"\"")
				}
			}
			if strings.HasPrefix(text, "#EXT-X-STREAM-INF:") {
				nextPlaylist = true
			}
			output = append(output, line)
		}
		bundle.playlists[name] = []byte(strings.Join(output, "\n") + "\n")
		visited[address] = name
		return name, nil
	}
	_, err := walk(media.URL, media.Playlist, "index.m3u8", 0)
	if err != nil {
		return bundle, err
	}
	if len(bundle.assets) == 0 {
		return bundle, errors.New("播放列表没有可下载的媒体")
	}
	return bundle, nil
}
