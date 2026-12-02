package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖 app_stream_diagnostics.go 诊断纯函数集群。
// nativeLog/nativeLogError 是服务器方法（依赖 downloader 记录器），
// nativeDiagnosticBody 是 io 包装，按范围跳过；mime.ParseMediaType 仅在
// 跳过路径使用，不导出。

import (
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
)

// PortStreamID 是 nativeStreamID 的录制包装。
func PortStreamID(value string) string {
	return nativeStreamID(value)
}

// PortStreamTarget 是 nativeStreamTarget 的录制包装：
// 二元组以 JSON {"host":...,"path":...} 表达（Go json.Marshal 转义口径）。
func PortStreamTarget(address string) string {
	host, path := nativeStreamTarget(address)
	out, _ := json.Marshal(struct {
		Host string
		Path string
	}{host, path})
	return string(out)
}

// streamTimeoutErr 实现 net.Error 的 Timeout 语义（供分类分支测试；
// 真实超时错误如 os.ErrDeadlineExceeded 包装后同样走该分支）。
type streamTimeoutErr struct{}

func (streamTimeoutErr) Error() string   { return "timeout" }
func (streamTimeoutErr) Timeout() bool   { return true }
func (streamTimeoutErr) Temporary() bool { return false }

// PortStreamError 是 nativeStreamError 的录制包装：入参选择预置错误类型，
// 用真实 Go 错误值走 errors.Is/As 分类链（含 %w 包装变体验证解包顺序）。
func PortStreamError(kind string) string {
	var err error
	switch kind {
	case "nil":
		return nativeStreamError(nil)
	case "canceled":
		err = context.Canceled
	case "deadline":
		err = context.DeadlineExceeded
	case "tls":
		err = &tls.CertificateVerificationError{}
	case "dns":
		err = &net.DNSError{}
	case "dial":
		err = &net.OpError{Op: "dial"}
	case "op_read":
		err = &net.OpError{Op: "read"}
	case "timeout":
		err = streamTimeoutErr{}
	case "unexpected_eof":
		err = io.ErrUnexpectedEOF
	case "io":
		err = errors.New("boom")
	case "wrapped_canceled":
		err = fmt.Errorf("read body: %w", context.Canceled)
	case "wrapped_tls":
		err = fmt.Errorf("dial: %w", &tls.CertificateVerificationError{})
	case "wrapped_dns":
		err = fmt.Errorf("lookup: %w", &net.DNSError{})
	case "wrapped_timeout":
		err = fmt.Errorf("read: %w", streamTimeoutErr{})
	case "wrapped_eof":
		err = fmt.Errorf("stream: %w", io.ErrUnexpectedEOF)
	default:
		err = errors.New(kind)
	}
	return nativeStreamError(err)
}

// PortPlaylistKind 是 nativePlaylistKind 的录制包装。
func PortPlaylistKind(body string) string {
	return nativePlaylistKind(body)
}
