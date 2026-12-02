package core

import (
	rustStream "rust-anything.local/portapi_stream_rs"

	"bytes"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"path"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

type nativeStreamAsset struct {
	address     string
	data        []byte
	contentType string
	total       int64
	etag        string
	modified    string
}

type nativeStreamSession struct {
	credentials  *providerMediaCredentials
	mu           sync.Mutex
	assets       map[string]nativeStreamAsset
	referer      string
	key          []byte
	diagnosticID string
	ctx          context.Context
	cancel       context.CancelFunc
	lastUsed     time.Time
	// origin 是会话打开时取流服务的根地址：监听自愈换端口后，旧会话的
	// 资产地址仍指向打开时的端口，保证会话内地址自洽（对齐上游 iOS 修复）。
	origin string
	// seq 是会话的单调使用序号（打开与每次请求都推进），逐出时按它排序。
	// lastUsed 只分辨到毫秒，短时间内批量打开的多集会同毫秒打平，用它排序
	// 会把正在播的会话随机逐出。
	seq         uint64
	refresher   func(context.Context) (providerMedia, error)
	renewMu     sync.Mutex
	renewedAt   time.Time
	renewedByID map[string]time.Time
	renewing    map[string]chan nativeRenewResult
	// caches 是本集媒体各资产的本地预读缓存（直链媒体才有），见 app_stream_cache.go。
	caches map[string]*nativeStreamCache
	// manifests 复用清单改写结果（同会话内上游校验符未变就直接回放），
	// 见 app_stream_manifest_cache.go；改写会向 assets 注册资产，
	// 缓存只存在于会话内，资产的生命周期与之一致。
	manifestMu    sync.Mutex
	manifests     map[string]nativeManifestCache
	manifestBytes int
	manifestSeq   int64
	// CENC 加密媒体：key 来自站源，布局在首次请求时解析并缓存；解密在
	// 本机流代理层完成，输出明文 mp4，播放器无需任何 CENC/DRM 支持。
	cencKey []byte
	cencMu  sync.Mutex
	cenc    *cencLayout
}

// nativeRenewResult 是一次后台重签的结果。
type nativeRenewResult struct {
	address string
	ok      bool
}

// nativeStreamMeter 统计本机代理写回播放器的字节速率（电视播放页状态栏用）。
// 只统计 Get 响应的转发字节；取样间隔不足 1 秒时直接返还上次结果，避免
// 高刷界面把读数抖成噪声。
type nativeStreamMeter struct {
	mu      sync.Mutex
	total   int64
	sampled int64
	at      time.Time
	rate    int64
}

func (meter *nativeStreamMeter) add(bytes int64) {
	if bytes <= 0 {
		return
	}
	meter.mu.Lock()
	meter.total += bytes
	meter.mu.Unlock()
}

func (meter *nativeStreamMeter) bytesPerSecond() int64 {
	meter.mu.Lock()
	defer meter.mu.Unlock()
	now := time.Now()
	if meter.at.IsZero() {
		meter.at, meter.sampled = now, meter.total
		return 0
	}
	elapsed := now.Sub(meter.at)
	if elapsed < time.Second {
		return meter.rate
	}
	meter.rate = int64(float64(meter.total-meter.sampled) / elapsed.Seconds())
	meter.at, meter.sampled = now, meter.total
	return meter.rate
}

// nativeStreamStats 把当前转发速率报给 Dart（播放页「网速」读数）。
func (engine *nativeEngine) nativeStreamStats() map[string]any {
	return map[string]any{"bytesPerSecond": nativeStreamMeterShared.bytesPerSecond()}
}

// nativeStreamMeterShared 是进程内唯一的转发计量器：流服务和引擎分属两个
// 结构体，同一时刻只有少量会话，用包级变量比层层回传更省事。
var nativeStreamMeterShared nativeStreamMeter

// nativeCountingReader 在 io.Copy 转发时累加已写出的字节数。
type nativeCountingReader struct {
	source io.Reader
	meter  *nativeStreamMeter
}

func (reader *nativeCountingReader) Read(p []byte) (int, error) {
	n, err := reader.source.Read(p)
	reader.meter.add(int64(n))
	return n, err
}

type nativeStreamServer struct {
	mu         sync.Mutex
	downloader *Downloader
	address    string
	sessions   map[string]*nativeStreamSession
	// seqNext 是会话使用序号的发号器，只在 mu 保护下自增。
	seqNext uint64
	server  *http.Server
	// listenerMu 保护监听的重建：探活与换端口不能和 nativeOpen 的
	// 地址快照交错（对齐上游 iOS 修复）。
	listenerMu sync.Mutex
}

// nativeTouch 推进会话的最近使用序号（调用方需持有 stream.mu）。
func (stream *nativeStreamServer) nativeTouch(session *nativeStreamSession) {
	stream.seqNext++
	session.seq = stream.seqNext
}

func (stream *nativeStreamServer) nativeRequest(request *http.Request) (*http.Response, error) {
	client := *stream.downloader.client
	client.Timeout = 0
	info, _ := request.Context().Value(nativeStreamDiagnosticKey{}).(nativeStreamDiagnostic)
	response, err := stream.downloader.doMediaRequestWithClient(request, &client)
	if err != nil {
		stream.nativeLogError(info, "upstream_error", request.URL.String(), err, "")
		return response, err
	}
	if response != nil {
		address := request.URL.String()
		if response.Request != nil && response.Request.URL != nil {
			address = response.Request.URL.String()
		}
		if response.StatusCode != http.StatusOK && response.StatusCode != http.StatusPartialContent {
			stream.nativeLog(info, "upstream_status", address, "", response.StatusCode, response.Header.Get("Content-Type"))
		}
		response.Body = &nativeDiagnosticBody{ReadCloser: response.Body, stream: stream, info: info, address: address}
	}
	return response, nil
}

var nativePlaylistURI = regexp.MustCompile(`URI="([^"]+)"`)

// nativePruneAdSegments 剔除采集站注入媒体清单的广告分片段。
// 实测注入模式（开元棋牌等采集片源）：广告分片来自与正片不同的目录，
// 由 #EXT-X-DISCONTINUITY 包夹，短段插播在正片中。判定：解析分片绝对
// 地址后，目录与主目录（分片数最多的目录）不同的分片视为广告，连同其
// 前置标签行（EXTINF/KEY/BYTERANGE/包夹 DISCONTINUITY）一并移除。
// 主清单（多码率索引）、单目录清单与主目录不显著的清单原样返回。
//
// 剔除块边界补插两件事（中插广告才有前后正片）：
//   - 补一个 #EXT-X-DISCONTINUITY：广告与正片独立转码打轴，包夹标记
//     随段删除后正片时间轴出现无提示跳变，播放器音频同步拉扯出杂音。
//   - 广告段自带的 #EXT-X-KEY 随段删除（KEY 是持续作用标签，残留会把
//     广告密钥套到后续正片上，解密失败即爆音），并在块边界恢复正片
//     原本生效的 KEY。
func nativePruneAdSegments(lines []string, base string) []string{
	// 已切 Rust（portapi-stream-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustStream.PortNativePruneAdSegments(lines, base)
}

// nativePlaylistGlobalTag 判断是否清单级标签（不属于任何单个分片，剔除
// 广告段时必须保留）。
func nativePlaylistGlobalTag(text string) bool{
	// 已切 Rust（portapi-stream-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustStream.PortNativePlaylistGlobalTag(text)
}

func newNativeStreamServer(d *Downloader) (*nativeStreamServer, error) {
	stream := &nativeStreamServer{downloader: d, sessions: map[string]*nativeStreamSession{}}
	if err := stream.startLoopback(); err != nil {
		return nil, err
	}
	return stream, nil
}

// startLoopback 在 127.0.0.1 上新开监听并替换旧服务。已发布过的流要换端口时
// （iOS 挂起后监听被系统拆掉但描述符还在），旧 server 先关再换地址。
// 调用方需持有 listenerMu（首次创建除外）。
func (stream *nativeStreamServer) startLoopback() error {
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		recordStreamListener(stream.downloader, "listen_failed", 0, err)
		return errors.New("无法初始化本机播放器")
	}
	server := &http.Server{Handler: http.HandlerFunc(stream.nativeServe), ReadHeaderTimeout: 5 * time.Second, IdleTimeout: 30 * time.Second, MaxHeaderBytes: 16384}
	previous := stream.server
	stream.server = server
	stream.address = "http://" + listener.Addr().String()
	port := listener.Addr().(*net.TCPAddr).Port
	recordStreamListener(stream.downloader, "listen_started", port, nil)
	go func() { recordStreamListener(stream.downloader, "listen_exited", port, server.Serve(listener)) }()
	if previous != nil {
		_ = previous.Close()
	}
	return nil
}

// ensureLoopback 在打开播放前探活本机监听：iOS 会把挂起应用的监听拆成
// 死端口但不关描述符，表现为锁屏后换集必失败。探不通就当场换端口重建。
func (stream *nativeStreamServer) ensureLoopback(ctx context.Context) error {
	stream.listenerMu.Lock()
	defer stream.listenerMu.Unlock()
	dialer := net.Dialer{Timeout: 500 * time.Millisecond}
	conn, err := dialer.DialContext(ctx, "tcp4", strings.TrimPrefix(stream.address, "http://"))
	if conn != nil {
		_ = conn.Close()
	}
	if ctx.Err() != nil {
		return ctx.Err()
	}
	if err == nil {
		return nil
	}
	_, portText, _ := net.SplitHostPort(strings.TrimPrefix(stream.address, "http://"))
	port, _ := strconv.Atoi(portText)
	recordStreamListener(stream.downloader, "listen_probe_failed", port, err)
	return stream.startLoopback()
}

// recordStreamListener 把监听生命周期事件写进诊断：端口、退出原因与 errno，
// 不带任何地址细节，供「锁屏后换集失败」类问题远程定位。
func recordStreamListener(d *Downloader, event string, port int, err error) {
	if d == nil {
		return
	}
	level := "info"
	message := fmt.Sprintf("port=%d", port)
	switch {
	case errors.Is(err, http.ErrServerClosed):
		message += " reason=server_closed"
	case err != nil:
		level = "warning"
		message += " reason=" + nativeStreamError(err)
		var errno syscall.Errno
		if errors.As(err, &errno) {
			message += fmt.Sprintf(" errno=%d", errno)
		}
	}
	d.recordDiagnostic(diagnosticEvent{
		Event: "stream." + event, Level: level, Host: "127.0.0.1", Message: message,
	})
}

func (stream *nativeStreamServer) nativeOpen(media providerMedia, refresher ...func(context.Context) (providerMedia, error)) (string, string, error) {
	tokenBytes := make([]byte, 24)
	if _, err := rand.Read(tokenBytes); err != nil {
		return "", "", errors.New("无法生成本机播放会话")
	}
	token := hex.EncodeToString(tokenBytes)
	ctx, cancel := context.WithCancel(providerMediaContext(context.Background(), media.credentials))
	// 会话打开时快照取流根地址：监听自愈换端口后，旧会话继续用打开时的
	// 地址，播放器已拿到的播放链接不会因换端口而中途失效。
	stream.listenerMu.Lock()
	origin := stream.address
	stream.listenerMu.Unlock()
	session := &nativeStreamSession{assets: map[string]nativeStreamAsset{}, referer: media.Referer, key: media.HLSKey, cencKey: media.CENCKey, ctx: ctx, cancel: cancel, lastUsed: time.Now(), credentials: media.credentials, caches: map[string]*nativeStreamCache{}, diagnosticID: nativeStreamID(token), origin: origin}
	if len(refresher) > 0 {
		session.refresher = refresher[0]
	}
	stream.mu.Lock()
	stream.nativeTouch(session)
	for id, old := range stream.sessions {
		if time.Since(old.lastUsed) > 10*time.Minute {
			old.cancel()
			nativeCloseStreamCache(old)
			delete(stream.sessions, id)
		}
	}
	if len(stream.sessions) >= 8 {
		oldest := ""
		for id, old := range stream.sessions {
			if oldest == "" || old.seq < stream.sessions[oldest].seq {
				oldest = id
			}
		}
		stream.sessions[oldest].cancel()
		nativeCloseStreamCache(stream.sessions[oldest])
		delete(stream.sessions, oldest)
	}
	stream.sessions[token] = session
	stream.mu.Unlock()
	entry := nativeStreamAsset{address: media.URL, contentType: "video/mp4"}
	if parsed, err := url.Parse(media.URL); err == nil && strings.HasSuffix(strings.ToLower(parsed.Path), ".m3u8") {
		entry.contentType = "application/vnd.apple.mpegurl"
	}
	if media.Playlist != "" {
		entry.data = []byte(media.Playlist)
		entry.contentType = "application/vnd.apple.mpegurl"
	}
	// 直链媒体的本地预读在播放器真正请求该资产时再启动（见 nativeServe），
	// 避免对「预加载但还没播」的下一集也占源站带宽。
	return stream.nativeAsset(token, session, entry), token, nil
}

// nativeCloseStreamCache 释放会话的本地预读缓存（关文件并删临时文件）。
func nativeCloseStreamCache(session *nativeStreamSession) {
	session.mu.Lock()
	caches := session.caches
	session.caches = nil
	session.mu.Unlock()
	for _, cache := range caches {
		cache.close()
	}
}

func (stream *nativeStreamServer) nativeRelease(token string) {
	stream.mu.Lock()
	if session := stream.sessions[token]; session != nil {
		session.cancel()
		nativeCloseStreamCache(session)
		delete(stream.sessions, token)
	}
	stream.mu.Unlock()
}

func (stream *nativeStreamServer) nativeAsset(token string, session *nativeStreamSession, asset nativeStreamAsset) string {
	digest := sha256.Sum256([]byte(asset.address + "\x00" + asset.contentType))
	extension := ".ts"
	if parsed, err := url.Parse(asset.address); err == nil {
		switch candidate := strings.ToLower(path.Ext(parsed.Path)); candidate {
		case ".m3u8", ".ts", ".m4s", ".mp4", ".aac", ".m4a", ".mp3", ".vtt", ".webvtt", ".key":
			extension = candidate
		}
	}
	switch asset.contentType {
	case "application/vnd.apple.mpegurl":
		extension = ".m3u8"
	case "application/octet-stream":
		extension = ".key"
	case "video/mp4":
		extension = ".mp4"
	}
	id := hex.EncodeToString(digest[:12]) + extension
	session.mu.Lock()
	if previous, found := session.assets[id]; !found || len(previous.data) == 0 || len(asset.data) > 0 {
		session.assets[id] = asset
	}
	session.mu.Unlock()
	// 用会话快照的根地址拼播放链接：换端口自愈后旧会话仍指向打开时的端口。
	return session.origin + "/" + token + "/" + id
}

func (stream *nativeStreamServer) nativeRewrite(token string, session *nativeStreamSession, body, base string) (string, error) {
	lines := strings.Split(strings.ReplaceAll(body, "\r\n", "\n"), "\n")
	// 直播（无 #EXT-X-ENDLIST 的滑动窗口）不做广告剔除：删掉分片会让
	// #EXT-X-MEDIA-SEQUENCE 与实际分片失配，播放端时间轴倒退或卡在同一段。
	// 采集站注入的广告目前只在点播短剧里出现，直播保守放行。
	if nativeManifestVOD(body) {
		body = strings.Join(nativePruneAdSegments(lines, base), "\n")
	}
	var output []string
	nextPlaylist := false
	for _, line := range strings.Split(strings.ReplaceAll(body, "\r\n", "\n"), "\n") {
		text := strings.TrimSpace(line)
		rewrite := func(reference string, key bool, contentType string) string {
			if strings.HasPrefix(reference, "data:") {
				return reference
			}
			parsed, err := url.Parse(base)
			if err != nil {
				return ""
			}
			relative, err := url.Parse(reference)
			if err != nil {
				return ""
			}
			address := parsed.ResolveReference(relative).String()
			if !isProviderHTTPMediaURL(address) {
				return ""
			}
			asset := nativeStreamAsset{address: address, contentType: contentType}
			if key && len(session.key) == 16 {
				asset.data = append([]byte{}, session.key...)
				asset.contentType = "application/octet-stream"
			}
			return stream.nativeAsset(token, session, asset)
		}
		if text != "" && !strings.HasPrefix(text, "#") {
			contentType := ""
			if nextPlaylist {
				contentType = "application/vnd.apple.mpegurl"
			}
			line = rewrite(text, false, contentType)
			nextPlaylist = false
			if line == "" {
				return "", errors.New("播放列表中的媒体地址无效")
			}
		} else if strings.Contains(text, "URI=") {
			invalid := false
			line = nativePlaylistURI.ReplaceAllStringFunc(line, func(match string) string {
				reference := nativePlaylistURI.FindStringSubmatch(match)[1]
				key := strings.HasPrefix(text, "#EXT-X-KEY:") || strings.HasPrefix(text, "#EXT-X-SESSION-KEY:")
				contentType := ""
				switch {
				case key:
					contentType = "application/octet-stream"
				case strings.HasPrefix(text, "#EXT-X-MAP:"):
					contentType = "video/mp4"
				case strings.HasPrefix(text, "#EXT-X-MEDIA:"), strings.HasPrefix(text, "#EXT-X-I-FRAME-STREAM-INF:"), strings.HasPrefix(text, "#EXT-X-RENDITION-REPORT:"):
					contentType = "application/vnd.apple.mpegurl"
				}
				updated := rewrite(reference, key, contentType)
				if updated == "" {
					invalid = true
				}
				return "URI=\"" + updated + "\""
			})
			if invalid {
				return "", errors.New("播放列表中的附属地址无效")
			}
		}
		if strings.HasPrefix(text, "#EXT-X-STREAM-INF:") {
			nextPlaylist = true
		}
		output = append(output, line)
	}
	return strings.Join(output, "\n"), nil
}

// nativeRenewedURL 从重新解析出的媒体里挑选与旧地址形态匹配的替换地址：
// 优先主地址，形态不符时在变体里找同扩展名的第一个，避免拿清单替换直链。
func nativeRenewedURL(media providerMedia, oldAddress string) string {
	// 已切 Rust（portapi-stream-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	variantURLs := make([]string, len(media.Variants))
	for i, variant := range media.Variants {
		variantURLs[i] = variant.URL
	}
	return rustStream.PortNativeRenewedURL(media.URL, variantURLs, oldAddress)
}

// nativeRenewAsset 在媒体地址失效（403/404/410）时重新解析并热替换会话内
// 该资产的地址。本机代理地址（assetId）保持不变，播放器无感知地续传；
// 冷却期按资产分别记录，已在队列中等待的请求醒来后直接复用首个请求刷新
// 出的新地址。
func (session *nativeStreamSession) nativeRenewAsset(ctx context.Context, id, oldAddress string) (string, bool) {
	session.mu.Lock()
	asset, found := session.assets[id]
	since := time.Since(session.renewedByID[id])
	session.mu.Unlock()
	if found && asset.address != oldAddress {
		return asset.address, true
	}
	if session.refresher == nil {
		return "", false
	}
	if !session.renewedByID[id].IsZero() && since < 5*time.Second {
		return "", false
	}
	// 重签走整条解析链（模块取流可能多跳请求）。给个硬上限：解析链挂死
	// 时最多等 30 秒就放弃，不让一次坏地址把会话的重签通道长期占住。
	renewCtx, cancelRenew := context.WithTimeout(ctx, 30*time.Second)
	defer cancelRenew()
	media, err := session.refresher(renewCtx)
	session.mu.Lock()
	if session.renewedByID == nil {
		session.renewedByID = map[string]time.Time{}
	}
	session.renewedByID[id] = time.Now()
	session.renewedAt = time.Now()
	session.mu.Unlock()
	if err != nil {
		return "", false
	}
	address := nativeRenewedURL(media, oldAddress)
	if address == "" {
		return "", false
	}
	session.mu.Lock()
	if asset, found := session.assets[id]; found && asset.address == oldAddress {
		asset.address = address
		session.assets[id] = asset
	}
	session.mu.Unlock()
	return address, true
}

// nativeRenewAssetAsync 在后台发起重签并返回结果通道。
//
// 重签要走整条解析链：红果的 App 取流接口已失效时要退回网页兜底，
// 一次解析实测要 8 秒以上，堵在播放器的请求线程里等于直接卡死画面。
// 改为后台重签 + 短暂等待窗口：命中新地址就用它重试，否则把失败交回
// 播放器；播放器重试同一请求时资产地址已被热替换，直接命中新地址。
func (session *nativeStreamSession) nativeRenewAssetAsync(ctx context.Context, id, oldAddress string) <-chan nativeRenewResult {
	session.renewMu.Lock()
	if session.renewing == nil {
		session.renewing = map[string]chan nativeRenewResult{}
	}
	if existing, found := session.renewing[id]; found {
		session.renewMu.Unlock()
		return existing
	}
	results := make(chan nativeRenewResult, 1)
	session.renewing[id] = results
	session.renewMu.Unlock()
	go func() {
		// 重签必须换一条真实地址：带上强制标记，绕开源侧的「零网络直链
		// 快速通道」，否则会在同一个失效地址上空转。
		renewCtx := context.WithValue(ctx, hongguoFullResolveKey{}, true)
		address, ok := session.nativeRenewAsset(renewCtx, id, oldAddress)
		results <- nativeRenewResult{address: address, ok: ok}
		close(results)
		session.renewMu.Lock()
		delete(session.renewing, id)
		session.renewMu.Unlock()
	}()
	return results
}

// nativeSequence 返回流会话的最近使用序号；会话已不存在时返回 0（视为
// 完全空闲），供播放会话逐出时优先清理。序号单调递增，毫秒内批量打开
// 的会话也能分出先后，逐出结果确定。
func (stream *nativeStreamServer) nativeSequence(token string) uint64 {
	stream.mu.Lock()
	defer stream.mu.Unlock()
	if session := stream.sessions[token]; session != nil {
		return session.seq
	}
	return 0
}

// httpFallbackAddress 把 https 地址降级成 http，供 CDN 证书不匹配时兜底。
// 只处理最基础的形式；解析失败或本来就不是 https 时返回空串（不降级）。
func httpFallbackAddress(address string) string {
	parsed, err := url.Parse(address)
	if err != nil || !strings.EqualFold(parsed.Scheme, "https") || parsed.Host == "" {
		return ""
	}
	parsed.Scheme = "http"
	return parsed.String()
}

// nativeForward 将播放器对资产代理地址的请求转发到真实媒体地址。红果等
// 站源的 CDN 直链自带短时效签名，且首次请求可能随机 404，因此转发失败
// 时先对原地址重试一次，仍失败（403/404/410）再经会话 refresher 重新解
// 析并热替换资产地址后重试，把地址过期对播放器的影响收敛在本机代理内。
func (stream *nativeStreamServer) nativeForward(ctx context.Context, request *http.Request, session *nativeStreamSession, id string, asset nativeStreamAsset) (*http.Response, *http.Request) {
	attempt := func(address string) (*http.Response, *http.Request) {
		upstream, err := http.NewRequestWithContext(ctx, request.Method, address, nil)
		if err != nil {
			// 这里以前静默返回 nil，导致 upstream_failed 只剩 "all attempts failed"，
			// 无法区分是 ctx 已取消还是地址非法。补一条可诊断日志。
			info, _ := ctx.Value(nativeStreamDiagnosticKey{}).(nativeStreamDiagnostic)
			stream.nativeLogError(info, "upstream_request_build", address, err, "ctxErr="+nativeStreamError(ctx.Err()))
			return nil, nil
		}
		upstream.Header.Set("User-Agent", webMediaUserAgent(address))
		upstream.Header.Set("Referer", session.referer)
		for _, name := range []string{"Range", "If-Range"} {
			if value := request.Header.Get(name); value != "" {
				upstream.Header.Set(name, value)
			}
		}
		response, err := stream.nativeRequest(upstream)
		if err != nil {
			return nil, upstream
		}
		return response, upstream
	}
	retryable := func(response *http.Response) bool {
		switch response.StatusCode {
		case http.StatusForbidden, http.StatusNotFound, http.StatusRequestTimeout,
			http.StatusGone, http.StatusTooManyRequests,
			http.StatusInternalServerError, http.StatusBadGateway,
			http.StatusServiceUnavailable, http.StatusGatewayTimeout:
			return true
		}
		return false
	}
	renewable := func(response *http.Response) bool {
		switch response.StatusCode {
		case http.StatusForbidden, http.StatusNotFound, http.StatusGone:
			return true
		}
		return false
	}
	discard := func(response *http.Response) {
		if response == nil {
			return
		}
		_, _ = io.Copy(io.Discard, io.LimitReader(response.Body, 64<<10))
		response.Body.Close()
	}
	response, upstream := attempt(asset.address)
	// 源站对同一直链会随机返回 404/502（CDN 未就绪，几百毫秒后就绪）。
	// 同址带退避重试比换地址快得多：换地址要重走整条解析链（数秒）。
	for retry := 0; retry < 3 && (response == nil || retryable(response)); retry++ {
		discard(response)
		select {
		case <-ctx.Done():
			return nil, upstream
		case <-time.After(time.Duration(150*(retry+1)) * time.Millisecond):
		}
		response, upstream = attempt(asset.address)
	}
	// TLS 证书不匹配时降级到 HTTP（2026-11-29）：
	// 网宿等 CDN 对未备案/未配置的加速域名会回退成 default.chinanetcenter.com
	// 的默认证书，SAN 里没有实际域名，握手必然失败（实测 chw.ycblhs.com）。
	// 同一地址走 http 明文可正常返回（实测 200 / 492KB），内容与 https 一致。
	// 只在本机代理→上游这一段降级，不影响播放器到本机的链路；
	// 且仅在 https 握手失败（response 为 nil）时尝试，不掩盖正常的 4xx/5xx。
	if response == nil && ctx.Err() == nil && strings.HasPrefix(strings.ToLower(asset.address), "https://") {
		if fallback := httpFallbackAddress(asset.address); fallback != "" {
			stream.nativeLog(nativeStreamDiagnostic{}, "upstream_tls_fallback", asset.address, "https→http", 0, "")
			response, upstream = attempt(fallback)
		}
	}
	if response != nil && renewable(response) {
		// 后台重签 + 短暂等待：整条解析链可能要数秒，不能堵在播放器的
		// 请求线程里。等待窗口内拿到新地址就重试，否则交回播放器——它
		// 重试同一请求时资产地址已被热替换，会直接命中新地址。
		results := session.nativeRenewAssetAsync(ctx, id, asset.address)
		select {
		case renewed := <-results:
			if renewed.ok {
				discard(response)
				response, upstream = attempt(renewed.address)
			}
		case <-time.After(nativeRenewWait):
		}
	}
	return response, upstream
}

func (stream *nativeStreamServer) nativeServe(writer http.ResponseWriter, request *http.Request) {
	if request.Method != http.MethodGet && request.Method != http.MethodHead {
		writer.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	parts := strings.Split(strings.Trim(request.URL.Path, "/"), "/")
	if len(parts) != 2 {
		http.NotFound(writer, request)
		return
	}
	stream.mu.Lock()
	session := stream.sessions[parts[0]]
	if session != nil {
		session.lastUsed = time.Now()
		stream.nativeTouch(session)
	}
	stream.mu.Unlock()
	if session == nil {
		http.Error(writer, "播放已结束", http.StatusGone)
		return
	}
	session.mu.Lock()
	asset, found := session.assets[parts[1]]
	session.mu.Unlock()
	info := nativeStreamDiagnostic{session: session.diagnosticID, asset: nativeStreamID(parts[1])}
	if !found {
		stream.nativeLog(info, "asset_missing", "", "", 0, "")
		http.NotFound(writer, request)
		return
	}
	ctx, cancel := context.WithCancel(providerMediaContext(request.Context(), session.credentials))
	defer cancel()
	ctx = context.WithValue(ctx, nativeStreamDiagnosticKey{}, info)
	stop := context.AfterFunc(session.ctx, cancel)
	defer stop()
	writer.Header().Set("Cache-Control", "no-store")
	if len(asset.data) > 0 && asset.total > int64(len(asset.data)) {
		if stream.nativeServePrefix(ctx, writer, request, session, asset) {
			return
		}
		asset.data = nil
	}
	if len(asset.data) > 0 {
		if strings.Contains(asset.contentType, "mpegurl") {
			body, err := stream.nativeRewrite(parts[0], session, string(asset.data), asset.address)
			if err != nil {
				stream.nativeLog(info, "playlist_rewrite", asset.address, "kind="+nativePlaylistKind(string(asset.data))+" error="+nativeStreamError(err), 0, "")
				http.Error(writer, err.Error(), http.StatusBadGateway)
				return
			}
			writer.Header().Set("Content-Type", "application/vnd.apple.mpegurl")
			if request.Method == http.MethodGet {
				_, _ = io.WriteString(writer, body)
			}
		} else {
			writer.Header().Set("Content-Type", asset.contentType)
			if asset.etag != "" {
				writer.Header().Set("ETag", asset.etag)
			}
			http.ServeContent(writer, request, parts[1], time.Time{}, bytes.NewReader(asset.data))
		}
		return
	}
	if len(asset.data) == 0 && !strings.Contains(asset.contentType, "mpegurl") {
		// CENC 加密媒体：在流代理层边读边 AES-CTR 解密，输出明文 mp4。
		// mpv/lavf 不解析 CENC，直接喂密文会花屏；本地预取缓存也只能存
		// 密文，所以这条路径必须绕过预取/缓存，逐个 Range 现解密。
		if len(session.cencKey) > 0 {
			stream.nativeServeDecrypted(ctx, writer, request, session, parts[1], asset)
			return
		}
		// 直链媒体：后台单连接把整集拉进本地缓存，播放器的请求改读本地文件。
		// 源站响应头排队实测最长 27 秒，这一刻提前付掉，切集才是零等待；
		// 缓存没就绪时再走回源路径（见 nativeForward）。
		stream.nativeStartPrefetch(session, parts[1], asset, 0)
		if stream.nativeServeCached(ctx, writer, request, session, parts[1], asset) {
			return
		}
	}
	response, upstream := stream.nativeForward(ctx, request, session, parts[1], asset)
	if response == nil {
		stream.nativeLog(info, "upstream_failed", asset.address, "all attempts failed", 0, "")
		http.Error(writer, "读取媒体失败，请重试", http.StatusBadGateway)
		return
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK && response.StatusCode != http.StatusPartialContent {
		body, _ := io.ReadAll(io.LimitReader(response.Body, 64<<10))
		err := stream.downloader.catalogResponseError(upstream, response, body)
		address := asset.address
		if upstream != nil && upstream.URL != nil {
			address = upstream.URL.String()
		}
		stream.nativeLog(info, "upstream_status", address, "", response.StatusCode, response.Header.Get("Content-Type"))
		http.Error(writer, err.Error(), response.StatusCode)
		return
	}
	// 回源确认是整集大文件后，在后台预读一份到本机：播放器的后续 Range
	// 请求即可零等待命中本地，把源站的首字节抖动挡在代理之外。
	stream.nativeStartPrefetch(session, parts[1], asset, response.ContentLength)
	contentType := strings.ToLower(response.Header.Get("Content-Type"))
	finalURL := upstream.URL
	if response.Request != nil && response.Request.URL != nil {
		finalURL = response.Request.URL
	}
	playlist := strings.Contains(asset.contentType, "mpegurl") || strings.Contains(contentType, "mpegurl") || strings.HasSuffix(strings.ToLower(finalURL.Path), ".m3u8")
	if request.Method == http.MethodGet && !playlist {
		prefix := make([]byte, 512)
		read, _ := io.ReadFull(response.Body, prefix)
		head := strings.TrimSpace(strings.TrimPrefix(string(prefix[:read]), "\ufeff"))
		if strings.HasPrefix(head, "#EXTM3U") {
			playlist = true
		}
		response.Body = io.NopCloser(io.MultiReader(bytes.NewReader(prefix[:read]), response.Body))
	}
	if playlist && request.Method == http.MethodHead {
		writer.Header().Set("Content-Type", "application/vnd.apple.mpegurl")
		writer.WriteHeader(http.StatusOK)
		return
	}
	if playlist && request.Method == http.MethodGet {
		body, err := io.ReadAll(io.LimitReader(response.Body, 4<<20+1))
		if err != nil || len(body) > 4<<20 {
			stream.nativeLogError(info, "playlist_read_failed", finalURL.String(), err, contentType)
			http.Error(writer, "播放列表过大或读取失败", http.StatusBadGateway)
			return
		}
		text := strings.TrimSpace(strings.TrimPrefix(string(body), "\ufeff"))
		if !strings.HasPrefix(text, "#EXTM3U") {
			stream.nativeLog(info, "playlist_invalid", finalURL.String(), "", 0, contentType)
			http.Error(writer, "播放列表无效", http.StatusBadGateway)
			return
		}
		manifestURL := finalURL.String()
		validator := nativeManifestValidator(response.Header)
		if cached, hit := session.nativeCachedManifest(manifestURL, validator); hit {
			// 上游校验符未变：改写输出逐字节相同，资产也已在首次改写时
			// 注册完毕，直接回放省掉两趟逐行解析。
			writer.Header().Set("Content-Type", "application/vnd.apple.mpegurl")
			_, _ = io.WriteString(writer, cached)
			return
		}
		rewritten, err := stream.nativeRewrite(parts[0], session, text, manifestURL)
		if err != nil {
			stream.nativeLog(info, "playlist_rewrite", manifestURL, "kind="+nativePlaylistKind(text)+" error="+nativeStreamError(err), 0, contentType)
			http.Error(writer, err.Error(), http.StatusBadGateway)
			return
		}
		session.nativeStoreManifest(manifestURL, validator, rewritten)
		writer.Header().Set("Content-Type", "application/vnd.apple.mpegurl")
		_, _ = io.WriteString(writer, rewritten)
		return
	}
	for _, name := range []string{"Content-Type", "Content-Length", "Content-Range", "Accept-Ranges", "ETag", "Last-Modified"} {
		if value := response.Header.Get(name); value != "" {
			writer.Header().Set(name, value)
		}
	}
	writer.WriteHeader(response.StatusCode)
	if request.Method == http.MethodGet {
		_, _ = io.Copy(
			writer,
			&nativeCountingReader{
				source: response.Body,
				meter:  &nativeStreamMeterShared,
			},
		)
	}
}
