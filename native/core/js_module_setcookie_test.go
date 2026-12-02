package core

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

// 探针脚本：把 host.fetch / host.fetchText 返回的 Set-Cookie 原样回传，
// 便于在 Go 侧断言其类型与内容。
const jsSetCookieProbeScript = `
module.exports = {
	probeFetch: function (options) {
		var r = host.fetch(options);
		return { status: r.status, setCookie: r.headers["Set-Cookie"] };
	},
	probeFetchText: function (options) {
		var r = host.fetchText(options);
		return { status: r.status, setCookie: r.headers["Set-Cookie"] };
	}
};
`

func newSetCookieProbeRuntime(t *testing.T, d *Downloader) *jsModuleRuntime {
	t.Helper()
	manifest := JSModuleManifest{ID: "cookieprobe", Name: "Cookie探针", Version: "1.0.0", API: 1}
	runtime, err := newJSModuleRuntime(d, manifest, jsSetCookieProbeScript)
	if err != nil {
		t.Fatalf("runtime load: %v", err)
	}
	return runtime
}

// newSetCookieServer 起一个返回 3 条 Set-Cookie 的桩服务（模拟剧果播放
// 响应的 CloudFront 三件套签名 Cookie）。
func newSetCookieServer(t *testing.T) *httptest.Server {
	t.Helper()
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Add("Set-Cookie", "CloudFront-Policy=policy-value; Path=/")
		w.Header().Add("Set-Cookie", "CloudFront-Signature=sig-value; Path=/")
		w.Header().Add("Set-Cookie", "CloudFront-Key-Pair-Id=key-value; Path=/")
		_, _ = w.Write([]byte(`{"ok":true}`))
	}))
	t.Cleanup(server.Close)
	return server
}

// TestHostFetchSetCookieArray 回归：剧果模块按果果语义以数组读取
// headers["Set-Cookie"]；宿主曾用换行拼接成字符串，导致 Array.isArray
// 判定失败、签名凭证全部丢失（表现为「剧果未返回完整的媒体凭证」）。
func TestHostFetchSetCookieArray(t *testing.T) {
	server := newSetCookieServer(t)
	d := &Downloader{client: server.Client()}
	runtime := newSetCookieProbeRuntime(t, d)

	var result map[string]any
	if err := runtime.call(nil, nil, "probeFetch", &result, map[string]any{"url": server.URL + "/play/1"}); err != nil {
		t.Fatalf("probeFetch call: %v", err)
	}
	cookies, ok := result["setCookie"].([]any)
	if !ok {
		t.Fatalf("host.fetch 的 Set-Cookie 应为数组，实际 %T", result["setCookie"])
	}
	if len(cookies) != 3 {
		t.Fatalf("Set-Cookie 应有 3 条，实际 %d: %v", len(cookies), cookies)
	}
	if cookies[0] != "CloudFront-Policy=policy-value; Path=/" {
		t.Fatalf("首条 Cookie 不符: %v", cookies[0])
	}
}

// TestHostFetchTextSetCookieArray 与 host.fetch 同口径：fetchText 的
// Set-Cookie 同样保留数组语义。
func TestHostFetchTextSetCookieArray(t *testing.T) {
	server := newSetCookieServer(t)
	d := &Downloader{client: server.Client()}
	runtime := newSetCookieProbeRuntime(t, d)

	var result map[string]any
	if err := runtime.call(nil, nil, "probeFetchText", &result, map[string]any{"url": server.URL + "/play/1"}); err != nil {
		t.Fatalf("probeFetchText call: %v", err)
	}
	cookies, ok := result["setCookie"].([]any)
	if !ok {
		t.Fatalf("host.fetchText 的 Set-Cookie 应为数组，实际 %T", result["setCookie"])
	}
	if len(cookies) != 3 {
		t.Fatalf("Set-Cookie 应有 3 条，实际 %d: %v", len(cookies), cookies)
	}
}