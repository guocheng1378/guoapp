package core

// 站源 JS 模块运行时（最小闭环）。
//
// 目标：站源不再编译进本体，而是运行时从数据目录加载 JS 模块，改源只需换
// 模块文件、不必重新发版。模块格式与上游（Xanerix/guoapp 2.x）保持一致：
//
//	<moduleRoot>/<id>/module.json   { id, name, version, hosts, capabilities, adult, main }
//	<moduleRoot>/<id>/main.js       导出 categories/catalogPage/detail/search/resolveMedia
//
// host 原语沿用上游的调用形状（retries()/maxPages() 是函数、fetchText 收对象）。

import (
	rustMiscSmall2 "rust-anything.local/portapi_misc_small2_rs"
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/dop251/goja"

	"duanjuapp/native/provider"
)

// jsModuleRuntime 是一个模块实例：goja 运行时 + 导出对象 + host 原语。
// goja 运行时不是并发安全的，call 用 callMu 串行化。
type jsModuleRuntime struct {
	vm         *goja.Runtime
	exports    *goja.Object
	manifest   JSModuleManifest
	downloader *Downloader

	// host 是本次调用的宿主（提供优选域名等运行时覆盖）。模块自己发请求时
	// 通过 host.baseUrl() 取当前生效的基址，与内置 provider 行为一致。
	host provider.Host
	// ctx 是本次调用的上下文：模块发请求时以它为父上下文，
	// 后台预取标记（冷却表隔离）才不会丢。
	ctx context.Context

	callMu      sync.Mutex
	// broken 标记运行时已不可用：某次调用超时中断后脚本仍卡在不感知取消
	// 的原生绑定里，callMu 被故意永久占住（残脚本还在同一 VM 里跑，放锁
	// 会并发使用 VM）。置位后该模块所有调用快速失败，重启应用或重载模块
	// 才恢复——否则一个坏模块会拖死所有源（2026-11-30 黄果两源检测同时
	// 永久转圈的根因通路）。
	broken      atomic.Bool
	exclusiveMu sync.Mutex
	cacheMu     sync.Mutex
	caches      map[string]jsModuleCacheEntry

	// reserveMu 保护预约票据表；reserveTicket 是单调递增的票据号。
	reserveMu     sync.Mutex
	reservations  map[string]jsModuleReservation
	reserveTicket uint64

	// siteMu 保护站点池健康记忆（P1）：preferredSites 给模块候选池，
	// reportSite 记录探测/使用结果，失败站点在冷却期内沉底。
	siteMu     sync.Mutex
	siteHealth map[string]jsModuleSiteHealth
}

// jsModuleReservation 记录某条车道（域名）的预约票据数。
type jsModuleReservation struct {
	count   int
	expires time.Time
}

// baseURL 返回当前生效的基址：宿主覆盖优先，清单兜底。
func (runtime *jsModuleRuntime) baseURL() string {
	if runtime.host != nil {
		if base := strings.TrimSpace(runtime.host.BaseURL(runtime.manifest.ID)); base != "" {
			return base
		}
	}
	return runtime.manifest.baseURL()
}

// parentContext 返回本次调用的父上下文（没有则用 Background）。
func (runtime *jsModuleRuntime) parentContext() context.Context {
	if runtime.ctx != nil {
		return runtime.ctx
	}
	return context.Background()
}


func decodeModuleBase64(text string) (data []byte, err error) {
	// 已切 Rust（portapi-misc-small2-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	// Rust 端错误路径可能以 panic（ERR: 文案）传出，这里恢复成原实现的 error 语义。
	defer func() {
		if r := recover(); r != nil {
			if msg, ok := r.(string); ok && strings.HasPrefix(msg, "ERR:") {
				data, err = nil, errors.New(strings.TrimPrefix(msg, "ERR:"))
				return
			}
			panic(r)
		}
	}()
	out := rustMiscSmall2.PortDecodeModuleBase64(text)
	if strings.HasPrefix(out, "ERR:") {
		return nil, errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	decoded, derr := base64.StdEncoding.DecodeString(out)
	if derr != nil {
		return nil, errors.New("base64 长度无效")
	}
	return decoded, nil
}


func jsAESCBCEncrypt(key, iv, data []byte) []byte {
	// 已切 Rust（portapi-misc-small2-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustMiscSmall2.PortJsAESCBCEncrypt(
		base64.StdEncoding.EncodeToString(key),
		base64.StdEncoding.EncodeToString(iv),
		base64.StdEncoding.EncodeToString(data),
	)
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil
	}
	decoded, err := base64.StdEncoding.DecodeString(out)
	if err != nil {
		return nil
	}
	return decoded
}

func jsAESCBCDecrypt(key, iv, data []byte) []byte {
	// 已切 Rust（portapi-misc-small2-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustMiscSmall2.PortJsAESCBCDecrypt(
		base64.StdEncoding.EncodeToString(key),
		base64.StdEncoding.EncodeToString(iv),
		base64.StdEncoding.EncodeToString(data),
	)
	if out == "null" || strings.HasPrefix(out, "ERR:") {
		return nil
	}
	decoded, err := base64.StdEncoding.DecodeString(out)
	if err != nil {
		return nil
	}
	return decoded
}


func (runtime *jsModuleRuntime) hostFetch(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	options := call.Argument(0).ToObject(vm)
	method := strings.ToUpper(strings.TrimSpace(jsModuleFieldText(options, "method")))
	if method == "" {
		method = http.MethodGet
	}
	address := jsModuleFieldText(options, "url")
	// body 用 jsBytes 抽取：Uint8Array/ArrayBuffer 走 goja 快路径零拷贝取原始
	// 字节，纯字符串按 UTF-8 转字节（与旧版 []byte(body) 逐字节一致）。
	body := jsBytes(vm, jsField(options, "body"))
	timeout := jsArgInt([]goja.Value{jsField(options, "timeoutMs")}, 0, 20000)
	if timeout <= 0 || timeout > 60000 {
		timeout = 20000
	}
	parent := runtime.ctx
	if parent == nil {
		parent = context.Background()
	}
	ctx, cancel := context.WithTimeout(parent, time.Duration(timeout)*time.Millisecond)
	defer cancel()
	var reader io.Reader
	if len(body) > 0 {
		reader = bytes.NewReader(body)
	}
	request, err := http.NewRequestWithContext(ctx, method, address, reader)
	if err != nil {
		panic(vm.NewGoError(err))
	}
	if headers := jsField(options, "headers"); headers != nil && !goja.IsUndefined(headers) && !goja.IsNull(headers) {
		headerObject := headers.ToObject(vm)
		for _, key := range headerObject.Keys() {
			request.Header.Set(key, headerObject.Get(key).String())
		}
	}
	if request.Header.Get("User-Agent") == "" {
		request.Header.Set("User-Agent", hongguoWebUserAgent)
	}
	// 走核心的目录请求管线：限流、429/403 冷却表与后台隔离与内置源一致。
	runtime.consumeReservation(address)
	response, err := runtime.downloader.doPreparedCatalogRequest(request, 0, nil)
	if err != nil {
		panic(vm.NewGoError(err))
	}
	defer response.Body.Close()
	content, _ := io.ReadAll(io.LimitReader(response.Body, 24<<20))
	headerMap := map[string]any{}
	for key, list := range response.Header {
		if len(list) > 0 {
			// Set-Cookie 一次可下发多条（如设备注册返回 4 项、剧果播放返回 3 项
			// 签名 Cookie），且模块侧（果果语义）按数组读取——逐条保留为数组，
			// 不做拼接，避免模块 Array.isArray 判定失败丢光凭证。
			if key == "Set-Cookie" {
				headerMap[key] = append([]string{}, list...)
			} else {
				headerMap[key] = list[0]
			}
		}
	}
	return vm.ToValue(map[string]any{"status": response.StatusCode, "body": string(content),
		"bodyBase64": base64.StdEncoding.EncodeToString(content), "headers": headerMap})
}

// hostFetchText 对应 JS 的 host.fetchText(options)。
//
// 基础形态（历史兼容）：{url, referer} → 固定 GET，返回 {body,url,status,headers}。
// 增强形态（在线模块全能力所需）：
//   - method/body： POST 信封（如黄果 AI 的 /api/edge/request），body 非空默认 POST。
//   - headers/userAgent/cookie/noCache：补齐其它模块一直在传、此前却被忽略的字段。
//   - mirrors：候选域名数组，按 path+query 换 host 逐个尝试，首个 2xx 即返回；
//     网络错误/5xx/404 换下一个（对齐 fetchProviderRequest 的镜像轮转语义）。
//
// 只传 url/referer 时行为与旧版完全一致（单请求 GET），老模块不受影响。
func (runtime *jsModuleRuntime) hostFetchText(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	argument := call.Argument(0)
	address, referer := "", ""
	method := ""
	var body []byte
	var userAgent, cookie string
	var noCache bool
	var mirrors []string
	var headers map[string]string
	if object, ok := argument.Export().(map[string]any); ok {
		address, _ = object["url"].(string)
		referer, _ = object["referer"].(string)
		method, _ = object["method"].(string)
		if raw, ok := object["body"]; ok && raw != nil {
			body = jsBytes(vm, vm.ToValue(raw))
		}
		userAgent, _ = object["userAgent"].(string)
		cookie, _ = object["cookie"].(string)
		noCache, _ = object["noCache"].(bool)
		if raw, ok := object["headers"].(map[string]any); ok {
			headers = make(map[string]string, len(raw))
			for key, value := range raw {
				if text, ok := value.(string); ok {
					headers[key] = text
				}
			}
		}
		if raw, ok := object["mirrors"].([]any); ok {
			for _, item := range raw {
				if text, ok := item.(string); ok && text != "" {
					mirrors = append(mirrors, text)
				}
			}
		}
	} else {
		address = jsArgString(call.Arguments, 0)
	}
	if address == "" {
		panic(vm.NewGoError(errors.New("fetchText 缺少 url")))
	}
	if method == "" {
		if len(body) > 0 {
			method = http.MethodPost
		} else {
			method = http.MethodGet
		}
	} else {
		method = strings.ToUpper(strings.TrimSpace(method))
	}
	if userAgent == "" {
		userAgent = hongguoWebUserAgent
	}

	// mirrors 按“换 host 不换 path/query”展开候选；无 mirrors 时用原 url 单发。
	candidates := []string{address}
	if len(mirrors) > 0 {
		candidates = make([]string, 0, len(mirrors))
		for _, mirror := range mirrors {
			if rewritten, ok := rewriteFetchTextURL(address, mirror); ok {
				candidates = append(candidates, rewritten)
			}
		}
		if len(candidates) == 0 {
			candidates = []string{address}
		}
	}

	var lastErr error
	for _, candidate := range candidates {
		var reader io.Reader
		if len(body) > 0 {
			reader = bytes.NewReader(body)
		}
		request, err := http.NewRequestWithContext(runtime.parentContext(), method, candidate, reader)
		if err != nil {
			lastErr = err
			continue
		}
		request.Header.Set("User-Agent", userAgent)
		// POST 信封（如黄果 AI 的 JSON envelope）默认按 application/json 发送；
		// 模块可用 headers.content-type 显式覆盖。不设会被服务端以 415 拒绝。
		if len(body) > 0 {
			request.Header.Set("Content-Type", "application/json")
		}
		if referer != "" {
			request.Header.Set("Referer", referer)
		}
		if cookie != "" {
			request.Header.Set("Cookie", cookie)
		}
		if noCache {
			request.Header.Set("Cache-Control", "no-cache")
		}
		for key, value := range headers {
			request.Header.Set(key, value)
		}
		// 多镜像轮转时给每个候选独立短超时，避免某个域 hang 住耗光整次调用；
		// 单请求维持原行为（timeout=0，交给 client 的全局超时）。
		perAttempt := time.Duration(0)
		if len(candidates) > 1 {
			perAttempt = 8 * time.Second
		}
		response, err := runtime.downloader.doPreparedCatalogRequest(request, perAttempt, nil)
		if err != nil {
			lastErr = err
			continue
		}
		content, _ := io.ReadAll(io.LimitReader(response.Body, 8<<20))
		status := response.StatusCode
		headerMap := map[string]any{}
		for key, list := range response.Header {
			if len(list) > 0 {
				// 与 hostFetch 同款：Set-Cookie 保留为数组（果果模块按数组读取）。
				if key == "Set-Cookie" {
					headerMap[key] = append([]string{}, list...)
				} else {
					headerMap[key] = list[0]
				}
			}
		}
		response.Body.Close()
		result := vm.ToValue(map[string]any{"body": string(content), "bodyBase64": base64.StdEncoding.EncodeToString(content),
			"url": candidate, "status": status, "headers": headerMap})
		// 无 mirrors（单候选）时保持旧行为：任何状态码都返回 body，让模块自己按 body 判读。
		// 仅多镜像轮转时跳过非 2xx，换下一候选。
		if len(candidates) == 1 || (status >= 200 && status < 300) {
			return result
		}
		lastErr = fmt.Errorf("fetchText %s 返回 HTTP %d", candidate, status)
	}
	panic(vm.NewGoError(firstNonEmptyErr(lastErr, errors.New("fetchText 请求失败"))))
}

// rewriteFetchTextURL 把 address 的 host 换成 mirror（保留 path/query/fragment）。
// mirror 可以是根地址（https://host）或完整 URL；只取它的 scheme+host。
func rewriteFetchTextURL(address, mirror string) (string, bool) {
	// 已切 Rust（portapi-misc-small2-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	out := rustMiscSmall2.PortRewriteFetchTextURL(address, mirror)
	if strings.HasPrefix(out, "ERR:") {
		return "", false
	}
	var pair []any
	if err := json.Unmarshal([]byte(out), &pair); err != nil || len(pair) != 2 {
		return "", false
	}
	rewritten, _ := pair[0].(string)
	ok, _ := pair[1].(bool)
	return rewritten, ok
}

func firstNonEmptyErr(err error, fallback error) error {
	if err != nil {
		return err
	}
	return fallback
}

func jsModuleFieldText(object *goja.Object, name string) string {
	if object == nil {
		return ""
	}
	return jsFieldString(object, name)
}

