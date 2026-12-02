package core

import (
	"context"
	"testing"
	"time"
)

// CGO 调用无法被 Dart 侧 isolate 的 kill 打断：release 可能永不执行。
// 这里锁死「槽位超龄必须回收」，否则漏满 concurrency 后所有源都不能播。
func TestExpiredSlotIsReclaimed(t *testing.T) {
	limiter := newRequestLimiter(1, 0)
	background := context.Background()

	leaked := limiterLeaseTestRequest(t, "https://slot.example.test/a", background)
	// 故意不 release：模拟 Dart 侧超时 kill isolate、Go 侧调用仍在跑。
	if _, err := limiter.acquire(background, leaked); err != nil {
		t.Fatalf("首个请求排队失败: %v", err)
	}

	limiter.mu.Lock()
	active := limiter.active
	limiter.mu.Unlock()
	if active != 1 {
		t.Fatalf("active = %d，期望 1", active)
	}

	// 并发上限是 1 且槽位被占：此时新请求必然排队到超时。
	blocked := limiterLeaseTestRequest(t, "https://slot.example.test/b", background)
	blockedCtx, blockedCancel := context.WithTimeout(background, 300*time.Millisecond)
	defer blockedCancel()
	if _, err := limiter.acquire(blockedCtx, blocked); err == nil {
		t.Fatal("槽位被占用时新请求不应立即放行，用例前提不成立")
	}

	// 把槽位放行时刻拨到超过 slotLease 之前，模拟长时间遗弃。
	limiter.mu.Lock()
	for lease := range limiter.leaseTokens {
		limiter.leaseTokens[lease].since = time.Now().Add(-2 * slotLease)
	}
	limiter.mu.Unlock()

	next := limiterLeaseTestRequest(t, "https://slot.example.test/c", background)
	nextCtx, nextCancel := context.WithTimeout(background, time.Second)
	defer nextCancel()
	release, err := limiter.acquire(nextCtx, next)
	if err != nil {
		t.Fatalf("槽位超龄后仍未回收: %v", err)
	}
	release()
}

// 被超龄回收的槽位，旧 release 迟到时不能再扣一次 active（否则并发额度会虚高）。
func TestStaleReleaseAfterReclaimDoesNotDoubleCount(t *testing.T) {
	limiter := newRequestLimiter(2, 0)
	background := context.Background()

	first := limiterLeaseTestRequest(t, "https://dbl.example.test/a", background)
	staleRelease, err := limiter.acquire(background, first)
	if err != nil {
		t.Fatalf("首个请求排队失败: %v", err)
	}

	limiter.mu.Lock()
	for lease := range limiter.leaseTokens {
		limiter.leaseTokens[lease].since = time.Now().Add(-2 * slotLease)
	}
	limiter.mu.Unlock()

	second := limiterLeaseTestRequest(t, "https://dbl.example.test/b", background)
	secondCtx, secondCancel := context.WithTimeout(background, time.Second)
	defer secondCancel()
	freshRelease, err := limiter.acquire(secondCtx, second)
	if err != nil {
		t.Fatalf("槽位回收后仍拿不到名额: %v", err)
	}

	staleRelease()

	limiter.mu.Lock()
	active := limiter.active
	limiter.mu.Unlock()
	if active != 1 {
		t.Fatalf("active = %d，期望 1（迟到的旧释放不应重复扣减）", active)
	}
	freshRelease()
}
