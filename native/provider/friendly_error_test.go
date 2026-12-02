package provider

import (
	"errors"
	"fmt"
	"net"
	"net/url"
	"testing"
)

func TestFriendlyErrorTranslatesNetworkFailures(t *testing.T) {
	cases := []struct {
		name string
		err  error
		want string
	}{
		{
			name: "域名解析失败",
			err:  &url.Error{Op: "Get", URL: "https://example.com/a.m3u8", Err: &net.DNSError{Err: "no such host", Name: "example.com"}},
			want: "域名无法解析，站点可能已更换地址或下线",
		},
		{
			name: "HTTP2 响应头超时",
			err:  errors.New(`Get "https://play.example.com/hls/index.m3u8": http2: timeout awaiting response headers`),
			want: "连接超时，站点响应缓慢或不可达",
		},
		{
			name: "连接被拒",
			err:  errors.New(`Get "https://example.com": dial tcp 1.2.3.4:443: connect: connection refused`),
			want: "站点拒绝连接，服务可能已下线",
		},
		{
			name: "上下文超时",
			err:  errors.New("context deadline exceeded"),
			want: "连接超时，站点响应缓慢或不可达",
		},
		{
			name: "连接重置",
			err:  errors.New("read tcp 1.2.3.4:5->5.6.7.8:443: connection reset by peer"),
			want: "连接被站点重置，请稍后重试",
		},
		{
			name: "证书异常",
			err:  errors.New("tls: failed to verify certificate: x509: certificate has expired"),
			want: "安全连接验证失败，站点证书异常",
		},
		{
			name: "连接中断",
			err:  errors.New("unexpected EOF"),
			want: "连接被中断，请稍后重试",
		},
	}
	for _, item := range cases {
		if got := FriendlyError(item.err); got != item.want {
			t.Errorf("%s: FriendlyError() = %q, want %q", item.name, got, item.want)
		}
	}
}

func TestFriendlyErrorKeepsUnknownTextRedacted(t *testing.T) {
	// 识别不了的错误保留原文，便于反馈排查；但其中的 URL 查询串必须脱敏。
	err := fmt.Errorf("站源自定义失败：https://example.com/api?token=secret&x=1")
	want := "站源自定义失败：https://example.com/api?[redacted]"
	if got := FriendlyError(err); got != want {
		t.Errorf("FriendlyError() = %q, want %q", got, want)
	}
}

func TestFriendlyErrorNil(t *testing.T) {
	if got := FriendlyError(nil); got != "" {
		t.Errorf("FriendlyError(nil) = %q, want empty", got)
	}
}
