// mediaErrorBodySnippet 单测：锁定错误响应体摘要的提取语义——
// CDN 错误 XML 摘出可读文本；长页、二进制体、空体不摘录。
package core

import "testing"

func TestMediaErrorBodySnippet(t *testing.T) {
	cases := []struct {
		name string
		body string
		want string
	}{
		{
			name: "CloudFront 签名错误 XML 摘出 Message 文本",
			body: `<?xml version="1.0" encoding="UTF-8"?><Error><Code>MissingKey</Code><Message>Missing Key-Pair-Id query parameter or cookie value</Message></Error>`,
			want: "MissingKey Missing Key-Pair-Id query parameter or cookie value",
		},
		{
			name: "带换行缩进的 JSON 错误体正常摘录",
			body: "{\n  \"message\": \"剧集不存在\"\n}",
			want: "{ \"message\": \"剧集不存在\" }",
		},
		{name: "超长 HTML 页不摘录", body: string(make([]byte, 600)) + "<html></html>", want: ""},
		{name: "二进制体不摘录", body: "\x00\x01\x02", want: ""},
		{name: "空体不摘录", body: "", want: ""},
		{name: "纯文本原样保留并截断", body: "blocked by waf rule 1234567890 abcdefghij", want: "blocked by waf rule 1234567890 abcdefghij"},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			got := mediaErrorBodySnippet([]byte(c.body))
			if got != c.want {
				t.Fatalf("snippet = %q, want %q", got, c.want)
			}
		})
	}
}
