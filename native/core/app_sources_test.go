package core

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

type sourceFixtureTransport func(*http.Request) (*http.Response, error)

func (transport sourceFixtureTransport) RoundTrip(request *http.Request) (*http.Response, error) {
	return transport(request)
}

func sourceFixtureResponse(request *http.Request, status int, body string) *http.Response {
	return &http.Response{StatusCode: status, Header: http.Header{}, Body: io.NopCloser(strings.NewReader(body)), ContentLength: int64(len(body)), Request: request}
}

func sourceFixtureDownloader(t *testing.T, transport sourceFixtureTransport) *Downloader {
	t.Helper()
	return &Downloader{cfg: Config{dataDir: t.TempDir(), Retries: 1, PageSize: 30, MaxPagesPerSort: 1},
		client: &http.Client{Transport: transport}, limiter: newRequestLimiter(3, 0), providerHosts: map[string]string{}}
}

func sourceFixtureEngine(t *testing.T, transport sourceFixtureTransport) *nativeEngine {
	t.Helper()
	engine, err := newNativeEngine(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(engine.downloads.close)
	engine.downloader.client.Transport = transport
	engine.downloader.limiter = newRequestLimiter(3, 0)
	engine.downloader.cfg.Retries = 1
	// 磁盘缓存改成懒加载后，测试要显式触发一次加载，
	// 才能像以前一样直接读 engine.catalogs / engine.sourceRecords。
	engine.ensureLoaded()
	return engine
}

func awaitSourceTask(t *testing.T, engine *nativeEngine, source string) nativeSourceStatus {
	t.Helper()
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		status := engine.sourceStatus(source)
		if !status.Running {
			return status
		}
		time.Sleep(time.Millisecond)
	}
	t.Fatal("source task did not finish")
	return nativeSourceStatus{}
}



func TestSourceJobsDeduplicateCancelAndRecoverAfterRestart(t *testing.T) {
	// 内置站源已全部改由在线 JS 模块分发，测试期不装配模块（见 TestMain）；
	// 任务语义改用自定义 maccms 源验证：其目录走 Go 内置实现与可替换的
	// 下载器客户端，夹具能拦到请求。
	t.Cleanup(clearCustomSources)
	if _, err := applyCustomSources([]any{
		customSourceEntry("custom-cccc3333", "任务测试源", "https://fixture.example.com"),
	}); err != nil {
		t.Fatal(err)
	}
	source := "custom-cccc3333"
	var calls atomic.Int32
	started := make(chan struct{})
	engine := sourceFixtureEngine(t, func(request *http.Request) (*http.Response, error) {
		if calls.Add(1) == 1 {
			close(started)
		}
		<-request.Context().Done()
		return nil, request.Context().Err()
	})
	engine.catalogs[source] = []nativeDrama{{ID: source + ":fixture", Source: source, Title: "已有缓存"}}
	if _, err := engine.startSourceTask(source, "update", nativeDrama{}); err != nil {
		t.Fatal(err)
	}
	<-started
	if _, err := engine.startSourceTask(source, "check", nativeDrama{}); err != nil {
		t.Fatal(err)
	}
	if calls.Load() != 1 || engine.sourceStatus(source).Operation != "update" {
		t.Fatal("duplicate request replaced the running task")
	}
	if count, _ := engine.workLease("", ""); count != 1 {
		t.Fatal("background service cannot see source work")
	}
	engine.cancelSourceTask(source)
	status := awaitSourceTask(t, engine, source)
	if status.Count != 1 || status.Stage != "已停止" {
		t.Fatal("cancel discarded cache or did not stop", status)
	}
	engine.changeSourceRecord(source, func(record *nativeSourceRecord) { record.Running = true })
	restored := &nativeEngine{directory: engine.directory}
	restored.loadSourceRecords()
	if record := restored.sourceRecords[source]; record.Running || record.Error == "" {
		t.Fatal("interrupted work stayed running")
	}
}

func TestSourceStaleMarkingTracksCatalogFailures(t *testing.T) {
	engine := sourceFixtureEngine(t, func(request *http.Request) (*http.Response, error) {
		return nil, errors.New("blocked")
	})
	source := sourceHuangguoAI
	engine.mu.Lock()
	// 连续 3 次目录失败：第 3 次起标记失联。
	for range staleSourceFailures - 1 {
		engine.trackSourceReachabilityLocked(source, "update", errors.New("站点不可达"))
	}
	if record := engine.sourceRecords[source]; record.Stale || record.CatalogFailures != staleSourceFailures-1 {
		t.Fatal("premature stale marking", record.CatalogFailures, record.Stale)
	}
	engine.trackSourceReachabilityLocked(source, "checkCatalog", errors.New("站点不可达"))
	if record := engine.sourceRecords[source]; !record.Stale || record.CatalogFailures != staleSourceFailures {
		t.Fatal("stale not marked after threshold", record.CatalogFailures, record.Stale)
	}
	// 成功一次即恢复：清零计数、解除标记。
	engine.trackSourceReachabilityLocked(source, "update", nil)
	if record := engine.sourceRecords[source]; record.Stale || record.CatalogFailures != 0 {
		t.Fatal("success did not clear stale marking", record.CatalogFailures, record.Stale)
	}
	// 用户取消不算失败：不递增计数。
	engine.trackSourceReachabilityLocked(source, "more", context.Canceled)
	if record := engine.sourceRecords[source]; record.CatalogFailures != 0 {
		t.Fatal("cancellation counted as failure", record.CatalogFailures)
	}
	// 非目录操作（补资料/检测连接）不反映站点活性：不计数。
	engine.trackSourceReachabilityLocked(source, "metadata", errors.New("详情页挂了"))
	engine.trackSourceReachabilityLocked(source, "check", errors.New("播放失败"))
	if record := engine.sourceRecords[source]; record.CatalogFailures != 0 || record.Stale {
		t.Fatal("non-catalog operation counted", record.CatalogFailures, record.Stale)
	}
	engine.mu.Unlock()
}

func TestSourceBackoffUsesRelativeTimeAndRetainsTypedError(t *testing.T) {
	backoff := &requestBackoff{host: "media.example.test", status: 403, until: time.Now().Add(time.Minute)}
	if !strings.Contains(backoff.Error(), "秒后") || strings.Contains(backoff.Error(), backoff.until.Format("15:04:05")) {
		t.Fatal("retry time depends on native timezone")
	}
	var restored *requestBackoff
	if !errors.As(publicError(fmt.Errorf("playlist: %w", backoff)), &restored) {
		t.Fatal("redaction discarded structured retry time")
	}
}

// fixtureHuangguoAICards generates huangguo-ai.com compatible HTML with <article class="o5-card"> blocks.
func fixtureHuangguoAICards(cards ...struct{ id, title, cover string }) string {
	var b strings.Builder
	b.WriteString("<html><body><div class='o5-grid'>")
	for _, c := range cards {
		fmt.Fprintf(&b, `<article class="o5-card"><a href="https://huangguo-ai.com/d/%s/" class="o5-card__poster"><img src="%s" alt="%s"/></a><div class="o5-card__body"><h3><a href="https://huangguo-ai.com/d/%s/" class="o5-card__title">%s</a></h3><span class="o5-card__ep">全</span></div></article>`,
			c.id, c.cover, c.title, c.id, c.title)
	}
	b.WriteString("</div></body></html>")
	return b.String()
}


// TestSourceStatusWatchdogReapsStuckTask 验证检测任务卡死超过看门狗时限后，
// 状态查询会强制收尾：任务槽释放、记录判超时失败、健康检查落为 failed，
// 用户可重试而不是永久转圈（2026-11-30 检测永久转圈修复的回归测试）。
func TestSourceStatusWatchdogReapsStuckTask(t *testing.T) {
	engine := sourceFixtureEngine(t, nil)
	source := "custom-watchdog-test"

	// 直接在引擎里布置一个「卡死」现场：任务槽占位 + 运行中记录，
	// StartedAt 拨回到超过看门狗时限之前。
	engine.mu.Lock()
	ctx, cancel := context.WithCancel(context.Background())
	engine.sourceTasks[source] = &nativeSourceTask{cancel: cancel}
	engine.sourceRecords[source] = nativeSourceRecord{
		Operation: "check",
		Running:   true,
		StartedAt: time.Now().Add(-sourceTaskWatchdog - time.Minute),
		Health:    &nativeSourceHealth{State: "checking"},
	}
	engine.mu.Unlock()

	status := engine.sourceStatus(source)
	if status.Running {
		t.Fatal("看门狗未收尾卡死任务：状态仍在运行")
	}
	if status.Stage != "已超时" || status.Error == "" {
		t.Fatalf("看门狗未判超时失败：stage=%q error=%q", status.Stage, status.Error)
	}
	if status.Health == nil || status.Health.State != "failed" ||
		len(status.Health.Steps) == 0 ||
		status.Health.Steps[len(status.Health.Steps)-1].Name != "看门狗" {
		t.Fatalf("健康检查未落为看门狗失败：%+v", status.Health)
	}
	engine.mu.Lock()
	_, slotLeft := engine.sourceTasks[source]
	engine.mu.Unlock()
	if slotLeft {
		t.Fatal("看门狗未释放任务槽")
	}
	select {
	case <-ctx.Done():
	default:
		cancel() // 兜底，避免泄漏
		t.Fatal("看门狗未取消卡死任务的 ctx")
	}
}
