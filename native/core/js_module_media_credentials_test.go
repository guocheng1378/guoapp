package core

import (
	"testing"
	"time"

	"duanjuapp/native/provider"
)

// 模块 resolveMedia 返回的播放凭证必须贯通整条转换链：
// jsModuleMedia → provider.Media → providerMedia（core）。
// 此前链上任一环都没承载凭证字段，签名 Cookie 被整个丢掉——检测步与
// 播放会话取分型列表/分片时无 Cookie 可附，被防盗链 CDN 判 403 MissingKey
// （剧果实测复现）。本测试钉住每一环的映射，防止再被「顺手」删掉。
func TestJSModuleMediaCredentialsSurviveConversion(t *testing.T) {
	expires := time.Now().Add(6 * time.Hour).UnixMilli()
	module := jsModuleMedia{
		URL:      "https://video.example.com/hls/1/master.m3u8",
		Referer:  "https://site.example/",
		Playlist: "#EXTM3U",
		Credentials: &jsModuleCredentials{
			Cookie:            "CloudFront-Policy=p; CloudFront-Signature=s; CloudFront-Key-Pair-Id=k",
			Origin:            "https://video.example.com",
			Referer:           "https://site.example/",
			UserAgent:         "ua/1",
			ExpiresMs:         expires,
			OmitFetchMetadata: true,
		},
		Variants: []jsModuleMedia{{
			URL: "https://video.example.com/hls/1/index.m3u8",
			Credentials: &jsModuleCredentials{
				Cookie: "CloudFront-Policy=v",
				Origin: "https://video.example.com",
			},
		}},
	}
	// 第一环：模块 JSON 结构 → 独立包 Media。
	packaged := module.providerMedia()
	if packaged.Credentials == nil || packaged.Credentials.Cookie == "" {
		t.Fatalf("独立包 Media 丢失凭证: %+v", packaged.Credentials)
	}
	if packaged.Variants[0].Credentials == nil || packaged.Variants[0].Credentials.Cookie != "CloudFront-Policy=v" {
		t.Fatalf("独立包分型丢失凭证: %+v", packaged.Variants[0].Credentials)
	}
	// 第二环：独立包 Media → core providerMedia。
	converted := providerMediaFromResolved(packaged)
	if converted.credentials == nil {
		t.Fatalf("core providerMedia 丢失凭证")
	}
	got := converted.credentials
	if got.cookie != module.Credentials.Cookie || got.origin != module.Credentials.Origin ||
		got.referer != module.Credentials.Referer || got.userAgent != module.Credentials.UserAgent {
		t.Fatalf("凭证字段映射不一致: %+v", got)
	}
	if !got.omitFetchMetadata {
		t.Fatalf("omitFetchMetadata 未透传")
	}
	if got.expires.IsZero() || !got.expires.Equal(time.UnixMilli(expires)) {
		t.Fatalf("过期时刻未透传: %v", got.expires)
	}
	if converted.Variants[0].credentials == nil || converted.Variants[0].credentials.cookie != "CloudFront-Policy=v" {
		t.Fatalf("core 分型丢失凭证")
	}
	// 无凭证的媒体不得凭空造出凭证（零值语义保持）。
	bare := providerMediaFromResolved(provider.Media{URL: "https://video.example.com/a.m3u8"})
	if bare.credentials != nil {
		t.Fatalf("无凭证媒体被附加了空凭证")
	}
}
