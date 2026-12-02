package core

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// L2 契约测试：锁定 host.fetchPlaylist 的对外行为。P0（推广识别下沉为可选
// 校验参数）会触碰这条路径，改动前后这些用例必须逐字不变——默认路径（不传
// validate）的行为由本文件钉死，任何「顺手优化」都算破坏契约。
//
// 用法：模块侧经一个探针脚本调用 host.fetchPlaylist，把结果或异常原样带回，
// 断言在 Go 侧完成；HTTP 行为用 httptest 桩站模拟，全程离线。

// playlistProbe 起一个最小模块运行时，probe 入参原样转发给 host.fetchPlaylist。
func playlistProbe(t *testing.T, server *httptest.Server) *jsModuleRuntime {
	t.Helper()
	d := &Downloader{client: server.Client()}
	manifest := JSModuleManifest{ID: "playlisttest", Name: "播放列表测试", Version: "1.0.0", API: 1}
	runtime, err := newJSModuleRuntime(d, manifest, `
		module.exports = {
			// runtime.call 把 Go 侧参数按 JSON 传入：字符串参数先解析成对象。
			probe: function (arg) { return host.fetchPlaylist(typeof arg === 'string' ? JSON.parse(arg) : arg); }
		};
	`)
	if err != nil {
		t.Fatalf("模块运行时加载失败: %v", err)
	}
	return runtime
}

// playlistStub 起一个按路径返回固定内容的桩站；记录收到的 Referer 供断言。
func playlistStub(t *testing.T, handler http.HandlerFunc) (*httptest.Server, *[]string) {
	t.Helper()
	referers := &[]string{}
	mux := http.NewServeMux()
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		*referers = append(*referers, r.Header.Get("Referer"))
		handler(w, r)
	})
	server := httptest.NewServer(mux)
	t.Cleanup(server.Close)
	return server, referers
}

const playlistOK = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nhttps://cdn.example/seg1.ts\n#EXTINF:6.0,\nhttps://cdn.example/seg2.ts\n#EXT-X-ENDLIST\n"

func TestFetchPlaylistContract(t *testing.T) {
	cases := []struct {
		name      string
		handler   http.HandlerFunc
		arg       string // 传给 host.fetchPlaylist 的 JSON 字面量（%s 为桩站地址）
		wantURL   string // 期望返回的最终地址（空串表示只断言 playlist）
		wantInURL string // 最终地址需包含的片段（重定向场景）
		wantErr   string // 期望错误信息片段；空串表示应成功
	}{
		{
			name:    "有效播放列表原样返回",
			handler: func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte(playlistOK)) },
			arg:     `{"url": "%s/vid/a.m3u8"}`,
			wantURL: "%s/vid/a.m3u8",
		},
		{
			name: "跟随重定向并返回最终地址",
			handler: func(w http.ResponseWriter, r *http.Request) {
				if r.URL.Path == "/vid/a.m3u8" {
					http.Redirect(w, r, "/cdn/final.m3u8", http.StatusFound)
					return
				}
				_, _ = w.Write([]byte(playlistOK))
			},
			arg:       `{"url": "%s/vid/a.m3u8"}`,
			wantInURL: "/cdn/final.m3u8",
		},
		{
			name:    "非 m3u8 响应报链接失效",
			handler: func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte("<html>blocked</html>")) },
			arg:     `{"url": "%s/vid/a.m3u8"}`,
			wantErr: "站源未返回有效的播放列表",
		},
		{
			name:    "5005 信封报会话失效",
			handler: func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte(`{"code":"5005","msg":"expired"}`)) },
			arg:     `{"url": "%s/vid/a.m3u8"}`,
			wantErr: "播放会话已失效",
		},
		{
			name:    "HTTP 错误状态报错",
			handler: func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(http.StatusForbidden) },
			arg:     `{"url": "%s/vid/a.m3u8"}`,
			wantErr: "403",
		},
		{
			name:    "缺少 url 报参数错误",
			handler: func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte(playlistOK)) },
			arg:     `{"referer": "https://ref.example/"}`,
			wantErr: "缺少 url",
		},
		{
			name:    "非 HTTP 地址报地址无效",
			handler: func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte(playlistOK)) },
			arg:     `{"url": "ftp://cdn.example/a.m3u8"}`,
			wantErr: "播放列表地址无效",
		},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			server, _ := playlistStub(t, tc.handler)
			runtime := playlistProbe(t, server)
			arg := strings.ReplaceAll(tc.arg, "%s", server.URL)
			var result struct {
				Playlist string `json:"playlist"`
				URL      string `json:"url"`
			}
			err := runtime.call(nil, nil, "probe", &result, arg)
			if tc.wantErr != "" {
				if err == nil || !strings.Contains(err.Error(), tc.wantErr) {
					t.Fatalf("期望错误含 %q，实际 %v", tc.wantErr, err)
				}
				return
			}
			if err != nil {
				t.Fatalf("不应报错: %v", err)
			}
			if !strings.HasPrefix(result.Playlist, "#EXTM3U") {
				t.Fatalf("播放列表内容错误: %q", result.Playlist)
			}
			if tc.wantURL != "" && result.URL != strings.ReplaceAll(tc.wantURL, "%s", server.URL) {
				t.Fatalf("最终地址错误: %q", result.URL)
			}
			if tc.wantInURL != "" && !strings.Contains(result.URL, tc.wantInURL) {
				t.Fatalf("最终地址应含 %q: %q", tc.wantInURL, result.URL)
			}
		})
	}
}

// Referer 透传是防盗链站点的生命线：模块显式传入的 referer 必须原样到达桩站。
func TestFetchPlaylistPassesReferer(t *testing.T) {
	server, referers := playlistStub(t, func(w http.ResponseWriter, r *http.Request) {
		_, _ = w.Write([]byte(playlistOK))
	})
	runtime := playlistProbe(t, server)
	var result struct {
		Playlist string `json:"playlist"`
		URL      string `json:"url"`
	}
	if err := runtime.call(nil, nil, "probe", &result,
		`{"url": "`+server.URL+`/vid/a.m3u8", "referer": "https://ref.example/"}`); err != nil {
		t.Fatalf("不应报错: %v", err)
	}
	if len(*referers) != 1 || (*referers)[0] != "https://ref.example/" {
		t.Fatalf("Referer 未透传: %v", *referers)
	}
}

// P0 可选校验的纯函数语义：与 cloudfront 模块 isPromoPlaylist 同构
// （特征路径命中 + 段数下限，主清单豁免，段数为 0 不判）。
func TestPlaylistValidationIssue(t *testing.T) {
	playlist := func(segments int, master bool) string {
		var builder strings.Builder
		builder.WriteString("#EXTM3U\n")
		if master {
			builder.WriteString("#EXT-X-STREAM-INF:BANDWIDTH=2000000\nhttps://cdn.example/master.m3u8\n")
		}
		for i := 0; i < segments; i++ {
			builder.WriteString("#EXTINF:6.0,\n")
			builder.WriteString("https://cdn.example/seg" + strings.Repeat("x", i) + ".ts\n")
		}
		builder.WriteString("#EXT-X-ENDLIST\n")
		return builder.String()
	}
	cases := []struct {
		name      string
		playlist  string
		minSegs   int
		patterns  []string
		wantIssue string // 空串表示通过
	}{
		{"零值参数不校验", playlist(1, false), 0, nil, ""},
		{"正片段数充足通过", playlist(70, false), 5, nil, ""},
		{"推广段数低于下限", playlist(3, false), 5, nil, "分段数 3 低于下限 5，疑似推广/兜底内容"},
		{"主清单豁免段数规则", playlist(1, true), 5, nil, ""},
		{"段数为零不判推广", "#EXTM3U\n#EXT-X-ENDLIST\n", 5, nil, ""},
		{"特征路径命中", "#EXTM3U\n#EXTINF:6.0,\nhttps://promo.example/bktadminup/seg1.ts\n#EXT-X-ENDLIST\n", 0, []string{"bktadminup"}, `命中推广特征 "bktadminup"`},
		{"特征未命中通过", playlist(70, false), 0, []string{"bktappupdata"}, ""},
		{"空播放列表直接通过", "", 5, []string{"bktadminup"}, ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := playlistValidationIssue(tc.playlist, jsPlaylistValidation{MinSegments: tc.minSegs, PromoPatterns: tc.patterns})
			if got != tc.wantIssue {
				t.Fatalf("校验结果 = %q，期望 %q", got, tc.wantIssue)
			}
		})
	}
}

// 端到端：模块传 validate 后，推广播放列表报「校验未通过」，正片照常返回；
// 不传 validate 的同一条推广列表照单全收（默认路径零变化）。
func TestFetchPlaylistOptionalValidation(t *testing.T) {
	promo := "#EXTM3U\n#EXTINF:6.0,\nhttps://promo.example/bktadminup/seg1.ts\n#EXT-X-ENDLIST\n"
	server, _ := playlistStub(t, func(w http.ResponseWriter, r *http.Request) {
		_, _ = w.Write([]byte(promo))
	})
	runtime := playlistProbe(t, server)
	var result struct {
		Playlist string `json:"playlist"`
		URL      string `json:"url"`
	}
	// 传 validate：判推广，模块可捕获后换线。
	err := runtime.call(nil, nil, "probe", &result,
		`{"url": "`+server.URL+`/vid/a.m3u8", "validate": {"minSegments": 5, "promoPatterns": ["bktadminup"]}}`)
	if err == nil || !strings.Contains(err.Error(), "播放列表校验未通过") || !strings.Contains(err.Error(), "bktadminup") {
		t.Fatalf("应报校验未通过，实际 %v", err)
	}
	// 不传 validate：与历史行为一致，照单全收。
	if err := runtime.call(nil, nil, "probe", &result, `{"url": "`+server.URL+`/vid/a.m3u8"}`); err != nil {
		t.Fatalf("默认路径不应报错: %v", err)
	}
	if !strings.Contains(result.Playlist, "bktadminup") {
		t.Fatalf("默认路径应原样返回播放列表: %q", result.Playlist)
	}
}
