package core

import (
	"encoding/json"
	rustNetMisc "rust-anything.local/portapi_net_misc_rs"
	"crypto/tls"
	"duanjuapp/native/provider"
	"fmt"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"

	fhttp "github.com/bogdanfinn/fhttp"
	tlsclient "github.com/bogdanfinn/tls-client"
	"github.com/bogdanfinn/tls-client/profiles"
)

const huangguoBrowserProfile = "Chrome 150"

type browserHTTPClient interface {
	Do(*fhttp.Request) (*fhttp.Response, error)
	CloseIdleConnections()
}

type huangguoBrowserTransport struct {
	base      http.RoundTripper
	router    *proxyRouter
	insecure  bool
	record    func(diagnosticEvent)
	mu        sync.Mutex
	clients   map[string]browserHTTPClient
	newClient func(string) (browserHTTPClient, error)
}

func newHuangguoBrowserTransport(base http.RoundTripper, downloader *Downloader) *huangguoBrowserTransport {
	transport := &huangguoBrowserTransport{
		base: base, router: downloader.proxyRouter,
		insecure: downloader.cfg.InsecureTLS, record: downloader.recordDiagnostic,
		clients: make(map[string]browserHTTPClient),
	}
	transport.newClient = transport.createClient
	return transport
}

// browserTransportSuffixes：按域名后缀强制走浏览器指纹的主机。豆瓣图床
// （img1-9.doubanio.com，腾讯 EdgeOne）开了 Bot 管理——Go 原生 crypto/tls
// 指纹（JA3）会被判定为爬虫，返回 ~1KB 的 EO_Bot_Ssid JS 挑战页而非海报
// （榜单封面因此全占位）；Chrome 指纹放行。榜单 API（m.douban.com）不在
// 此列，原生指纹即可。
var browserTransportSuffixes = []string{".doubanio.com"}

func browserTransportMatchesHost(host string) bool {
	if host == "" {
		return false
	}
	for _, suffix := range browserTransportSuffixes {
		if strings.HasSuffix(host, suffix) {
			return true
		}
	}
	return false
}

// browserTransportSourceMatches 按当前已注册站源实时匹配浏览器指纹范围：
// baseUrl / referer / 模块清单声明的 hosts。每次请求现查注册表，
// 模块安装、升级、卸载后即时生效——传输层创建早于模块注册，
// 一次性快照永远看不到模块（对齐上游「指纹从未生效」的修复）。
func browserTransportSourceMatches(address *url.URL) bool {
	host, hostname := strings.ToLower(address.Host), strings.ToLower(address.Hostname())
	for _, entry := range provider.All() {
		spec := entry.Spec()
		if !spec.Browser {
			continue
		}
		for _, raw := range []string{spec.Base, spec.Referer} {
			if parsed, err := url.Parse(raw); err == nil && parsed.Host != "" {
				if parsedHost := strings.ToLower(parsed.Host); parsedHost == host || parsedHost == hostname {
					return true
				}
			}
		}
		if module, ok := entry.(*jsModuleProvider); ok {
			for _, name := range module.manifest.Hosts {
				if matched := strings.ToLower(name); matched == host || matched == hostname {
					return true
				}
			}
		}
	}
	return false
}

// browserTransportModuleHostMatches 只匹配模块清单声明的 hosts（不含
// 硬编码后缀），用于决定 POST 是否走浏览器指纹：范围收窄到模块自己
// 声明要通信的主机，避免把内置源的 POST 一并改道。
func browserTransportModuleHostMatches(address *url.URL) bool {
	host, hostname := strings.ToLower(address.Host), strings.ToLower(address.Hostname())
	for _, entry := range provider.All() {
		module, ok := entry.(*jsModuleProvider)
		if !ok || !module.manifest.BrowserFingerprint {
			continue
		}
		for _, name := range module.manifest.Hosts {
			if matched := strings.ToLower(name); matched == host || matched == hostname {
				return true
			}
		}
	}
	return false
}

// matches：GET/HEAD 沿用原范围；POST 仅对模块清单 hosts 放行——红果弹幕
// 等接口只收 POST body，而核心对 commentapi 的 POST 落在 Go 原生 TLS 指纹
// 上被风控（GET+Chrome 指纹的播放/搜索正常，换域名无效，沙箱不可复现）。
// fhttp 客户端本身支持带 body 转发（RoundTrip 已透传 Body/ContentLength/
// GetBody），此前只卡在 method 白名单。
func (transport *huangguoBrowserTransport) matches(request *http.Request) bool {
	if request.URL.Scheme != "http" && request.URL.Scheme != "https" {
		return false
	}
	if request.Method == http.MethodPost {
		return browserTransportModuleHostMatches(request.URL)
	}
	if request.Method != http.MethodGet && request.Method != http.MethodHead {
		return false
	}
	if browserTransportMatchesHost(strings.ToLower(request.URL.Hostname())) {
		return true
	}
	return browserTransportSourceMatches(request.URL)
}

func (transport *huangguoBrowserTransport) createClient(proxy string) (browserHTTPClient, error) {
	idleTimeout := 90 * time.Second
	options := []tlsclient.HttpClientOption{
		tlsclient.WithClientProfile(profiles.Chrome_150),
		tlsclient.WithRandomTLSExtensionOrder(),
		tlsclient.WithDisableHttp3(),
		tlsclient.WithNotFollowRedirects(),
		tlsclient.WithTimeoutSeconds(45),
		tlsclient.WithProxyUrl(proxy),
		tlsclient.WithCookieJar(tlsclient.NewCookieJar()),
		tlsclient.WithTransportOptions(&tlsclient.TransportOptions{
			IdleConnTimeout: &idleTimeout, MaxIdleConns: 8, MaxIdleConnsPerHost: 4,
			MaxResponseHeaderBytes: 1 << 20,
		}),
	}
	if transport.insecure {
		options = append(options, tlsclient.WithInsecureSkipVerify())
	}
	return tlsclient.NewHttpClient(tlsclient.NewNoopLogger(), options...)
}

func (transport *huangguoBrowserTransport) client(request *http.Request) (browserHTTPClient, error) {
	transport.mu.Lock()
	defer transport.mu.Unlock()
	proxy, err := transport.router.proxy(request)
	if err != nil {
		return nil, err
	}
	proxyURL := ""
	if proxy != nil {
		proxyURL = proxy.String()
	}
	key := request.URL.Scheme + "://" + strings.ToLower(request.URL.Host) + "|" + proxyURL
	if client := transport.clients[key]; client != nil {
		return client, nil
	}
	client, err := transport.newClient(proxyURL)
	if err != nil {
		return nil, err
	}
	if len(transport.clients) >= 8 {
		for key, old := range transport.clients {
			old.CloseIdleConnections()
			delete(transport.clients, key)
			break
		}
	}
	transport.clients[key] = client
	return client, nil
}

func huangguoBrowserHeaders(request *http.Request) fhttp.Header {
	// 已切 Rust（portapi-net-misc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	headersJSON, err := json.Marshal(map[string][]string(request.Header))
	if err != nil {
		return nil
	}
	out := rustNetMisc.PortHuangguoBrowserHeaders(string(headersJSON), request.Host)
	if strings.HasPrefix(out, "ERR:") {
		return nil
	}
	var headers fhttp.Header
	if err := json.Unmarshal([]byte(out), &headers); err != nil {
		return nil
	}
	return headers
}

func standardBrowserHeaders(headers fhttp.Header) http.Header {
	result := make(http.Header, len(headers))
	for key, values := range headers {
		result[http.CanonicalHeaderKey(key)] = append([]string(nil), values...)
	}
	return result
}

func (transport *huangguoBrowserTransport) RoundTrip(request *http.Request) (*http.Response, error) {
	if !transport.matches(request) {
		return transport.base.RoundTrip(request)
	}
	client, err := transport.client(request)
	if err != nil {
		return nil, fmt.Errorf("黄果浏览器客户端初始化失败：%w", publicError(err))
	}
	upstream, err := fhttp.NewRequestWithContext(request.Context(), request.Method, request.URL.String(), request.Body)
	if err != nil {
		return nil, err
	}
	// POST 模拟浏览器 fetch()：默认固定头是导航形态（sec-fetch-mode:
	// navigate），带 body 的导航 POST 会被风控盯上；未显式声明时改写为
	// cors/empty，Rust 头构造会同步改写 accept 并剔除 upgrade-insecure-
	// requests 与 sec-fetch-user。
	if request.Method == http.MethodPost {
		if request.Header.Get("Sec-Fetch-Mode") == "" {
			request.Header.Set("Sec-Fetch-Mode", "cors")
		}
		if request.Header.Get("Sec-Fetch-Dest") == "" {
			request.Header.Set("Sec-Fetch-Dest", "empty")
		}
	}
	upstream.Header = huangguoBrowserHeaders(request)
	upstream.Host = request.Host
	upstream.ContentLength = request.ContentLength
	upstream.GetBody = request.GetBody
	response, err := client.Do(upstream)
	if err != nil {
		if response != nil && response.Body != nil {
			response.Body.Close()
		}
		return nil, publicError(err)
	}
	result := &http.Response{
		Status: response.Status, StatusCode: response.StatusCode,
		Proto: response.Proto, ProtoMajor: response.ProtoMajor, ProtoMinor: response.ProtoMinor,
		Header: standardBrowserHeaders(response.Header), Body: response.Body,
		ContentLength: response.ContentLength, TransferEncoding: response.TransferEncoding,
		Close: response.Close, Uncompressed: response.Uncompressed,
		Trailer: standardBrowserHeaders(response.Trailer), Request: request,
	}
	if state := response.TLS; state != nil {
		result.TLS = &tls.ConnectionState{Version: state.Version, HandshakeComplete: state.HandshakeComplete,
			DidResume: state.DidResume, CipherSuite: state.CipherSuite, NegotiatedProtocol: state.NegotiatedProtocol,
			ServerName: state.ServerName, PeerCertificates: state.PeerCertificates, VerifiedChains: state.VerifiedChains}
	}
	if transport.record != nil {
		level := "info"
		if result.StatusCode >= 400 || strings.EqualFold(result.Header.Get("Cf-Mitigated"), "challenge") {
			level = "warning"
		}
		transport.record(diagnosticEvent{Event: "network.browser_request", Level: level,
			Host: request.URL.Hostname(), HTTPStatus: result.StatusCode, Client: huangguoBrowserProfile,
			Protocol: result.Proto, CFRay: truncate(result.Header.Get("Cf-Ray"), 128),
			ResponseType: truncate(result.Header.Get("Content-Type"), 128), Message: "黄果浏览器指纹请求完成"})
	}
	return result, nil
}

func (transport *huangguoBrowserTransport) CloseIdleConnections() {
	transport.mu.Lock()
	for key, client := range transport.clients {
		client.CloseIdleConnections()
		delete(transport.clients, key)
	}
	transport.mu.Unlock()
	if closer, ok := transport.base.(interface{ CloseIdleConnections() }); ok {
		closer.CloseIdleConnections()
	}
}
