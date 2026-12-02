package core

import (
	rustNetlimit "rust-anything.local/portapi_netlimit_rs"
	"encoding/base64"
	"context"
	"fmt"
	"io"
	"net/http"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
)

type requestGate struct {
	busy      bool
	lastStart time.Time
	// heldSince/generation 用于「租约兜底」：gate 只在 response.Body.Close()
	// 时释放，任何一条调用路径漏关 Body（或读一半放弃）都会让该 source 的
	// gate 永久 busy，该域名后续所有请求全部排队到超时——用户侧看到的就是
	// 「点了一个坏源之后，整个软件都不能播」。超过 gateLease 仍未释放即视为
	// 泄漏，下一个请求直接抢占（generation 自增，旧 release 变成空操作）。
	heldSince  time.Time
	generation int
}

// gateLease 是单个 gate 占用的最长租约。目录请求 client 超时 45s、模块单次
// 调用上限 60s，留一倍余量：正常请求绝不会被误抢占。
const gateLease = 120 * time.Second

type requestBackoff struct {
	host   string
	until  time.Time
	status int
	reason string
}

func (backoff *requestBackoff) Error() string {
	reason := ""
	if backoff.reason != "" {
		reason = "：" + backoff.reason
	}
	seconds := max(1, int(time.Until(backoff.until).Seconds()+0.999))
	return fmt.Sprintf("%s HTTP %d%s，请在 %d 秒后重试", backoff.host, backoff.status, reason, seconds)
}

func catalogResponseBlockReason(response *http.Response, body []byte) string {
	// 已切 Rust（portapi-netlimit-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustNetlimit.PortCatalogResponseBlockReason(
		response.Header.Get("Cf-Mitigated"),
		base64.StdEncoding.EncodeToString(body),
	)
}

func (d *Downloader) catalogResponseError(request *http.Request, response *http.Response, body []byte) error {
	reason := catalogResponseBlockReason(response, body)
	if d.limiter != nil && reason != "" && response.StatusCode >= 200 && response.StatusCode < 300 {
		d.limiter.observeBlock(request, response)
	}

	host := strings.ToLower(request.URL.Hostname())
	if d.limiter != nil && (response.StatusCode == http.StatusForbidden || response.StatusCode == http.StatusTooManyRequests || reason != "") {
		d.limiter.mu.Lock()
		backoffs := d.limiter.backoffs
		if isolatedBackoff(request.Context()) &&
			!(response.StatusCode == http.StatusTooManyRequests && rateLimitBackoffShared(request.Context())) {
			backoffs = d.limiter.backgroundBackoffs
		}
		if previous := backoffs[host]; previous != nil && previous.status == response.StatusCode {
			updated := *previous
			if reason != "" {
				updated.reason = reason
			}
			backoffs[host] = &updated
			d.limiter.mu.Unlock()
			return &updated
		}
		d.limiter.mu.Unlock()
	}
	if reason != "" {
		return fmt.Errorf("%s HTTP %d：%s", host, response.StatusCode, reason)
	}
	// 4xx/5xx 且无已知拦截特征时附响应体摘要：CDN 风控页与 CloudFront 的
	// 「Missing Key-Pair-Id」签名错误都返回 403，正文一眼可辨，检测页据此
	// 区分「播放凭证没带到」和「IP 被风控」，不再只给一个裸状态码。
	if snippet := mediaErrorBodySnippet(body); snippet != "" {
		return fmt.Errorf("%s HTTP %d：%s", host, response.StatusCode, snippet)
	}
	return fmt.Errorf("%s HTTP %d", host, response.StatusCode)
}

// mediaErrorTagPattern 匹配 XML/HTML 标签，用于提取错误正文的可读文本。
var mediaErrorTagPattern = regexp.MustCompile(`<[^>]*>`)

// mediaErrorBodySnippet 提取错误响应体开头的可读摘要：仅收短小正文
// （CDN 错误 XML/JSON 常见形态），长 HTML 页与二进制体不摘录，避免噪音。
func mediaErrorBodySnippet(body []byte) string {
	if len(body) == 0 || len(body) > 512 {
		return ""
	}
	text := strings.TrimSpace(string(body))
	if text == "" {
		return ""
	}
	for _, r := range text {
		// 允许常见空白控制符（JSON 换行/缩进），其余控制字符视为二进制体。
		if r < 0x20 && r != '\t' && r != '\n' && r != '\r' {
			return ""
		}
		if r == 0x7f {
			return ""
		}
	}
	stripped := strings.Join(strings.Fields(mediaErrorTagPattern.ReplaceAllString(text, " ")), " ")
	if stripped == "" {
		return ""
	}
	if len(stripped) > 120 {
		stripped = stripped[:120]
	}
	return stripped
}

type requestLimiter struct {
	concurrency        int
	active             int
	foregroundWaiting  int
	lastForeground     time.Time
	interval           time.Duration
	mu                 sync.Mutex
	gates              map[string]*requestGate
	sourceLast         map[string]time.Time
	backoffs           map[string]*requestBackoff
	backgroundBackoffs map[string]*requestBackoff
	blocks             map[string]*requestBlock
	changed            chan struct{}
	// leaseTokens 记录每个「已放行但尚未释放」的槽位。CGO 调用无法被中断：
	// Dart 侧 isolate 超时后被 kill，Go 里的请求仍在跑，release 可能永远不执行，
	// active 只增不减，漏满 concurrency 后所有源全部排队到超时。
	// 这里按槽位记录放行时刻与它占用的 gate，acquire 时回收超龄槽位。
	leaseTokens map[uint64]*requestLease
	leaseSeq    uint64
}

// requestLease 是一个并发槽位 + 它占用的 gate 的记录，用于超龄回收。
type requestLease struct {
	since     time.Time
	gateKey   string
	gate      *requestGate
	generation int
}

// slotLease 是单个并发槽位的最长占用。目录请求 client 超时 45s、模块单次调用
// 60s；CGO 被遗弃的调用超过这个时长仍未释放，就强制回收槽位。
const slotLease = 90 * time.Second

// slotReclaimTick 是排队等待者的最长单次睡眠：保证即使没有任何通知，也会
// 定期回到循环里执行超龄槽位回收，而不是一觉睡到 ctx 超时。
const slotReclaimTick = 5 * time.Second

// requestBlock 记录某域名的连续失败计数（达到阈值才触发 host 级暂停）。
type requestBlock struct {
	count int
	at    time.Time
}

type backgroundCatalogKey struct{}

// backgroundBackoffKey 标记「冷却隔离」车道：请求失败只记进自己的冷却表，
// 不污染前台冷却表。给详情后台预取用——预取的失败不该让用户点播同源剧时挨罚。
// 与 backgroundCatalogKey 的区别：本车道不让位给前台（低优先级会让预取被
// 滚屏时的封面请求饿死），仍正常排队，只隔离冷却表。
type backgroundBackoffKey struct{}

type probeBackoffSkipKey struct{}

// isolatedBackoff：请求失败是否只记进自己的冷却表。
//   - backgroundCatalogKey（预载/补齐/弹幕等纯后台）：记进后台表；
//   - backgroundBackoffKey（详情预取）：同样记进后台表；
//   - 其余（前台请求）：记进前台表。
func isolatedBackoff(ctx context.Context) bool {
	if v, _ := ctx.Value(backgroundBackoffKey{}).(bool); v {
		return true
	}
	v, _ := ctx.Value(backgroundCatalogKey{}).(bool)
	return v
}

// rateLimitBackoffShared：限流（429）是否要让前台一起冷却。
// 纯后台请求（预载/补齐/弹幕）遇 429 仍冷却所有人，避免继续加压；
// 详情预取只隔离自己的冷却——预取被限流不该把用户点播一起卡住。
func rateLimitBackoffShared(ctx context.Context) bool {
	if v, _ := ctx.Value(backgroundBackoffKey{}).(bool); v {
		return false
	}
	v, _ := ctx.Value(backgroundCatalogKey{}).(bool)
	return v
}

func withoutBackoffRecording(ctx context.Context) context.Context {
	return context.WithValue(ctx, probeBackoffSkipKey{}, true)
}

func newRequestLimiter(concurrency int, interval time.Duration) *requestLimiter {
	if concurrency < 1 {
		concurrency = 1
	}
	return &requestLimiter{concurrency: concurrency, interval: interval, gates: map[string]*requestGate{}, sourceLast: map[string]time.Time{}, leaseTokens: map[uint64]*requestLease{}, backoffs: map[string]*requestBackoff{}, backgroundBackoffs: map[string]*requestBackoff{}, changed: make(chan struct{})}
}

func (limiter *requestLimiter) notifyLocked() {
	close(limiter.changed)
	limiter.changed = make(chan struct{})
}

func (limiter *requestLimiter) acquire(ctx context.Context, request *http.Request) (func(), error) {
	background, _ := ctx.Value(backgroundCatalogKey{}).(bool)
	host := strings.ToLower(request.URL.Hostname())
	source := providerSourceForURL(request.URL.String())
	if source == "" {
		source = host
	}
	// 2026-11-29 修复「点一个不能播的源，整个软件所有源都不能播」：
	// gate 原先按 source 分组，于是同一个 source 下的所有 host 串行互斥。
	// 但 cloudfront 模块把 4 个 CloudFront 域名（黄果旧版 / 黄果视频 /
	// 黄果AI / 剧果共用）全部登记成 source="cloudfront"，任一域名卡住
	// （登录被限频退避、慢请求、读一半放弃）就把整个 source 的 gate 占死，
	// 其余域名全部排队到超时——表现就是点了个坏源之后全站播不了。
	// 改为 source|host：同一 host 仍串行（不放大对源站的压力），不同 host
	// 各自独立 gate；跨 host 的整体速率由下面的 source 级节流继续约束。
	gateKey := source + "|" + host
	limiter.mu.Lock()
	if !background {
		limiter.foregroundWaiting++
		defer func() {
			limiter.mu.Lock()
			limiter.foregroundWaiting--
			limiter.notifyLocked()
			limiter.mu.Unlock()
		}()
	}
	gate := limiter.gates[gateKey]
	if gate == nil {
		gate = &requestGate{}
		limiter.gates[gateKey] = gate
	}
	limiter.mu.Unlock()
	for {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		limiter.mu.Lock()
		if backoff := limiter.backoffs[host]; backoff != nil && time.Now().Before(backoff.until) {
			limiter.mu.Unlock()
			return nil, backoff
		}
		if backoff := limiter.backgroundBackoffs[host]; isolatedBackoff(ctx) && backoff != nil && time.Now().Before(backoff.until) {
			limiter.mu.Unlock()
			return nil, backoff
		}
		delay := time.Until(gate.lastStart.Add(limiter.interval))
		// gate 按 host 拆开后，同一 source 下的不同域名会各自独立放行。
		// 源站看到的仍是同一个来源，所以整体速率继续按 source 节流：
		// 该 source 下任一 host 刚发过请求，其余 host 也要等满 interval。
		if sourceDelay := time.Until(limiter.sourceLast[source].Add(limiter.interval)); sourceDelay > delay {
			delay = sourceDelay
		}
		if background {

			if idleDelay := time.Until(limiter.lastForeground.Add(limiter.interval)); idleDelay > delay {
				delay = idleDelay
			}
		}
		lowPriorityReady := !background || limiter.foregroundWaiting == 0 && limiter.active == 0
		// 回收超龄并发槽位：CGO 调用被 Dart 侧 isolate 遗弃后 release 永不执行，
		// 不回收就会把 concurrency 永久占满，之后所有源全部排队到超时
		// （用户侧：点了一个坏源后整个软件都不能播，只能重启）。
		limiter.reclaimExpiredSlotsLocked()
		// gate 租约过期（上一条请求的 Body 没关或读了一半就放弃）时抢占：
		// 否则一个漏关的坏请求会把该域名永久锁死，同域名后续请求全部排队超时。
		if gate.busy && !gate.heldSince.IsZero() && time.Since(gate.heldSince) > gateLease {
			gate.busy = false
			gate.heldSince = time.Time{}
			limiter.notifyLocked()
		}
		if lowPriorityReady && !gate.busy && limiter.active < limiter.concurrency && delay <= 0 {
			gate.busy = true
			gate.heldSince = time.Now()
			gate.generation++
			generation := gate.generation
			gate.lastStart = time.Now()
			limiter.sourceLast[source] = gate.lastStart
			limiter.active++
			limiter.leaseSeq++
			lease := limiter.leaseSeq
			limiter.leaseTokens[lease] = &requestLease{since: gate.lastStart, gateKey: gateKey, gate: gate, generation: generation}
			limiter.mu.Unlock()
			released := false
			release := func() {
				limiter.mu.Lock()
				defer limiter.mu.Unlock()
				if released {
					return
				}
				released = true
				// 槽位已被超龄回收：只清 token，不再重复扣 active。
				if _, stillLeased := limiter.leaseTokens[lease]; stillLeased {
					delete(limiter.leaseTokens, lease)
					limiter.active--
				}
				// 被租约抢占后旧请求才返回：不再动新持有者的 gate 状态。
				if gate.generation == generation {
					gate.busy = false
					gate.heldSince = time.Time{}
				}
				if !background {
					limiter.lastForeground = time.Now()
				}
				limiter.notifyLocked()
			}
			return release, nil
		}
		changed := limiter.changed
		limiter.mu.Unlock()
		// 等待期间也要能定期醒来回收超龄槽位：只靠 notifyLocked 不够——
		// 被遗弃的 CGO 调用不会触发任何通知，等待者会一直睡到 ctx 超时。
		wait := delay
		if wait <= 0 || wait > slotReclaimTick {
			wait = slotReclaimTick
		}
		timer := time.NewTimer(wait)
		select {
		case <-changed:
		case <-timer.C:
		case <-ctx.Done():
		}
		timer.Stop()
	}
}

// reclaimExpiredSlotsLocked 回收超龄的并发槽位（调用方必须已持有 limiter.mu）。
//
// 背景：Dart 侧每次原生调用都有超时，到点会 kill 掉 isolate；但 CGO 调用本身
// 无法被打断，Go 里的请求还在继续跑，response.Body.Close() 可能永远不执行。
// 于是 release 不触发、limiter.active 只增不减，漏满 concurrency（3）之后
// 任何源的请求都拿不到槽位，只能排队到 ctx 超时——表现为「点了一个不能播的
// 源之后，整个软件所有源都不能播，重启才好」。
//
// 这里按槽位放行时刻回收：超过 slotLease 仍未释放即视为被遗弃，强制归还名额。
// 旧 release 迟到时靠 leaseTokens 是否仍在来避免重复扣减。
func (limiter *requestLimiter) reclaimExpiredSlotsLocked() {
	if len(limiter.leaseTokens) == 0 {
		return
	}
	now := time.Now()
	reclaimed := false
	for lease, token := range limiter.leaseTokens {
		if token == nil || now.Sub(token.since) <= slotLease {
			continue
		}
		delete(limiter.leaseTokens, lease)
		if limiter.active > 0 {
			limiter.active--
		}
		// 一并释放它占着的 gate：否则槽位回来了，同域名的请求仍会被
		// gateLease（120s）挡住，用户侧依旧是「这个源一直转圈」。
		if token.gate != nil && token.gate.generation == token.generation {
			token.gate.busy = false
			token.gate.heldSince = time.Time{}
		}
		reclaimed = true
	}
	if reclaimed {
		limiter.notifyLocked()
	}
}

func (limiter *requestLimiter) observe(request *http.Request, response *http.Response) {
	if request.Context().Value(probeBackoffSkipKey{}) != nil {
		return
	}
	if response.StatusCode != http.StatusForbidden && response.StatusCode != http.StatusTooManyRequests && !strings.EqualFold(response.Header.Get("Cf-Mitigated"), "challenge") {
		return
	}
	limiter.observeBlock(request, response)
}

// observeMedia 用于媒体分片请求。媒体 CDN 偶发 403 是常态（热点防盗链、
// 瞬时限流），应由播放器的换址/重试处理；若像目录请求那样记成 host 级
// 1 分钟退避，会把同一个 CDN 上的后续分片全部冻住，表现为播放中途断链、
// 恢复始终失败。与上游一致：媒体 403（非 Cloudflare 挑战）不记退避。
func (limiter *requestLimiter) observeMedia(request *http.Request, response *http.Response) {
	if response.StatusCode == http.StatusForbidden && !strings.EqualFold(response.Header.Get("Cf-Mitigated"), "challenge") {
		return
	}
	limiter.observe(request, response)
}

// catalogBlockThreshold 是同一域名触发 host 级暂停前需要的连续失败次数。
// 上游同款：站点偶发一次 403/429 只是瞬时风控或单条链接失效，不该把该
// 域名后续全部请求冻结一分钟；连续多次才暂停。
const catalogBlockThreshold = 3

// catalogBlockWindow 是连续失败的计数窗口，超过则重新计数。
const catalogBlockWindow = 2 * time.Minute

func (limiter *requestLimiter) observeBlock(request *http.Request, response *http.Response) {
	delay := time.Minute
	if seconds, err := strconv.Atoi(response.Header.Get("Retry-After")); err == nil && seconds > 0 {
		delay = time.Duration(seconds) * time.Second
	} else if until, err := http.ParseTime(response.Header.Get("Retry-After")); err == nil && time.Until(until) > 0 {
		delay = time.Until(until)
	}
	if delay > 30*time.Minute {
		delay = 30 * time.Minute
	}
	host := strings.ToLower(request.URL.Hostname())
	limiter.mu.Lock()
	backoffs := limiter.backoffs
	if isolatedBackoff(request.Context()) &&
		!(response.StatusCode == http.StatusTooManyRequests && rateLimitBackoffShared(request.Context())) {
		backoffs = limiter.backgroundBackoffs
	}
	// 立即冻结的两种情况：429（站点明确限流，通常带 Retry-After）与
	// Cloudflare 挑战（明确的"你是机器人"信号）。普通 403 才需要连续失败——
	// 站点偶发一次 403 只是瞬时风控或单条链接失效，不该把该域名后续全部
	// 请求冻结一分钟。
	challenge := strings.EqualFold(response.Header.Get("Cf-Mitigated"), "challenge")
	if response.StatusCode != http.StatusTooManyRequests && !challenge {
		now := time.Now()
		if limiter.blocks == nil {
			limiter.blocks = map[string]*requestBlock{}
		}
		block := limiter.blocks[host]
		if block == nil || now.Sub(block.at) > catalogBlockWindow {
			block = &requestBlock{}
			limiter.blocks[host] = block
		}
		block.at = now
		block.count++
		if block.count < catalogBlockThreshold {
			limiter.notifyLocked()
			limiter.mu.Unlock()
			return
		}
		delete(limiter.blocks, host)
	}
	backoffs[host] = &requestBackoff{host: host, until: time.Now().Add(delay), status: response.StatusCode}
	limiter.notifyLocked()
	limiter.mu.Unlock()
}

type limitedResponseBody struct {
	io.ReadCloser
	release func()
}

func (body *limitedResponseBody) Close() error {
	err := body.ReadCloser.Close()
	body.release()
	return err
}

func (d *Downloader) doCatalogRequestWithTimeout(request *http.Request, timeout time.Duration) (*http.Response, error) {
	return d.doPreparedCatalogRequest(request, timeout, nil)
}

func (d *Downloader) doPreparedCatalogRequest(request *http.Request, timeout time.Duration, prepare func(*http.Request)) (*http.Response, error) {
	if background, _ := request.Context().Value(backgroundCatalogKey{}).(bool); background && (timeout <= 0 || timeout > 8*time.Second) {
		timeout = 8 * time.Second
	}
	// 限流器缺失（测试里手工构造的 Downloader）时跳过限流，不至于空指针。
	release := func() {}
	if d.limiter != nil {
		acquired, err := d.limiter.acquire(request.Context(), request)
		if err != nil {
			return nil, err
		}
		release = acquired
	}
	cancel := func() {}
	if timeout > 0 {
		var ctx context.Context
		ctx, cancel = context.WithTimeout(request.Context(), timeout)
		request = request.WithContext(ctx)
	}
	if prepare != nil {
		prepare(request)
	}
	// 请求真正进入发送阶段前登记：检测诊断靠它区分「没发出去」和
	// 「发出去了但没等到响应」。
	traceRequestSent(request.Context(), request)
	response, err := d.client.Do(request)
	if err != nil {
		cancel()
		release()
		return nil, err
	}
	if d.limiter != nil {
		d.limiter.observe(request, response)
	}
	observeSourceResponse(request.Context(), response)
	response.Body = &limitedResponseBody{ReadCloser: response.Body, release: func() { cancel(); release() }}
	return response, nil
}
