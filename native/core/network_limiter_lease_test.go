package core

import (
	"context"
	"net/http"
	"testing"
	"time"
)

// 「点一个不能播的源，整个软件所有源都不能播」的三个独立成因，各锁一条用例。
//
// 成因一：gate 原先按 source 分组，而 cloudfront 模块把 4 个 CloudFront 域名
// （黄果旧版 / 黄果视频 / 黄果AI / 剧果共用）全部登记成同一个 source，
// 于是它们共用同一个 gate，任一域名卡住就把整个 source 占死。
//
// 成因二：gate 只在 response.Body.Close() 时释放。任何一条调用路径漏关 Body
// （或读一半放弃），该 source 的 gate 就永久 busy，后续请求全部排队到超时。
//
// 成因三：被租约抢占后，旧请求迟到的释放不能把新持有者的 gate 清掉。
func limiterLeaseTestRequest(t *testing.T, url string, ctx context.Context) *http.Request {
	t.Helper()
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		t.Fatal(err)
	}
	return request
}

// limiterTestGateFor 取出某个 host 对应的 gate（gate 键形如 source|host）。
func limiterTestGateFor(t *testing.T, limiter *requestLimiter, host string) *requestGate {
	t.Helper()
	limiter.mu.Lock()
	defer limiter.mu.Unlock()
	for key, gate := range limiter.gates {
		if key == host || len(key) > len(host) && key[len(key)-len(host):] == host {
			return gate
		}
	}
	t.Fatalf("没有找到 host=%s 的 gate", host)
	return nil
}

func TestCloudfrontHostsDoNotShareGate(t *testing.T) {
	limiter := newRequestLimiter(3, 0)
	background := context.Background()
	first := limiterLeaseTestRequest(t, "https://d2pypzndaqisk.cloudfront.net/api/catalog", background)
	second := limiterLeaseTestRequest(t, "https://dr6skssi3nxbk.cloudfront.net/api/catalog", background)

	releaseFirst, err := limiter.acquire(background, first)
	if err != nil {
		t.Fatalf("首个 cloudfront 域名排队失败: %v", err)
	}
	defer releaseFirst()

	// 若两个域名共用 gate，这里会一直阻塞到 ctx 超时。
	waitCtx, cancel := context.WithTimeout(background, 500*time.Millisecond)
	defer cancel()
	releaseSecond, err := limiter.acquire(waitCtx, second)
	if err != nil {
		t.Fatalf("同 CDN 下另一个域名被前一个域名的 gate 阻塞: %v", err)
	}
	releaseSecond()
}

func TestGateLeaseRecoversFromLeakedBody(t *testing.T) {
	limiter := newRequestLimiter(3, 0)
	background := context.Background()
	leaked := limiterLeaseTestRequest(t, "https://leak.example.test/api/catalog", background)

	// 故意不调用 release：等价于某条路径拿到响应却没关 Body。
	if _, err := limiter.acquire(background, leaked); err != nil {
		t.Fatalf("首个请求排队失败: %v", err)
	}

	gate := limiterTestGateFor(t, limiter, "leak.example.test")
	limiter.mu.Lock()
	if !gate.busy {
		limiter.mu.Unlock()
		t.Fatal("gate 未按预期被占用，用例前提不成立")
	}
	// 把租约起点拨到超过 gateLease 之前，模拟长时间泄漏。
	gate.heldSince = time.Now().Add(-2 * gateLease)
	limiter.mu.Unlock()

	next := limiterLeaseTestRequest(t, "https://leak.example.test/api/catalog2", background)
	waitCtx, cancel := context.WithTimeout(background, time.Second)
	defer cancel()
	release, err := limiter.acquire(waitCtx, next)
	if err != nil {
		t.Fatalf("gate 泄漏超过租约后仍未兜底放行: %v", err)
	}
	release()
}

// 被租约抢占的旧请求迟到释放时，只能扣并发，不能把新持有者的 gate 清掉。
func TestStaleReleaseKeepsNewGateOwner(t *testing.T) {
	limiter := newRequestLimiter(3, 0)
	background := context.Background()
	first := limiterLeaseTestRequest(t, "https://stale.example.test/a", background)
	staleRelease, err := limiter.acquire(background, first)
	if err != nil {
		t.Fatalf("首个请求排队失败: %v", err)
	}

	gate := limiterTestGateFor(t, limiter, "stale.example.test")
	limiter.mu.Lock()
	gate.heldSince = time.Now().Add(-2 * gateLease)
	limiter.mu.Unlock()

	second := limiterLeaseTestRequest(t, "https://stale.example.test/b", background)
	waitCtx, cancel := context.WithTimeout(background, time.Second)
	defer cancel()
	freshRelease, err := limiter.acquire(waitCtx, second)
	if err != nil {
		t.Fatalf("租约抢占失败: %v", err)
	}

	staleRelease()
	limiter.mu.Lock()
	busy := gate.busy
	limiter.mu.Unlock()
	if !busy {
		t.Fatal("迟到的旧释放把新持有者的 gate 清掉了，同域名会被并发打爆")
	}
	freshRelease()
}
