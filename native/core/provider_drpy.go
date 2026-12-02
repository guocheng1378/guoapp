package core

// drpy 源运行时：goja 内嵌 JS 引擎 + 宿主原语注入 + 六环节调度。
//
// drpy 生态的源是一个 JS 脚本，导出 init/home/category/search/detail/play
// 六个环节函数；宿主注入平台原语（req 网络请求、pdfh/pdfa/pd 页面解析、
// 加密工具等），源脚本只写爬取逻辑。本文件实现：
//
//   - 宿主原语：req / pdfh / pdfa / pd / joinUrl / urlencode / urldecode /
//     base64Encode / base64Decode / md5 / aesEncode / aesDecode / UA 常量
//   - 六环节调用：callPhase 统一串行化（goja 运行时非协程安全）+ 超时熔断
//     （Interrupt 强制中断死循环脚本）
//
// 安全边界：不给 require、不给文件系统、不给任意网络——源能碰到什么全看
// 这里注册了哪些原语（goja 的沙箱只有引擎自身这一层）。

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/md5"
	"crypto/rand"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/dop251/goja"
)

// drpyPhaseTimeout 是单个环节调用的超时：源脚本死循环时强制中断。
const drpyPhaseTimeout = 20 * time.Second

// drpyInterruptGrace 是中断后等待残脚本退出的宽限期：脚本卡在不感知
// 取消的原生绑定里时，中断信号无效，超过宽限期即判运行时损坏。
const drpyInterruptGrace = 10 * time.Second

// drpyRuntime 是一个 drpy 源的运行时实例。
type drpyRuntime struct {
	vm       *goja.Runtime
	downloader *Downloader
	sourceID string
	base     string // 站点根地址：req 的相对地址按它补全

	// callMu 串行化所有环节调用（goja 运行时同一时刻只能被一个协程使用）。
	callMu sync.Mutex
	// broken 标记运行时已不可用：环节超时中断后脚本仍卡在不感知取消的
	// 原生绑定里，callMu 被故意永久占住。置位后该源所有调用快速失败，
	// 重启应用才恢复（与 jsModuleRuntime.call 同款保护）。
	broken atomic.Bool
	// ctx 是本次调用的上下文：req 发请求时以它为父上下文。
	ctx context.Context
	// phaseTimeout 是单次环节调用的超时；零值用 drpyPhaseTimeout（测试可调短）。
	phaseTimeout time.Duration
	// ruleHeaders 是规则对象风格源声明的默认请求头（UA 常量已替换）；
	// request/post 原语发请求时合并使用。函数风格源为 nil。
	ruleHeaders map[string]string
}

// newDRPYRuntime 创建运行时并加载源脚本（函数风格：function home(){...}）。
func newDRPYRuntime(d *Downloader, sourceID, base, script string) (*drpyRuntime, error) {
	runtime, err := newDRPYRuntimeBase(d, sourceID, base)
	if err != nil {
		return nil, err
	}
	if _, err := runtime.vm.RunString(script); err != nil {
		return nil, fmt.Errorf("drpy 源脚本加载失败: %w", err)
	}
	return runtime, nil
}

// newDRPYRuntimeBase 创建运行时基建（宿主原语注入），不加载脚本。
// 函数风格与规则对象风格共用这套基建。
func newDRPYRuntimeBase(d *Downloader, sourceID, base string) (*drpyRuntime, error) {
	runtime := &drpyRuntime{
		vm:         goja.New(),
		downloader: d,
		sourceID:   sourceID,
		base:       strings.TrimRight(strings.TrimSpace(base), "/"),
	}
	if err := runtime.vm.Set("SOURCE_ID", sourceID); err != nil {
		return nil, err
	}
	if err := runtime.vm.Set("BASE", runtime.base); err != nil {
		return nil, err
	}
	if err := runtime.vm.Set("UA", duanjuUserAgent); err != nil {
		return nil, err
	}
	for name, primitive := range runtime.hostPrimitives() {
		if err := runtime.vm.Set(name, primitive); err != nil {
			return nil, err
		}
	}
	return runtime, nil
}

// hostPrimitives 构造注入给源脚本的原语表。
func (runtime *drpyRuntime) hostPrimitives() map[string]any {
	return map[string]any{
		"req":          runtime.primitiveReq,
		"pdfh":         runtime.primitivePDFH,
		"pdfa":         runtime.primitivePDFA,
		"pd":           runtime.primitivePD,
		"joinUrl":      runtime.primitiveJoinURL,
		"urlencode":    func(text string) string { return url.QueryEscape(text) },
		"urldecode":    func(text string) string { decoded, _ := url.QueryUnescape(text); return decoded },
		"base64Encode": func(text string) string { return base64.StdEncoding.EncodeToString([]byte(text)) },
		"base64Decode": func(text string) string { decoded, err := decodeModuleBase64(text); if err != nil { return "" }; return string(decoded) },
		"md5":          func(text string) string { digest := md5.Sum([]byte(text)); return hex.EncodeToString(digest[:]) },
		"aesEncode":    runtime.primitiveAESEncode,
		"aesDecode":    runtime.primitiveAESDecode,
		"randomBytes":  func(length int) string { raw := make([]byte, length); rand.Read(raw); return string(raw) },
	}
}

// primitiveReq 实现 req(url, options)：发起 HTTP 请求，返回
// {content, statusCode, headers}。相对地址按站点根补全；options 可带
// method/headers/body/timeout（毫秒）。
func (runtime *drpyRuntime) primitiveReq(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	address := jsArgString([]goja.Value(call.Arguments), 0)
	if address == "" {
		return vm.ToValue(map[string]any{"content": "", "statusCode": 0, "headers": map[string]string{}})
	}
	// 相对地址按站点根补全（drpy 源常写 /path 形式）。
	if !strings.HasPrefix(address, "http://") && !strings.HasPrefix(address, "https://") {
		address = duanjuAbsolute(runtime.base, address)
	}
	request := duanjuRequest{
		Method:  "GET",
		Address: address,
		Referer: runtime.base + "/",
		Agent:   duanjuUserAgent,
	}
	if len(call.Arguments) > 1 && call.Arguments[1] != nil && !goja.IsUndefined(call.Arguments[1]) {
		if options, ok := call.Arguments[1].Export().(map[string]any); ok {
			if method, ok := options["method"].(string); ok && strings.TrimSpace(method) != "" {
				request.Method = strings.ToUpper(strings.TrimSpace(method))
			}
			if body, ok := options["body"].(string); ok && body != "" {
				request.Body = []byte(body)
			}
			if timeout, ok := options["timeout"].(int64); ok && timeout > 0 {
				request.Timeout = time.Duration(timeout) * time.Millisecond
			}
			if rawHeaders, ok := options["headers"].(map[string]any); ok {
				request.Headers = map[string]string{}
				for name, value := range rawHeaders {
					if text, ok := value.(string); ok {
						request.Headers[name] = text
					}
				}
			}
		}
	}
	payload, err := runtime.downloader.duanjuDo(runtime.parentContext(), request)
	if err != nil {
		// 请求失败不抛异常：drpy 源普遍按「拿到空内容再走兜底」写法处理。
		return vm.ToValue(map[string]any{"content": "", "statusCode": 0, "headers": map[string]string{}, "error": err.Error()})
	}
	return vm.ToValue(map[string]any{
		"content":    string(payload),
		"statusCode": 200,
		"headers":    map[string]string{},
	})
}

// primitivePDFH 实现 pdfh(html, rule)：按规则取第一个匹配的值。
func (runtime *drpyRuntime) primitivePDFH(call goja.FunctionCall) goja.Value {
	pageHTML := jsArgString([]goja.Value(call.Arguments), 0)
	rule := jsArgString([]goja.Value(call.Arguments), 1)
	return runtime.vm.ToValue(drpyPDFH(pageHTML, rule))
}

// primitivePDFA 实现 pdfa(html, rule)：按规则取全部匹配的值列表。
func (runtime *drpyRuntime) primitivePDFA(call goja.FunctionCall) goja.Value {
	pageHTML := jsArgString([]goja.Value(call.Arguments), 0)
	rule := jsArgString([]goja.Value(call.Arguments), 1)
	return runtime.vm.ToValue(drpyPDFA(pageHTML, rule))
}

// primitivePD 实现 pd(html, rule, url?)：pdfh + 相对地址补全。
// url 省略时按站点根补全。
func (runtime *drpyRuntime) primitivePD(call goja.FunctionCall) goja.Value {
	pageHTML := jsArgString([]goja.Value(call.Arguments), 0)
	rule := jsArgString([]goja.Value(call.Arguments), 1)
	value := drpyPDFH(pageHTML, rule)
	if value == "" {
		return runtime.vm.ToValue("")
	}
	base := runtime.base
	if len(call.Arguments) > 2 && !goja.IsUndefined(call.Arguments[2]) && !goja.IsNull(call.Arguments[2]) {
		if explicit := call.Arguments[2].String(); explicit != "" {
			base = explicit
		}
	}
	return runtime.vm.ToValue(duanjuAbsolute(base, value))
}

// primitiveJoinURL 实现 joinUrl(base, target)：相对地址补全。
func (runtime *drpyRuntime) primitiveJoinURL(call goja.FunctionCall) goja.Value {
	base := jsArgString([]goja.Value(call.Arguments), 0)
	target := jsArgString([]goja.Value(call.Arguments), 1)
	return runtime.vm.ToValue(duanjuAbsolute(base, target))
}

// primitiveRequest 实现 request(url, options)：官方 drpy 的同步抓取原语，
// 返回响应体字符串（失败返回空串，源脚本按空值兜底）。规则对象风格的
// js: 片段（lazy/搜索/分类等）普遍依赖它。
func (runtime *drpyRuntime) primitiveRequest(call goja.FunctionCall) goja.Value {
	payload := runtime.requestPayload(call)
	return runtime.vm.ToValue(string(payload))
}

// primitivePost 实现 post(url, options)：表单 POST 版 request。
func (runtime *drpyRuntime) primitivePost(call goja.FunctionCall) goja.Value {
	args := []goja.Value(call.Arguments)
	payload := runtime.requestPayload(call)
	// post 语义：options.body 已在 requestPayload 处理；这里兜底把
	// options 对象序列化成表单（官方 post(url, {body: {...}}) 写法）。
	if len(args) > 1 && !goja.IsUndefined(args[1]) && !goja.IsNull(args[1]) {
		if options, ok := args[1].Export().(map[string]any); ok {
			if _, hasBody := options["body"]; !hasBody {
				form := url.Values{}
				for key, value := range options {
					if text, ok := value.(string); ok {
						form.Set(key, text)
					}
				}
				if len(form) > 0 {
					request := runtime.requestFromCall(call, "POST", []byte(form.Encode()))
					if payload, err := runtime.downloader.duanjuDo(runtime.parentContext(), request); err == nil {
						return runtime.vm.ToValue(string(payload))
					}
					return runtime.vm.ToValue("")
				}
			}
		}
	}
	return runtime.vm.ToValue(string(payload))
}

// requestPayload 统一处理 request/post 的抓取：返回响应体；失败返回 nil。
func (runtime *drpyRuntime) requestPayload(call goja.FunctionCall) []byte {
	method := "GET"
	var body []byte
	args := []goja.Value(call.Arguments)
	if len(args) > 1 && !goja.IsUndefined(args[1]) && !goja.IsNull(args[1]) {
		if options, ok := args[1].Export().(map[string]any); ok {
			if text, ok := options["method"].(string); ok && strings.TrimSpace(text) != "" {
				method = strings.ToUpper(strings.TrimSpace(text))
			}
			switch rawBody := options["body"].(type) {
			case string:
				if rawBody != "" {
					body = []byte(rawBody)
				}
			case map[string]any:
				form := url.Values{}
				for key, value := range rawBody {
					if text, ok := value.(string); ok {
						form.Set(key, text)
					}
				}
				if len(form) > 0 {
					body = []byte(form.Encode())
				}
			}
		}
	}
	request := runtime.requestFromCall(call, method, body)
	payload, err := runtime.downloader.duanjuDo(runtime.parentContext(), request)
	if err != nil {
		return nil
	}
	return payload
}

// requestFromCall 按调用参数构造请求：相对地址按站点根补全，合并规则
// 请求头（UA 常量已替换），body 非空时带表单 Content-Type。
func (runtime *drpyRuntime) requestFromCall(call goja.FunctionCall, method string, body []byte) duanjuRequest {
	address := jsArgString([]goja.Value(call.Arguments), 0)
	if !strings.HasPrefix(address, "http://") && !strings.HasPrefix(address, "https://") {
		address = duanjuAbsolute(runtime.base, address)
	}
	request := duanjuRequest{
		Method:  method,
		Address: address,
		Referer: runtime.base + "/",
		Agent:   duanjuUserAgent,
		Body:    body,
	}
	if len(body) > 0 {
		request.Headers = map[string]string{"Content-Type": "application/x-www-form-urlencoded"}
	}
	for key, value := range runtime.ruleHeaders {
		if request.Headers == nil {
			request.Headers = map[string]string{}
		}
		request.Headers[key] = value
	}
	return request
}

// primitiveAESEncode 实现 aesEncode(data, key, iv, mode, padding)：
// 输入 UTF-8 文本，输出 base64。mode 默认 CBC，padding 默认 PKCS7。
func (runtime *drpyRuntime) primitiveAESEncode(call goja.FunctionCall) goja.Value {
	return runtime.aesCall(call, true)
}

// primitiveAESDecode 实现 aesDecode(data, key, iv, mode, padding)：
// 输入 base64，输出 UTF-8 文本；解密失败返回空串（drpy 源按空值兜底）。
func (runtime *drpyRuntime) primitiveAESDecode(call goja.FunctionCall) goja.Value {
	return runtime.aesCall(call, false)
}

// aesCall 统一处理 AES 加解密参数：data/key/iv 均为 base64 字符串。
func (runtime *drpyRuntime) aesCall(call goja.FunctionCall, encrypt bool) goja.Value {
	args := []goja.Value(call.Arguments)
	dataText := jsArgString(args, 0)
	keyText := jsArgString(args, 1)
	ivText := jsArgString(args, 2)
	mode := "CBC"
	if len(args) > 3 && !goja.IsUndefined(args[3]) {
		if text := strings.ToUpper(strings.TrimSpace(args[3].String())); text != "" {
			mode = text
		}
	}
	padding := "PKCS7"
	if len(args) > 4 && !goja.IsUndefined(args[4]) {
		if text := strings.ToUpper(strings.TrimSpace(args[4].String())); text != "" {
			padding = text
		}
	}
	var data, key, iv []byte
	var err error
	if encrypt {
		data = []byte(dataText)
	} else {
		data, err = decodeModuleBase64(dataText)
		if err != nil {
			return runtime.vm.ToValue("")
		}
	}
	key, err = decodeModuleBase64(keyText)
	if err != nil {
		return runtime.vm.ToValue("")
	}
	if ivText != "" {
		iv, err = decodeModuleBase64(ivText)
		if err != nil {
			return runtime.vm.ToValue("")
		}
	} else {
		iv = make([]byte, aes.BlockSize)
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return runtime.vm.ToValue("")
	}
	var result []byte
	switch mode {
	case "ECB":
		result, err = drpyAESECB(block, data, encrypt, padding)
	default:
		result, err = drpyAESCBC(block, iv, data, encrypt, padding)
	}
	if err != nil {
		return runtime.vm.ToValue("")
	}
	if encrypt {
		return runtime.vm.ToValue(base64.StdEncoding.EncodeToString(result))
	}
	return runtime.vm.ToValue(string(result))
}

// drpyAESCBC 处理 CBC 模式加解密（PKCS7/Zero padding，NoPadding 要求块对齐）。
func drpyAESCBC(block cipher.Block, iv, data []byte, encrypt bool, padding string) ([]byte, error) {
	if encrypt {
		data = drpyPad(data, block.BlockSize(), padding)
	} else if len(data)%block.BlockSize() != 0 {
		return nil, errors.New("AES 密文长度不是块大小的整数倍")
	}
	if len(data) == 0 {
		return nil, nil
	}
	out := make([]byte, len(data))
	if encrypt {
		cipher.NewCBCEncrypter(block, iv).CryptBlocks(out, data)
	} else {
		cipher.NewCBCDecrypter(block, iv).CryptBlocks(out, data)
	}
	if !encrypt {
		out = drpyUnpad(out, padding)
	}
	return out, nil
}

// drpyAESECB 处理 ECB 模式加解密（标准库不直接提供，逐块实现）。
func drpyAESECB(block cipher.Block, data []byte, encrypt bool, padding string) ([]byte, error) {
	size := block.BlockSize()
	if encrypt {
		data = drpyPad(data, size, padding)
	} else if len(data)%size != 0 {
		return nil, errors.New("AES 密文长度不是块大小的整数倍")
	}
	out := make([]byte, len(data))
	for offset := 0; offset < len(data); offset += size {
		if encrypt {
			block.Encrypt(out[offset:offset+size], data[offset:offset+size])
		} else {
			block.Decrypt(out[offset:offset+size], data[offset:offset+size])
		}
	}
	if !encrypt {
		out = drpyUnpad(out, padding)
	}
	return out, nil
}

// drpyPad 按 PKCS7/Zero 补齐到块大小。
func drpyPad(data []byte, size int, padding string) []byte {
	if padding == "NOPADDING" {
		return data
	}
	remainder := len(data) % size
	if remainder == 0 && padding == "PKCS7" {
		padded := make([]byte, len(data)+size)
		copy(padded, data)
		for i := len(data); i < len(padded); i++ {
			padded[i] = byte(size)
		}
		return padded
	}
	filled := size - remainder
	padded := make([]byte, len(data)+filled)
	copy(padded, data)
	if padding == "PKCS7" {
		for i := len(data); i < len(padded); i++ {
			padded[i] = byte(filled)
		}
	}
	return padded
}

// drpyUnpad 去除 PKCS7/Zero padding；非法 padding 原样返回。
func drpyUnpad(data []byte, padding string) []byte {
	if len(data) == 0 {
		return data
	}
	if padding == "PKCS7" {
		filled := int(data[len(data)-1])
		if filled > 0 && filled <= aes.BlockSize && filled <= len(data) {
			valid := true
			for i := len(data) - filled; i < len(data); i++ {
				if data[i] != byte(filled) {
					valid = false
					break
				}
			}
			if valid {
				return data[:len(data)-filled]
			}
		}
		return data
	}
	if padding == "ZERO" {
		for i := len(data) - 1; i >= 0; i-- {
			if data[i] != 0 {
				return data[:i+1]
			}
		}
		return nil
	}
	return data
}

// parentContext 返回本次调用的上下文（没有则用 Background）。
func (runtime *drpyRuntime) parentContext() context.Context {
	if runtime.ctx != nil {
		return runtime.ctx
	}
	return context.Background()
}

// hasPhase 判断源脚本是否导出了某个环节函数。
func (runtime *drpyRuntime) hasPhase(name string) bool {
	value := runtime.vm.Get(name)
	if value == nil || goja.IsUndefined(value) || goja.IsNull(value) {
		return false
	}
	_, ok := goja.AssertFunction(value)
	return ok
}

// callPhase 调用一个环节函数：串行化 + 超时熔断。args 里的值经 ToValue
// 传入（必须在持锁状态下转换，goja 值不能跨运行时）。
func (runtime *drpyRuntime) callPhase(ctx context.Context, name string, args ...any) (goja.Value, error) {
	// 运行时已损坏（此前有脚本卡死未退出）时快速失败，不再排队等锁。
	if runtime.broken.Load() {
		return nil, fmt.Errorf("drpy 源 %s 已因执行卡死被停用，请重启应用后重试", runtime.sourceID)
	}
	runtime.callMu.Lock()
	defer runtime.callMu.Unlock()
	runtime.ctx = ctx
	fn := runtime.vm.Get(name)
	if fn == nil || goja.IsUndefined(fn) || goja.IsNull(fn) {
		return nil, fmt.Errorf("drpy 源未导出 %s", name)
	}
	callable, ok := goja.AssertFunction(fn)
	if !ok {
		return nil, fmt.Errorf("drpy 源的 %s 不是函数", name)
	}
	// 超时熔断：源脚本死循环时从另一协程强制中断（goja 官方推荐用法）。
	// 中断只对 JS 指令生效：脚本若卡在不感知取消的原生绑定里，协程不会
	// 退出，无限等它会让 callMu 永久占死。改为在独立协程里跑脚本，超时
	// 中断后只再等一个宽限期；仍不退出就置损坏标记并故意不释放 callMu
	// （残脚本还在同一 VM 里跑，放锁会并发使用 VM），后续调用靠 broken
	// 快速失败（与 jsModuleRuntime.call 同款保护）。
	timeout := runtime.phaseTimeout
	if timeout <= 0 {
		timeout = drpyPhaseTimeout
	}
	values := make([]goja.Value, len(args))
	for index, argument := range args {
		values[index] = runtime.vm.ToValue(argument)
	}
	type drpyCallOutcome struct {
		value goja.Value
		err   error
	}
	done := make(chan drpyCallOutcome, 1)
	go func() {
		defer func() {
			if recovered := recover(); recovered != nil {
				done <- drpyCallOutcome{err: fmt.Errorf("drpy 源 %s 执行 %s 失败：%v", runtime.sourceID, name, recovered)}
			}
		}()
		value, callErr := callable(goja.Undefined(), values...)
		done <- drpyCallOutcome{value: value, err: callErr}
	}()
	timer := time.NewTimer(timeout)
	defer timer.Stop()
	select {
	case outcome := <-done:
		if outcome.err != nil {
			return nil, fmt.Errorf("drpy 源 %s 执行失败: %w", name, outcome.err)
		}
		return outcome.value, nil
	case <-timer.C:
		runtime.vm.Interrupt("环节执行超时")
		select {
		case outcome := <-done:
			if outcome.err != nil {
				return nil, fmt.Errorf("drpy 源 %s 执行失败: %w", name, outcome.err)
			}
			return outcome.value, nil
		case <-time.After(drpyInterruptGrace):
			runtime.broken.Store(true)
			return nil, fmt.Errorf("drpy 源 %s 执行 %s 超时且无法中断，已停用该源直到重启应用", runtime.sourceID, name)
		}
	}
}

// callPhaseJSON 调用环节函数并把返回值导出为 Go map。
func (runtime *drpyRuntime) callPhaseJSON(ctx context.Context, name string, args ...any) (map[string]any, error) {
	result, err := runtime.callPhase(ctx, name, args...)
	if err != nil {
		return nil, err
	}
	if result == nil || goja.IsUndefined(result) || goja.IsNull(result) {
		return map[string]any{}, nil
	}
	exported, ok := result.Export().(map[string]any)
	if !ok {
		return nil, fmt.Errorf("drpy 源 %s 返回的不是对象", name)
	}
	return exported, nil
}

// callPhaseInto 调用环节函数并把返回值反序列化进目标结构
// （经 JSON 中转，字段名按 TVBox 惯例的 snake_case 匹配）。
func (runtime *drpyRuntime) callPhaseInto(ctx context.Context, name string, target any, args ...any) error {
	exported, err := runtime.callPhaseJSON(ctx, name, args...)
	if err != nil {
		return err
	}
	raw, err := json.Marshal(exported)
	if err != nil {
		return fmt.Errorf("drpy 源 %s 返回值无法序列化: %w", name, err)
	}
	if err := json.Unmarshal(raw, target); err != nil {
		return fmt.Errorf("drpy 源 %s 返回结构无法解析: %w", name, err)
	}
	return nil
}
