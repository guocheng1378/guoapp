package core

import "testing"

// CDN 证书不匹配时降级到 http（2026-11-29）。
// 实测网宿对 chw.ycblhs.com 返回 default.chinanetcenter.com 的默认证书，
// SAN 里没有该域名，https 握手必然失败；同地址 http 明文 200 正常。
func TestHTTPFallbackAddress(t *testing.T) {
	cases := []struct{ in, want string }{
		{"https://chw.ycblhs.com/vod/m3u8/2/a/output_00004.ts", "http://chw.ycblhs.com/vod/m3u8/2/a/output_00004.ts"},
		{"https://example.com:8443/a.ts?x=1", "http://example.com:8443/a.ts?x=1"},
		// 已经是 http：不降级（避免无意义重试）
		{"http://example.com/a.ts", ""},
		// 非 http(s) 协议：不降级
		{"file:///tmp/a.ts", ""},
		{"", ""},
		{"://bad", ""},
	}
	for _, c := range cases {
		if got := httpFallbackAddress(c.in); got != c.want {
			t.Fatalf("httpFallbackAddress(%q) = %q，期望 %q", c.in, got, c.want)
		}
	}
}
