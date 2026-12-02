package core

import (
	"context"
	"strings"
	"testing"
)

// TestPlaybackReopensUnreachableLoopback 验证 iOS 挂起后本机取流监听自愈：
// 系统会把挂起应用的监听拆成死端口但不关描述符，表现为锁屏后换集必失败。
// 打开播放前先探活，探不通就当场换端口重建；已发布会话的播放链接继续
// 指向打开时的端口（origin 快照），新会话用新端口。
func TestPlaybackReopensUnreachableLoopback(t *testing.T) {
	engine, err := newNativeEngine(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	media := providerMedia{URL: "https://first.test/video.mp4", Referer: "https://first.test/", Quality: 1080}
	first, err := engine.nativeOpenPlayback(context.Background(), nativePlaybackChoices(media, 0))
	if err != nil {
		t.Fatalf("initial playback: %v", err)
	}
	defer engine.stream.server.Close()

	engine.stream.mu.Lock()
	engine.mu.Lock()
	streamToken := engine.playbacks[first.Session].streamSession
	engine.mu.Unlock()
	session := engine.stream.sessions[streamToken]
	oldAddress := engine.stream.address
	engine.stream.mu.Unlock()
	if session == nil || session.origin != oldAddress {
		t.Fatalf("session origin snapshot mismatch: %q vs %q", sessionOrigin(session), oldAddress)
	}

	// 模拟 iOS 挂起：关掉真实监听，端口从此拒绝连接（描述符还在但端口已死）。
	engine.stream.server.Close()

	second, err := engine.nativeOpenPlayback(context.Background(), nativePlaybackChoices(media, 0))
	if err != nil {
		t.Fatalf("reopening playback on dead listener: %v", err)
	}
	engine.stream.mu.Lock()
	engine.mu.Lock()
	streamToken = engine.playbacks[second.Session].streamSession
	engine.mu.Unlock()
	newAddress := engine.stream.address
	newSession := engine.stream.sessions[streamToken]
	engine.stream.mu.Unlock()
	if newAddress == oldAddress {
		t.Fatal("dead listener was not rebuilt on a new port")
	}
	if !strings.HasPrefix(second.URL, newAddress+"/") {
		t.Fatalf("new playback must use the rebuilt address: %s vs %s", second.URL, newAddress)
	}
	// 旧会话的播放链接保持打开时的端口，不会因换端口而中途失效。
	if sessionOrigin(session) != oldAddress {
		t.Fatalf("old session origin must stay on its open-time address: %q vs %q", sessionOrigin(session), oldAddress)
	}
	if newSession != nil && newSession.origin != newAddress {
		t.Fatalf("new session origin mismatch: %q vs %q", newSession.origin, newAddress)
	}
}

// sessionOrigin 读取会话快照的取流根地址（测试辅助，避免与业务锁纠缠）。
func sessionOrigin(session *nativeStreamSession) string {
	if session == nil {
		return ""
	}
	return session.origin
}
