package core

// 第 79 单元桥接口径（JS 模块运行时层）：js_module.go 的模块运行时本体
// （newJSModuleRuntime/call/hasExport/hostObject）+ js_module_host.go 的
// 纯计算原语（HTML 树/AES-GCM/ECDH/HKDF/缓存/预约）+ js_module_host_extras.go
// 的状态存取与 media 转换 + js_module.go 的 gzip 与散列原语。
//
// 不迁（有状态/网络/注册表，Go 侧保留）：
//   - hostFetch/hostFetchText 的 HTTP 请求（downloader 管线）与
//     prepareWebMedia/fetchPlaylist（downloader）；
//   - reportProgress（剧库进度写库）、preferredSite/baseUrl 的宿主覆盖
//     （provider.Host 运行时注入）；
//   - custom_sources.go 已随第 68 单元迁移；decodeModuleBase64/jsAESCBC*/
//     rewriteFetchTextURL 已随第 75 单元迁移；清单/索引层已随第 70/76 单元迁移。
//
// 桥接口径（错误信封与引擎归一）：
//   - 全部导出单值返回：业务错误以 "ERR:" 前缀内联（Err 会被桥接 unwrap
//     panic，第 60/65/66/73/75/76 单元同坑）。
//   - 实例注册表仅承载录制/对拍：句柄 m1.. 顺序分配；downloader 恒 nil
//     （fetch 族原语在录制中不可调用，调用即 nil panic，不进用例）。
//   - JS 引擎错误文本（goja 与 QuickJS 的 SyntaxError/位置栈细节）不承诺
//     跨引擎一致，统一归一为「错误类名」：取首个 ":" 前的类名（如
//     TypeError/ReferenceError/SyntaxError/GoError）。宿主 Go 错误经
//     goja 转换后类名为 GoError，Rust 侧宿主闭包以同名异常对齐。
//   - call 的 panic 恢复形态（「模块 X 执行 Y 失败：<Go panic 细节>」）
//     归一为「模块 X 执行 Y 失败: <类名>」；fetch 族 nil panic 的
//     "runtime error" 类与 JS 异常类同样按类名对齐。
//   - PortJsHostEval 的输出 = json.Marshal(value.Export())：goja 数字导出
//     int32 域内整数走 int64（JSON 无小数点）、其余走 float64（Go json
//     浮点格式：|x|∈[1e-6,1e21) 用 f 形、其余 e 形且 e-0X 压成 e-X）、
//     []byte/类型化数组走 base64 字符串、对象键序为字典序；Rust 侧序列化
//     须逐条对齐。NaN/±Inf 与函数值 json.Marshal 报错，归一为
//     "json: unsupported value"/"json: unsupported type"。
//   - gzipCompress 的 DEFLATE 压缩字节不承诺跨实现一致（Go flate 实现私
//     有细节），不设直通导出；录制口径为 PortJsGzipRoundtrip
//     （compress→decompress 回读原文），Rust 侧压缩输出须能被
//     PortJsGzipDecompress 的 Go 语义严格 gunzip 解开。gzipDecompress 的
//     解压错误文本（Go compress/gzip 私有）不进对拍，失败统一返回空切片；
//     AES-GCM/ECDH/HKDF 的密钥错误文本同理（失败返回空切片）。

import (
	rustJsmodule "rust-anything.local/portapi_jsmodule_rs"

	"bytes"
	"compress/gzip"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/ecdh"
	"crypto/rand"
	"crypto/sha256"
	"crypto/sha512"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/dop251/goja"

	"duanjuapp/native/provider"
)

// jsModulePortMu 保护实例表与序号（录制/对拍单线程使用，防御性加锁）。
var jsModulePortMu sync.Mutex

// jsModulePortInstances 是句柄 → 运行时实例表。
var jsModulePortInstances map[string]*jsModuleRuntime

// jsModulePortSeq 是实例句柄序号。
var jsModulePortSeq int

// jsModulePortGet 取实例（不存在报错）。
func jsModulePortGet(handle string) (*jsModuleRuntime, error) {
	jsModulePortMu.Lock()
	defer jsModulePortMu.Unlock()
	runtime, ok := jsModulePortInstances[handle]
	if !ok {
		return nil, errors.New("实例不存在")
	}
	return runtime, nil
}

// jsEngineErrClass 提取 JS 引擎错误类名（"TypeError: ... at 1:2" →
// "TypeError"）；无类名前缀时原样返回。goja 与 QuickJS 的类名一致，消息
// 与位置栈细节引擎私有，跨引擎对拍只保留类名。
func jsEngineErrClass(msg string) string {
	if idx := strings.Index(msg, ":"); idx > 0 {
		return msg[:idx]
	}
	return msg
}

// jsModuleLoadErr 归一模块加载失败：剥离引擎消息细节，保留类名。
func jsModuleLoadErr(id string, err error) string {
	msg := err.Error()
	const marker = "加载失败: "
	if idx := strings.Index(msg, marker); idx >= 0 {
		return "模块 " + id + " 加载失败: " + jsEngineErrClass(msg[idx+len(marker):])
	}
	return msg
}

// jsModuleCallErr 归一模块调用错误：panic 恢复形态丢弃 Go panic 细节
// （runtime error 等运行时私有文本），JS 异常形态保留类名。
func jsModuleCallErr(msg string) string {
	const marker = "失败："
	if strings.HasPrefix(msg, "模块 ") {
		if idx := strings.Index(msg, marker); idx >= 0 {
			return msg[:idx+len(marker)] + " " + jsEngineErrClass(msg[idx+len(marker):])
		}
	}
	if strings.HasPrefix(msg, "json: unsupported type") {
		return "json: unsupported type"
	}
	if strings.HasPrefix(msg, "json: unsupported value") {
		return "json: unsupported value"
	}
	return jsEngineErrClass(msg)
}

// PortJsModuleNew 创建模块运行时实例（downloader 为 nil），返回句柄；
// 清单解码错误与脚本编译错误以 "ERR:" 内联（编译错误归一为类名）。
func PortJsModuleNew(manifestJSON, script string) string {
	var manifest JSModuleManifest
	if err := json.Unmarshal([]byte(manifestJSON), &manifest); err != nil {
		return "ERR:" + err.Error()
	}
	runtime, err := newJSModuleRuntime(nil, manifest, script)
	if err != nil {
		return "ERR:" + jsModuleLoadErr(manifest.ID, err)
	}
	jsModulePortMu.Lock()
	defer jsModulePortMu.Unlock()
	if jsModulePortInstances == nil {
		jsModulePortInstances = map[string]*jsModuleRuntime{}
	}
	jsModulePortSeq++
	handle := fmt.Sprintf("m%d", jsModulePortSeq)
	jsModulePortInstances[handle] = runtime
	return handle
}

// PortJsModuleFree 释放实例（句柄失效后复用报「实例不存在」）。
func PortJsModuleFree(handle string) string {
	jsModulePortMu.Lock()
	defer jsModulePortMu.Unlock()
	if _, ok := jsModulePortInstances[handle]; !ok {
		return "ERR:实例不存在"
	}
	delete(jsModulePortInstances, handle)
	return "OK"
}

// PortJsModuleCall 按 JSON 传参调用模块导出的函数，返回结果 JSON（与 call
// 的 result 解码口径一致：undefined/null → "null"）。
func PortJsModuleCall(handle, fn, argsJSON string) string {
	runtime, err := jsModulePortGet(handle)
	if err != nil {
		return "ERR:" + err.Error()
	}
	var args []any
	if argsJSON != "" {
		if err := json.Unmarshal([]byte(argsJSON), &args); err != nil {
			return "ERR:" + err.Error()
		}
	}
	var out any
	if err := runtime.call(context.Background(), nil, fn, &out, args...); err != nil {
		return "ERR:" + jsModuleCallErr(err.Error())
	}
	encoded, err := json.Marshal(out)
	if err != nil {
		return "ERR:" + jsModuleCallErr(err.Error())
	}
	return string(encoded)
}

// PortJsModuleHasExport 报告模块是否导出了某个函数（"true"/"false"）。
func PortJsModuleHasExport(handle, name string) string {
	runtime, err := jsModulePortGet(handle)
	if err != nil {
		return "ERR:" + err.Error()
	}
	if runtime.hasExport(name) {
		return "true"
	}
	return "false"
}

// PortJsHostEval 在实例 VM 上执行任意 JS 表达式（可访问 host 全局），
// 返回 json.Marshal(value.Export())。undefined/null → "null"；引擎错误
// 归一为类名，序列化不支持类型归一为 json: unsupported *。
func PortJsHostEval(handle, expr string) string {
	runtime, err := jsModulePortGet(handle)
	if err != nil {
		return "ERR:" + err.Error()
	}
	value, err := runtime.vm.RunString(expr)
	if err != nil {
		return "ERR:" + jsEngineErrClass(err.Error())
	}
	if value == nil || goja.IsUndefined(value) || goja.IsNull(value) {
		return "null"
	}
	raw, err := json.Marshal(value.Export())
	if err != nil {
		return "ERR:" + jsModuleCallErr(err.Error())
	}
	return string(raw)
}

// PortJsMd5 是 host.md5 的直通导出。
func PortJsMd5(data []byte) []byte {
	return hostMd5(data)
}

// PortJsSha256 是 host.sha256 的直通导出。
func PortJsSha256(data []byte) []byte {
	sum := sha256.Sum256(data)
	return sum[:]
}

// PortJsSha512 是 host.sha512 的直通导出（64 字节摘要）。
func PortJsSha512(data []byte) []byte {
	sum := sha512.Sum512(data)
	return sum[:]
}

// PortJsHmacSha256 是 host.hmacSha256 的直通导出（32 字节摘要）。
func PortJsHmacSha256(key, data []byte) []byte {
	return hostHmacSha256(key, data)
}

// PortJsGzipDecompress 是 host.gzipDecompress 的直通导出；解压错误文本为
// Go compress/gzip 私有（不进对拍），统一返回空切片。
func PortJsGzipDecompress(data []byte) []byte {
	plain, err := jsGzipDecompress(data)
	if err != nil {
		return []byte{}
	}
	return plain
}

// PortJsGzipRoundtrip 录制口径：compress→decompress 回读原文（见文件头口径）。
func PortJsGzipRoundtrip(data []byte) []byte {
	compressed, err := jsGzipCompress(data)
	if err != nil {
		return []byte{}
	}
	plain, err := jsGzipDecompress(compressed)
	if err != nil {
		return []byte{}
	}
	return plain
}

// PortJsAesGcmSeal 是 host.aesGcmSeal 的直通导出（extra 为附加认证数据）；
// 密钥/随机数长度错误文本为 Go crypto 私有（不进对拍），统一返回空切片。
func PortJsAesGcmSeal(key, nonce, plain, aad []byte) []byte {
	sealed, err := hostAesGcmSeal(key, nonce, plain, aad)
	if err != nil {
		return []byte{}
	}
	return sealed
}

// PortJsAesGcmOpen 是 host.aesGcmOpen 的直通导出；校验失败返回空切片。
func PortJsAesGcmOpen(key, nonce, sealed, aad []byte) []byte {
	plain, err := hostAesGcmOpen(key, nonce, sealed, aad)
	if err != nil {
		return []byte{}
	}
	return plain
}

// PortJsEcdhP256 是 host.ecdhP256 的直通导出（私钥+对端公钥 → 共享密钥）；
// 密钥无效文本为 Go crypto/ecdh 私有（不进对拍），统一返回空切片。
func PortJsEcdhP256(private, peerPublic []byte) []byte {
	secret, err := hostEcdhP256(private, peerPublic)
	if err != nil {
		return []byte{}
	}
	return secret
}

// PortJsHkdf 是 host.hkdfSha256 的直通导出（ikm/salt/info/长度）；
// 长度无效返回空切片。
func PortJsHkdf(ikm, salt []byte, info []byte, length int64) []byte {
	key, err := hostHkdfSha256(ikm, salt, info, int(length))
	if err != nil {
		return []byte{}
	}
	return key
}

// PortJsChapterId 是 host.chapterId 的直通导出（argsJSON 为 JSON 数组）。
func PortJsChapterId(sourceID, argsJSON string) string {
	var args []any
	if argsJSON != "" {
		if err := json.Unmarshal([]byte(argsJSON), &args); err != nil {
			return "ERR:" + err.Error()
		}
	}
	return hostChapterId(sourceID, args)
}

// PortJsDramaId 是 host.dramaId 的直通导出。
func PortJsDramaId(sourceID, id string) string {
	return hostDramaId(sourceID, id)
}

// PortJsParseUrl 是 host.parseUrl 的直通导出（返回 JSON）。
func PortJsParseUrl(raw string) string {
	payload, err := hostParseUrl(raw)
	if err != nil {
		return "ERR:" + jsModuleCallErr(err.Error())
	}
	return payload
}

// PortJsResolveUrl 是 host.resolveUrl 的直通导出。
func PortJsResolveUrl(baseURL, ref string) string {
	resolved, err := hostResolveUrl(baseURL, ref)
	if err != nil {
		return "ERR:" + jsModuleCallErr(err.Error())
	}
	return resolved
}

// PortJsParseHtml 是 host.parseHtml 的直通导出（返回 JSON 树）。
func PortJsParseHtml(text string) string {
	payload, err := hostParseHtmlTree(text)
	if err != nil {
		return "ERR:" + jsModuleCallErr(err.Error())
	}
	return payload
}

// PortJsMediaMap 是 jsMediaMap 的直通导出（providerMedia JSON → JS 形态 JSON）。
func PortJsMediaMap(mediaJSON string) string {
	var media providerMedia
	if err := json.Unmarshal([]byte(mediaJSON), &media); err != nil {
		return "ERR:" + err.Error()
	}
	encoded, err := json.Marshal(jsMediaMap(media))
	if err != nil {
		return "ERR:" + jsModuleCallErr(err.Error())
	}
	return string(encoded)
}

// ---- 以下为包装层抽出的纯函数主体（原实现内联在 hostObject 闭包里，
// 抽出后原闭包改为委托，行为不变；Rust 侧按这些主体移植）。----

// hostMd5 计算 MD5 摘要。
func hostMd5(data []byte) []byte {
	// 已切 Rust（portapi-jsmodule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustJsmodule.PortJsMd5(data)
}

// hostHmacSha256 计算 HMAC-SHA256 摘要。
func hostHmacSha256(key, data []byte) []byte {
	// 已切 Rust（portapi-jsmodule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustJsmodule.PortJsHmacSha256(key, data)
}

// hostParseUrl 解析地址为字段表（解析失败返回空表）。
func hostParseUrl(raw string) (string, error) {
	// 已切 Rust（portapi-jsmodule-rs）：解析失败同样返回空表；字段表 JSON
	// 由 Rust 序列化（键序与 Go json.Marshal 的字典序一致，对拍口径）。
	return rustJsmodule.PortJsParseUrl(raw), nil
}

// hostResolveUrl 以 base 为基准解析相对地址。
func hostResolveUrl(baseURL, ref string) (string, error) {
	// 已切 Rust（portapi-jsmodule-rs）：解析失败以 "ERR:地址无效" 内联，转回 error。
	out := rustJsmodule.PortJsResolveUrl(baseURL, ref)
	if strings.HasPrefix(out, "ERR:") {
		return "", errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	return out, nil
}

// hostParseHtmlTree 解析 HTML 并输出 JS 侧可遍历的节点树 JSON。
func hostParseHtmlTree(text string) (string, error) {
	// 已切 Rust（portapi-jsmodule-rs）：8MB 上限与解析失败文案在 Rust 侧以
	// "ERR:" 内联，转回 error；moduleHTMLTree 随切换删除。
	out := rustJsmodule.PortJsParseHtml(text)
	if strings.HasPrefix(out, "ERR:") {
		return "", errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	return out, nil
}

// hostAesGcmSeal 用 AES-GCM 加密（aad 为附加认证数据）。
func hostAesGcmSeal(key, nonce, plain, aad []byte) ([]byte, error) {
	// 已切 Rust（portapi-jsmodule-rs）：密钥/随机数长度错误文本为 Go crypto
	// 私有（不进对拍），Rust 侧失败统一返回空切片；成功必含 16 字节认证标，
	// 空切片即失败。moduleGCM 随切换删除。
	sealed := rustJsmodule.PortJsAesGcmSeal(key, nonce, plain, aad)
	if len(sealed) == 0 {
		return nil, errors.New("AES 密钥或随机数长度无效")
	}
	return sealed, nil
}

// hostAesGcmOpen 解开 AES-GCM 密文。
func hostAesGcmOpen(key, nonce, sealed, aad []byte) ([]byte, error) {
	// 已切 Rust（portapi-jsmodule-rs）：校验失败统一返回空切片；空明文属
	// 合法成功形态，但与失败不可区分，按失败口径归一（对拍不含空明文用例）。
	plain := rustJsmodule.PortJsAesGcmOpen(key, nonce, sealed, aad)
	if len(plain) == 0 {
		return nil, errors.New("AES-GCM 校验失败")
	}
	return plain, nil
}

// hostEcdhP256 用私钥与对端公钥协商共享密钥。
func hostEcdhP256(private, peerPublic []byte) ([]byte, error) {
	// 已切 Rust（portapi-jsmodule-rs）：密钥无效文本为 Go crypto/ecdh 私有
	// （不进对拍），失败统一返回空切片；成功必为 32 字节共享密钥。
	secret := rustJsmodule.PortJsEcdhP256(private, peerPublic)
	if len(secret) == 0 {
		return nil, errors.New("ECDH 协商失败")
	}
	return secret, nil
}

// hostHkdfSha256 用 HKDF-SHA256 派生密钥（长度 1..1024）。
func hostHkdfSha256(ikm, salt, info []byte, length int) ([]byte, error) {
	// 已切 Rust（portapi-jsmodule-rs）：长度无效统一返回空切片；成功输出
	// 至少 1 字节，空切片即失败。
	key := rustJsmodule.PortJsHkdf(ikm, salt, info, int64(length))
	if len(key) == 0 {
		return nil, errors.New("HKDF 长度无效")
	}
	return key, nil
}

// hostChapterId 生成分集唯一标识：模块 ID 前缀 + 逐参拼接（":" 连接）。
// 第二参为空串时保留尾冒号（模块用 startsWith 反查分集 key）。
func hostChapterId(sourceID string, args []any) string {
	// 已切 Rust（portapi-jsmodule-rs）：参数经 JSON 序列化跨桥，Rust 侧
	// node_sprint 对齐 Go %v 文本；序列化失败（如 JS 函数值）退回 Go 原拼接。
	encoded, err := json.Marshal(args)
	if err != nil {
		parts := make([]string, 0, len(args)+1)
		parts = append(parts, sourceID)
		for _, argument := range args {
			parts = append(parts, strings.TrimSpace(fmt.Sprintf("%v", argument)))
		}
		return strings.Join(parts, ":")
	}
	return rustJsmodule.PortJsChapterId(sourceID, string(encoded))
}

// hostDramaId 补全剧集标识：已含 ":" 原样返回，否则加模块前缀。
func hostDramaId(sourceID, id string) string {
	// 已切 Rust（portapi-jsmodule-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustJsmodule.PortJsDramaId(sourceID, id)
}

// ---------- 以下为第 79 单元移植面收拢：js_module.go 的模块运行时本体、
// js_module_host.go 的纯计算原语（原文件并入后删除）与
// js_module_host_extras.go 的状态存取/media 转换。函数体逐字搬移，
// 供 goja 兜底路径与 Port* 桥接共用（gate 行数口径 = 本文件）。

func newJSModuleRuntime(d *Downloader, manifest JSModuleManifest, script string) (*jsModuleRuntime, error) {
	runtime := &jsModuleRuntime{
		vm:           goja.New(),
		manifest:     manifest,
		downloader:   d,
		caches:       loadModuleCacheMap(d, manifest.ID),
		reservations: map[string]jsModuleReservation{},
		siteHealth:   map[string]jsModuleSiteHealth{},
	}
	if err := runtime.vm.Set("host", runtime.hostObject()); err != nil {
		return nil, err
	}
	// 模块设备落盘回喂：注册成功后模块调 __native_save_device 存设备，
	// 下次加载经 host.manifest().config.seedDevice 取回复用（契约见 module_device.go）。
	// 没有这一层，App 每次重启都烧一个全新设备号，新生儿号被弹幕接口拒绝
	// 且反复注册触发同 IP 限频——「沙箱绿、真机红」的根因。
	if d != nil {
		if err := runtime.vm.Set("__native_save_device", func(call goja.FunctionCall) goja.Value {
			var device map[string]any
			if err := json.Unmarshal([]byte(call.Argument(0).String()), &device); err != nil {
				return goja.Undefined()
			}
			d.saveModuleDevice(manifest.ID, device)
			return goja.Undefined()
		}); err != nil {
			return nil, err
		}
	}
	wrapped := "(function(){var module={exports:{}};(function(module,exports){\n" + script +
		"\n})(module,module.exports);return module.exports;})()"
	value, err := runtime.vm.RunString(wrapped)
	if err != nil {
		return nil, fmt.Errorf("模块 %s 加载失败: %w", manifest.ID, err)
	}
	runtime.exports = value.ToObject(runtime.vm)
	return runtime, nil
}
func jsBytes(vm *goja.Runtime, value goja.Value) []byte {
	if value == nil || goja.IsUndefined(value) || goja.IsNull(value) {
		return nil
	}
	switch exported := value.Export().(type) {
	case []byte:
		return exported
	case goja.ArrayBuffer:
		return exported.Bytes()
	case string:
		return []byte(exported)
	}
	object := value.ToObject(vm)
	length := int(object.Get("length").ToInteger())
	out := make([]byte, length)
	for index := 0; index < length; index++ {
		out[index] = byte(object.Get(strconv.Itoa(index)).ToInteger())
	}
	return out
}

// jsField/jsFieldString 安全读取 goja 对象字段（原属红果专用运行时，标准模块共用）。
// jsField/jsFieldString 安全读取 goja 对象字段（原属红果专用运行时，标准模块共用）。
func jsField(object *goja.Object, name string) goja.Value {
	if object == nil {
		return goja.Undefined()
	}
	return object.Get(name)
}
func jsFieldString(object *goja.Object, name string) string {
	value := jsField(object, name)
	if value == nil || goja.IsUndefined(value) || goja.IsNull(value) {
		return ""
	}
	return value.String()
}
func jsArgString(args []goja.Value, index int) string {
	if index >= len(args) || args[index] == nil || goja.IsUndefined(args[index]) || goja.IsNull(args[index]) {
		return ""
	}
	return args[index].String()
}
func jsArgInt(args []goja.Value, index int, fallback int64) int64 {
	if index >= len(args) || args[index] == nil || goja.IsUndefined(args[index]) {
		return fallback
	}
	return args[index].ToInteger()
}

// decodeModuleBase64 解码模块传入的 base64 字符串。
// Go 的 base64.StdEncoding.DecodeString 对无 padding 的输入不会报错，而是
// 解出被截断的字节（43 字符解出 63 字节）——黄果 AI 的 edge 握手把 65 字节
// P-256 公钥 base64url 无 padding 下发，模块 base64UrlDecode 先做了 -/ _→+/ /
// 替换但没补 padding，旧实现据此解出残缺公钥，ECDH 协商失败→握手失败→
// 「有目录、点播放没画面」。这里统一补齐 padding，并兼容 url-safe 字符，
// 对已有标准 base64（含 padding）调用无副作用。
func (runtime *jsModuleRuntime) hostObject() map[string]any {
	vm := runtime.vm
	values := func(data []byte) goja.Value { return vm.ToValue(data) }
	sourceID := runtime.manifest.ID
	return map[string]any{
		"source":   sourceID,
		"retries":  func() int { return 3 },
		"maxPages": func() int { return 50 },

		// baseUrl 返回当前生效的基址（宿主覆盖优先，清单兜底）。
		"baseUrl": func() string { return runtime.baseURL() },
		// manifest 暴露清单字段，模块族（一份实现多站点）靠它取站点参数。
		"manifest": func() goja.Value {
			payload := map[string]any{
				"id": runtime.manifest.ID, "name": runtime.manifest.displayName(),
				"version": runtime.manifest.Version, "base": runtime.manifest.baseURL(),
				"referer": runtime.manifest.Referer, "category": runtime.manifest.Category,
			}
			if runtime.manifest.Adult != nil {
				payload["adult"] = *runtime.manifest.Adult
			}
			if len(runtime.manifest.Config) > 0 {
				payload["config"] = runtime.manifest.Config
			}
			// 落盘设备回喂为种子：模块两侧（弹幕引擎与会话状态机）都从
			// config.seedDevice 取已注册身份，避免重启后重复注册烧号。
			if seed := runtime.downloader.moduleSeedDevice(runtime.manifest.ID); seed != nil {
				config := map[string]any{}
				for key, value := range runtime.manifest.Config {
					config[key] = value
				}
				config["seedDevice"] = seed
				payload["config"] = config
			}
			return vm.ToValue(payload)
		},

		"md5": func(call goja.FunctionCall) goja.Value {
			return values(hostMd5(jsBytes(vm, call.Argument(0))))
		},
		"sha256": func(call goja.FunctionCall) goja.Value {
			sum := sha256.Sum256(jsBytes(vm, call.Argument(0)))
			return values(sum[:])
		},
		// sha512 输出 64 字节摘要。官方红果模块 1.0.7 的备用线路地址解密
		// （sha512(sha512(key_seed) + 盐) 派生 AES 密钥）依赖它。
		"sha512": func(call goja.FunctionCall) goja.Value {
			sum := sha512.Sum512(jsBytes(vm, call.Argument(0)))
			return values(sum[:])
		},
		// hmacSha256(key, data) 输出 32 字节摘要。黄豆/真果·鉴等站点的请求签名
		// 依赖 HMAC-SHA256，host 直接提供，模块无需自己实现。
		"hmacSha256": func(call goja.FunctionCall) goja.Value {
			return values(hostHmacSha256(jsBytes(vm, call.Argument(0)), jsBytes(vm, call.Argument(1))))
		},
		// gzipCompress / gzipDecompress 用标准 gzip。黄豆请求体压缩/响应解压依赖它。
		"gzipCompress": func(call goja.FunctionCall) goja.Value {
			compressed, err := jsGzipCompress(jsBytes(vm, call.Argument(0)))
			if err != nil {
				panic(vm.NewGoError(err))
			}
			return values(compressed)
		},
		"gzipDecompress": func(call goja.FunctionCall) goja.Value {
			plain, err := jsGzipDecompress(jsBytes(vm, call.Argument(0)))
			if err != nil {
				panic(vm.NewGoError(err))
			}
			return values(plain)
		},
		"hexEncode": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(hex.EncodeToString(jsBytes(vm, call.Argument(0))))
		},
		"hexDecode": func(call goja.FunctionCall) goja.Value {
			decoded, _ := hex.DecodeString(strings.TrimSpace(jsArgString(call.Arguments, 0)))
			return values(decoded)
		},
		"base64Encode": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(base64.StdEncoding.EncodeToString(jsBytes(vm, call.Argument(0))))
		},
		"base64Decode": func(call goja.FunctionCall) goja.Value {
			decoded, _ := decodeModuleBase64(jsArgString(call.Arguments, 0))
			return values(decoded)
		},
		"utf8Encode": func(call goja.FunctionCall) goja.Value {
			return values([]byte(jsArgString(call.Arguments, 0)))
		},
		"utf8Decode": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(strings.ToValidUTF8(string(jsBytes(vm, call.Argument(0))), "�"))
		},
		"randomBytes": func(call goja.FunctionCall) goja.Value {
			size := int(jsArgInt(call.Arguments, 0, 16))
			if size < 0 || size > 1<<16 {
				size = 16
			}
			buf := make([]byte, size)
			_, _ = rand.Read(buf)
			return values(buf)
		},
		"aesCbcEncrypt": func(call goja.FunctionCall) goja.Value {
			return values(jsAESCBCEncrypt(jsBytes(vm, call.Argument(0)), jsBytes(vm, call.Argument(1)), jsBytes(vm, call.Argument(2))))
		},
		"aesCbcDecrypt": func(call goja.FunctionCall) goja.Value {
			return values(jsAESCBCDecrypt(jsBytes(vm, call.Argument(0)), jsBytes(vm, call.Argument(1)), jsBytes(vm, call.Argument(2))))
		},
		"isKnown": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(runtime.hostIsKnown(jsArgString(call.Arguments, 0)))
		},
		"preserveIntegers": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(preserveIntegers(jsArgString(call.Arguments, 0)))
		},
		"catalogContext": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(runtime.hostCatalogContext())
		},
		"reportProgress": func(call goja.FunctionCall) goja.Value {
			runtime.hostReportProgress(call.Argument(0))
			return goja.Undefined()
		},
		"reserve": func(call goja.FunctionCall) goja.Value {
			address := jsArgString(call.Arguments, 0)
			lane := ""
			if object := call.Argument(1); object != nil && !goja.IsUndefined(object) && !goja.IsNull(object) {
				lane = object.String()
			}
			return vm.ToValue(runtime.reserve(address, lane))
		},
		"finishMedia": func(call goja.FunctionCall) goja.Value { return call.Argument(0) },
		"parseHtml":   runtime.hostParseHtml,
		"resolveUrl":  runtime.hostResolveUrl,
		// 上游 guoapp-modules 官方模块用到的补充原语。
		"prepareWebMedia": runtime.hostPrepareWebMedia,
		"fetchPlaylist":   runtime.hostFetchPlaylist,
		"preferredSite":   runtime.hostPreferredSite,
		// P1 站点池：候选池 + 健康记忆，模块探活不再各自造轮子。
		"preferredSites": runtime.hostPreferredSites,
		"reportSite":     runtime.hostReportSite,
		"log":            runtime.hostLog,
		"saveState": func(call goja.FunctionCall) goja.Value {
			if err := runtime.jsSaveState(jsArgString(call.Arguments, 0), jsArgString(call.Arguments, 1)); err != nil {
				panic(vm.NewGoError(err))
			}
			return goja.Undefined()
		},
		"loadState": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(runtime.jsLoadState(jsArgString(call.Arguments, 0)))
		},
		"aesGcmSeal":      runtime.hostAESGCMSeal,
		"aesGcmOpen":      runtime.hostAESGCMOpen,
		"ecdhP256KeyPair": runtime.hostECDHKeyPair,
		"ecdhP256":        runtime.hostECDH,
		"hkdfSha256":      runtime.hostHKDF,
		// chapterId 生成分集唯一标识，格式对齐 provider.ChapterID(source, sourceID, key)：
		// 模块 ID 作 source 前缀 + 传入的站点 ID + 分集 key，用 ":" 拼接。
		// 曾只取第一参数（站点 ID），导致同一剧所有分集 id 相同，被 uniqueChapters
		// 去重成 1 集（黄果 AI / 黄果视频 等在线模块「只有 1 集」根因）。
		// 第二参数传空串时保留尾冒号，供模块用 startsWith(prefix) 反查分集 key。
		"chapterId": func(call goja.FunctionCall) goja.Value {
			args := make([]any, 0, len(call.Arguments))
			for _, argument := range call.Arguments {
				args = append(args, argument.Export())
			}
			return vm.ToValue(hostChapterId(sourceID, args))
		},
		"dramaId": func(call goja.FunctionCall) goja.Value {
			return vm.ToValue(hostDramaId(sourceID, jsArgString(call.Arguments, 0)))
		},
		"parseUrl": func(call goja.FunctionCall) goja.Value {
			payload, err := hostParseUrl(jsArgString(call.Arguments, 0))
			if err != nil {
				panic(vm.NewGoError(err))
			}
			var decoded any
			_ = json.Unmarshal([]byte(payload), &decoded)
			return vm.ToValue(decoded)
		},
		"exclusive": func(call goja.FunctionCall) goja.Value {
			runtime.exclusiveMu.Lock()
			defer runtime.exclusiveMu.Unlock()
			fn, ok := goja.AssertFunction(call.Argument(0))
			if !ok {
				return goja.Undefined()
			}
			value, err := fn(goja.Undefined())
			if err != nil {
				panic(vm.NewGoError(err))
			}
			return value
		},
		"cacheGet": func(call goja.FunctionCall) goja.Value {
			value, found := runtime.cacheGet(jsArgString(call.Arguments, 0))
			if !found {
				return goja.Null()
			}
			return vm.ToValue(value)
		},
		"cacheSet": func(call goja.FunctionCall) goja.Value {
			ttl := time.Duration(jsArgInt(call.Arguments, 2, 0)) * time.Millisecond
			value := ""
			if argument := call.Argument(1); argument != nil && !goja.IsUndefined(argument) && !goja.IsNull(argument) {
				value = argument.String()
			}
			if err := runtime.cacheSet(jsArgString(call.Arguments, 0), value, ttl); err != nil {
				panic(vm.NewGoError(err))
			}
			return goja.Undefined()
		},
		"sleep": func(call goja.FunctionCall) goja.Value {
			ms := jsArgInt(call.Arguments, 0, 0)
			if ms <= 0 {
				return goja.Undefined()
			}
			timer := time.NewTimer(time.Duration(ms) * time.Millisecond)
			defer timer.Stop()
			select {
			case <-timer.C:
			case <-runtime.parentContext().Done():
			}
			return goja.Undefined()
		},
		"fetch":     runtime.hostFetch,
		"fetchText": runtime.hostFetchText,
	}
}

// jsGzipCompress / jsGzipDecompress 为 JS 模块提供标准 gzip 能力，
// 供需要压缩请求体或解压响应的站点（如黄豆）使用。
func jsGzipCompress(data []byte) ([]byte, error) {
	var out bytes.Buffer
	writer := gzip.NewWriter(&out)
	if _, err := writer.Write(data); err != nil {
		_ = writer.Close()
		return nil, err
	}
	if err := writer.Close(); err != nil {
		return nil, err
	}
	return out.Bytes(), nil
}
func jsGzipDecompress(data []byte) ([]byte, error) {
	// 已切 Rust（portapi-jsmodule-rs）：多成员 gzip、读满 8MB 为止；解压
	// 错误文本为 Go compress/gzip 私有（不进对拍），Rust 侧失败统一返回
	// 空切片，转回 error（合法空内容与失败不可区分，按失败口径归一）。
	plain := rustJsmodule.PortJsGzipDecompress(data)
	if len(plain) == 0 {
		return nil, errors.New("gzip 解压失败")
	}
	return plain, nil
}

// call 按 JSON 传参调用模块导出的函数，并把返回值解码进 result。
// ctx 与 host 是本次调用的上下文与宿主：模块发请求时沿用它们，
// 后台预取标记（冷却表隔离）与优选域名才不会丢。
//
// moduleCallTimeout 是单次模块调用的硬上限：模块脚本若在纯计算里空转
// （不经过带超时的 host 请求），会把 callMu 长期占住，该模块后续所有
// 调用全部排队卡死——表现为点了一个坏片子后同源全部不能播。到点中断
// 脚本并按普通失败返回，调用方走既有回退。
const moduleCallTimeout = 60 * time.Second

// moduleInterruptGrace 是中断后等待残脚本退出的宽限期：脚本卡在不感知
// 取消的原生绑定里时，中断信号无效，超过宽限期即判运行时损坏。
const moduleInterruptGrace = 10 * time.Second

func (runtime *jsModuleRuntime) call(ctx context.Context, host provider.Host, function string, result any, args ...any) (err error) {
	// 运行时已损坏（此前有脚本卡死未退出）时快速失败，不再排队等锁。
	if runtime.broken.Load() {
		return fmt.Errorf("模块 %s 已因执行卡死被停用，请重启应用后重试", runtime.manifest.displayName())
	}
	runtime.callMu.Lock()
	defer runtime.callMu.Unlock()
	runtime.host = host
	runtime.ctx = ctx
	// 模块脚本里的 host 原语 panic 不应掀翻整个 App：转成普通错误。
	defer func() {
		if recovered := recover(); recovered != nil {
			err = fmt.Errorf("模块 %s 执行 %s 失败：%v", runtime.manifest.displayName(), function, recovered)
		}
	}()
	fn, ok := goja.AssertFunction(runtime.exports.Get(function))
	if !ok {
		return fmt.Errorf("模块 %s 未实现 %s", runtime.manifest.displayName(), function)
	}
	encoded, err := json.Marshal(args)
	if err != nil {
		return err
	}
	var decoded []any
	if err := json.Unmarshal(encoded, &decoded); err != nil {
		return err
	}
	values := make([]goja.Value, len(decoded))
	for index, item := range decoded {
		values[index] = runtime.vm.ToValue(item)
	}
	// goja 运行时不是并发安全的：脚本在独立 goroutine 里跑，超时先中断、
	// 等它退出后才释放 callMu，避免下一个调用与残脚本同跑一个 VM。
	type moduleCallOutcome struct {
		value goja.Value
		err   error
	}
	done := make(chan moduleCallOutcome, 1)
	go func() {
		defer func() {
			if recovered := recover(); recovered != nil {
				done <- moduleCallOutcome{err: fmt.Errorf("模块 %s 执行 %s 失败：%v", runtime.manifest.displayName(), function, recovered)}
			}
		}()
		value, callErr := fn(goja.Undefined(), values...)
		done <- moduleCallOutcome{value: value, err: callErr}
	}()
	var value goja.Value
	timer := time.NewTimer(moduleCallTimeout)
	defer timer.Stop()
	select {
	case outcome := <-done:
		value, err = outcome.value, outcome.err
	case <-timer.C:
		runtime.vm.Interrupt(errors.New("模块执行超时"))
		// 中断只对 JS 指令生效：脚本若卡在不感知取消的原生绑定里（如无
		// 期限网络请求），goroutine 不会退出，无限等它会让 callMu 永久
		// 占死、该模块后续所有调用排队卡死。只再等一个宽限期；仍不退出
		// 就置损坏标记并故意不释放 callMu（残脚本还在同一 VM 里跑，放锁
		// 会并发使用 VM），后续调用靠 broken 快速失败。
		select {
		case outcome := <-done:
			value, err = outcome.value, outcome.err
		case <-time.After(moduleInterruptGrace):
			runtime.broken.Store(true)
			return fmt.Errorf("模块 %s 执行 %s 超时且无法中断，已停用该模块直到重启应用", runtime.manifest.displayName(), function)
		}
	}
	if err != nil {
		return err
	}
	if result == nil || value == nil || goja.IsUndefined(value) || goja.IsNull(value) {
		return nil
	}
	raw, err := json.Marshal(value.Export())
	if err != nil {
		return err
	}
	return json.Unmarshal(raw, result)
}

// hasExport 报告模块是否导出了某个函数。Provider 的可选接口（取流、分页搜索、
// 服务端排序）按导出情况装配：模块没导出 resolveMedia 时走核心通用的
// 「章节播放页解析」链路，而不是直接失败。
// hasExport 报告模块是否导出了某个函数。Provider 的可选接口（取流、分页搜索、
// 服务端排序）按导出情况装配：模块没导出 resolveMedia 时走核心通用的
// 「章节播放页解析」链路，而不是直接失败。
func (runtime *jsModuleRuntime) hasExport(name string) bool {
	// 损坏的运行时按「未导出」处理：调用方走内置回退，而不是排队卡死。
	if runtime.broken.Load() {
		return false
	}
	runtime.callMu.Lock()
	defer runtime.callMu.Unlock()
	if runtime.exports == nil {
		return false
	}
	value := runtime.exports.Get(name)
	if value == nil || goja.IsUndefined(value) || goja.IsNull(value) {
		return false
	}
	_, ok := goja.AssertFunction(value)
	return ok
}

const (
	// moduleCacheEntries 单模块共享缓存的最大条目数。
	moduleCacheEntries = 512
	// moduleCacheValueBytes 单条缓存的最大字节数。
	moduleCacheValueBytes = 1 << 20
	// moduleRandomBytes randomBytes 的上限。
	moduleRandomBytes = 1024
	// moduleDerivedBytes HKDF 派生字节数的上限。
	moduleDerivedBytes = 1024
	// moduleHTMLBytes parseHtml 的输入上限。
	moduleHTMLBytes = 8 << 20
	// moduleReserveTTL 预约票据的有效期：超时未消费即作废。
	moduleReserveTTL = 30 * time.Second
)

// jsModuleCacheEntry 是共享缓存的一条记录（带过期时间）。
type jsModuleCacheEntry struct {
	value   string
	expires time.Time
}

// jsModuleCachePersisted 是共享缓存的落盘形态（module_cache.go 契约）：
// expires_ms 为 0 表示不过期。
type jsModuleCachePersisted struct {
	Value     string `json:"value"`
	ExpiresMs int64  `json:"expires_ms,omitempty"`
}

// preserveIntegers/jsModuleLaneOf 已迁至 portapi_jsmanifest.go
// （第 70 单元迁移单元文件）。

// hostParseHtml 解析 HTML，返回节点树。
func (runtime *jsModuleRuntime) hostParseHtml(call goja.FunctionCall) goja.Value {
	payload, err := hostParseHtmlTree(jsArgString(call.Arguments, 0))
	if err != nil {
		panic(runtime.vm.NewGoError(err))
	}
	var decoded any
	_ = json.Unmarshal([]byte(payload), &decoded)
	return runtime.vm.ToValue(decoded)
}

// hostResolveUrl 以 base 为基准解析相对地址。
func (runtime *jsModuleRuntime) hostResolveUrl(call goja.FunctionCall) goja.Value {
	resolved, err := hostResolveUrl(jsArgString(call.Arguments, 0), jsArgString(call.Arguments, 1))
	if err != nil {
		panic(runtime.vm.NewGoError(err))
	}
	return runtime.vm.ToValue(resolved)
}

// moduleCBC 校验 AES-CBC 的密钥、向量与数据长度。
func moduleCBC(key, iv, data []byte) (cipher.Block, []byte, []byte, error) {
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, nil, nil, errors.New("AES 密钥长度无效")
	}
	if len(iv) != aes.BlockSize || len(data)%aes.BlockSize != 0 {
		return nil, nil, nil, errors.New("AES 向量或数据长度无效")
	}
	return block, iv, data, nil
}

// hostAESGCMSeal 用 AES-GCM 加密（extra 作为附加认证数据）。
func (runtime *jsModuleRuntime) hostAESGCMSeal(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	sealed, err := hostAesGcmSeal(jsBytes(vm, call.Argument(0)), jsBytes(vm, call.Argument(1)),
		jsBytes(vm, call.Argument(2)), jsBytes(vm, call.Argument(3)))
	if err != nil {
		panic(vm.NewGoError(err))
	}
	return vm.ToValue(sealed)
}

// hostAESGCMOpen 解开 AES-GCM 密文。
func (runtime *jsModuleRuntime) hostAESGCMOpen(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	plain, err := hostAesGcmOpen(jsBytes(vm, call.Argument(0)), jsBytes(vm, call.Argument(1)),
		jsBytes(vm, call.Argument(2)), jsBytes(vm, call.Argument(3)))
	if err != nil {
		panic(vm.NewGoError(err))
	}
	return vm.ToValue(plain)
}

// hostECDHKeyPair 生成一对 ECDH P-256 密钥。
func (runtime *jsModuleRuntime) hostECDHKeyPair(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	private, err := ecdh.P256().GenerateKey(rand.Reader)
	if err != nil {
		panic(vm.NewGoError(err))
	}
	pair := vm.NewObject()
	_ = pair.Set("privateKey", vm.ToValue(private.Bytes()))
	_ = pair.Set("publicKey", vm.ToValue(private.PublicKey().Bytes()))
	return pair
}

// hostECDH 用私钥与对端公钥协商共享密钥。
func (runtime *jsModuleRuntime) hostECDH(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	secret, err := hostEcdhP256(jsBytes(vm, call.Argument(0)), jsBytes(vm, call.Argument(1)))
	if err != nil {
		panic(vm.NewGoError(err))
	}
	return vm.ToValue(secret)
}

// hostHKDF 用 HKDF-SHA256 派生密钥。
func (runtime *jsModuleRuntime) hostHKDF(call goja.FunctionCall) goja.Value {
	vm := runtime.vm
	length := int(jsArgInt(call.Arguments, 3, 0))
	key, err := hostHkdfSha256(jsBytes(vm, call.Argument(0)), jsBytes(vm, call.Argument(1)), jsBytes(vm, call.Argument(2)), length)
	if err != nil {
		panic(vm.NewGoError(err))
	}
	return vm.ToValue(key)
}

// cacheGet 取共享缓存；过期即视为未命中。
func (runtime *jsModuleRuntime) cacheGet(key string) (string, bool) {
	runtime.cacheMu.Lock()
	defer runtime.cacheMu.Unlock()
	entry, found := runtime.caches[key]
	if !found {
		return "", false
	}
	if !entry.expires.IsZero() && !time.Now().Before(entry.expires) {
		delete(runtime.caches, key)
		return "", false
	}
	return entry.value, true
}

// cacheSet 写共享缓存；ttl 为毫秒，0 表示不过期。超出上限时报错。
func (runtime *jsModuleRuntime) cacheSet(key, value string, ttl time.Duration) error {
	runtime.cacheMu.Lock()
	defer runtime.cacheMu.Unlock()
	if value == "" {
		delete(runtime.caches, key)
		return nil
	}
	if len(value) > moduleCacheValueBytes {
		return errors.New("缓存内容过大")
	}
	if _, found := runtime.caches[key]; !found && len(runtime.caches) >= moduleCacheEntries {
		now := time.Now()
		for name, entry := range runtime.caches {
			if !entry.expires.IsZero() && !now.Before(entry.expires) {
				delete(runtime.caches, name)
			}
		}
		for name, entry := range runtime.caches {
			if len(runtime.caches) < moduleCacheEntries {
				break
			}
			if !entry.expires.IsZero() {
				delete(runtime.caches, name)
			}
		}
		if len(runtime.caches) >= moduleCacheEntries {
			return errors.New("不过期的缓存项过多")
		}
	}
	entry := jsModuleCacheEntry{value: value}
	if ttl > 0 {
		entry.expires = time.Now().Add(ttl)
	}
	runtime.caches[key] = entry
	// 落盘：会话类条目（如黄果旧版访客会话）重启后由此恢复，避免反复注册烧号。
	runtime.downloader.saveModuleCache(runtime.manifest.ID, runtime.caches)
	return nil
}

// reserve 预约一次请求：按 lane（缺省用域名）记账并返回票据号。
//
// 与上游的差别：上游把预约名额交给宿主统一限流；这里的请求本身已经过核心
// 限流器（fetch 走 doPreparedCatalogRequest），预约只用于让模块能声明
// "这一批请求属于同一条车道"，并在实际发请求时消费掉票据，避免同车道并发。
func (runtime *jsModuleRuntime) reserve(address, lane string) uint64 {
	if strings.TrimSpace(lane) == "" {
		lane = jsModuleLaneOf(address)
	}
	runtime.reserveMu.Lock()
	defer runtime.reserveMu.Unlock()
	now := time.Now()
	for name, entry := range runtime.reservations {
		if now.After(entry.expires) {
			delete(runtime.reservations, name)
		}
	}
	entry := runtime.reservations[lane]
	if entry.count == 0 {
		entry.expires = now.Add(moduleReserveTTL)
	}
	entry.count++
	runtime.reservations[lane] = entry
	runtime.reserveTicket++
	return runtime.reserveTicket
}

// consumeReservation 消费一张预约票据：请求的域名属于被预约的车道时记一次。
func (runtime *jsModuleRuntime) consumeReservation(address string) {
	lane := jsModuleLaneOf(address)
	runtime.reserveMu.Lock()
	defer runtime.reserveMu.Unlock()
	entry, found := runtime.reservations[lane]
	if !found || entry.count <= 0 {
		return
	}
	entry.count--
	if entry.count <= 0 {
		delete(runtime.reservations, lane)
		return
	}
	runtime.reservations[lane] = entry
}

// jsModuleLaneOf 已迁至 portapi_jsmanifest.go（第 70 单元迁移单元文件）。

// hostCatalogContext 告诉模块本次调用处于什么上下文：是否分页续取、是否后台。
func (runtime *jsModuleRuntime) hostCatalogContext() map[string]any {
	more, _ := runtime.ctx.Value(libraryMoreKey{}).(bool)
	background, _ := runtime.ctx.Value(backgroundCatalogKey{}).(bool)
	return map[string]any{"more": more, "background": background}
}

// hostIsKnown 报告剧集是否已在库（模块据此跳过已入库的条目）。
func (runtime *jsModuleRuntime) hostIsKnown(id string) bool {
	known, _ := runtime.ctx.Value(libraryKnownKey{}).(map[string]bool)
	return known[id]
}

// hostReportProgress 让模块上报抓取进度（写进剧库进度）。
func (runtime *jsModuleRuntime) hostReportProgress(items goja.Value) {
	var dramas []Drama
	raw, err := json.Marshal(items.Export())
	if err != nil {
		return
	}
	if json.Unmarshal(raw, &dramas) != nil {
		return
	}
	reportLibraryProgress(runtime.ctx, runtime.manifest.ID, dramas, nil, false)
}

// jsStatePath 返回模块状态文件绝对路径。状态按模块 id + key 隔离，
// 落在模块目录的 state 子目录（随模块数据一起备份/清理）。
// 键校验只拒路径分隔符与 NUL：键最终拼成单个文件名（key + ".json"），
// 不含分隔符就无法穿越。此前两轮误拒：先连点号一起拒，「dp.lines.<id>」
// 这类带点键全部落盘静默失败（线路缓存/会话 cookie 重启即失）；点号放行后
// 原始字符串 `/\\\x00` 里仍残留字面量 x 与 0，含这两字符的键（如
// 「dp.lines.120」）继续被拒。改用解释字符串，字符集收敛为 / \ NUL。
func (runtime *jsModuleRuntime) jsStatePath(key string) (string, error) {
	key = strings.TrimSpace(key)
	if key == "" || strings.ContainsAny(key, "/\\\x00") {
		return "", errors.New("状态键无效")
	}
	root := jsModuleRootPath
	if root == "" {
		return "", errors.New("模块目录未初始化")
	}
	dir := filepath.Join(root, runtime.manifest.ID, "state")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return "", err
	}
	return filepath.Join(dir, key+".json"), nil
}

// jsSaveState 持久化模块状态字符串（空值即删除）。
// jsSaveState 持久化模块状态字符串（空值即删除）。
func (runtime *jsModuleRuntime) jsSaveState(key, value string) error {
	path, err := runtime.jsStatePath(key)
	if err != nil {
		return err
	}
	if value == "" {
		if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
		return nil
	}
	return os.WriteFile(path, []byte(value), 0o600)
}

// jsLoadState 读取模块状态字符串，缺失返回空串。
// jsLoadState 读取模块状态字符串，缺失返回空串。
func (runtime *jsModuleRuntime) jsLoadState(key string) string {
	path, err := runtime.jsStatePath(key)
	if err != nil {
		return ""
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		return ""
	}
	if len(raw) > 256<<10 {
		return ""
	}
	return string(raw)
}

// jsProviderMediaFromValue 把 JS 传来的 media 对象转成核心 providerMedia。
// jsProviderMediaFromValue 把 JS 传来的 media 对象转成核心 providerMedia。
func jsProviderMediaFromValue(vm *goja.Runtime, value goja.Value, seen int) providerMedia {
	var out providerMedia
	if value == nil || goja.IsUndefined(value) || goja.IsNull(value) || seen > 8 {
		return out
	}
	obj := value.ToObject(vm)
	get := func(key string) string {
		v := obj.Get(key)
		if v == nil || goja.IsUndefined(v) || goja.IsNull(v) {
			return ""
		}
		return v.String()
	}
	out.URL = get("url")
	out.Referer = get("referer")
	out.Label = get("label")
	// official：官方线标记（真果·鉴票据线）。布尔字段缺失/非 true 均按 false，
	// 与 Dart 侧 routeOfficial 的解析口径一致。
	if v := obj.Get("official"); v != nil && !goja.IsUndefined(v) && !goja.IsNull(v) {
		if declared, ok := v.Export().(bool); ok {
			out.Official = declared
		}
	}
	if duration := get("durationMs"); duration != "" {
		if ms, err := strconv.ParseInt(duration, 10, 64); err == nil {
			out.Duration = time.Duration(ms) * time.Millisecond
		}
	}
	if quality := get("quality"); quality != "" {
		if q, err := strconv.Atoi(quality); err == nil {
			out.Quality = q
		}
	}
	if creds := obj.Get("credentials"); creds != nil && !goja.IsUndefined(creds) && !goja.IsNull(creds) {
		cobj := creds.ToObject(vm)
		cget := func(key string) string {
			v := cobj.Get(key)
			if v == nil || goja.IsUndefined(v) || goja.IsNull(v) {
				return ""
			}
			return v.String()
		}
		out.credentials = &providerMediaCredentials{
			cookie:    cget("cookie"),
			origin:    cget("origin"),
			referer:   cget("referer"),
			userAgent: cget("userAgent"),
		}
		// expiresMs：凭证过期时刻（Unix 毫秒，0/缺省表示未知）。此前未解析，
		// 过期判断与播放计划的有效期拿不到模块声明的到期时间。
		if raw := cobj.Get("expiresMs"); raw != nil && !goja.IsUndefined(raw) && !goja.IsNull(raw) {
			if ms, ok := raw.Export().(int64); ok && ms > 0 {
				out.credentials.expires = time.UnixMilli(ms)
			} else if f, ok := raw.Export().(float64); ok && f > 0 {
				out.credentials.expires = time.UnixMilli(int64(f))
			}
		}
		// omitFetchMetadata：布尔声明，个别 CDN 见到 Sec-Fetch 头直接断连。
		if v := cobj.Get("omitFetchMetadata"); v != nil && !goja.IsUndefined(v) && !goja.IsNull(v) {
			if declared, ok := v.Export().(bool); ok {
				out.credentials.omitFetchMetadata = declared
			}
		}
	}
	if variants := obj.Get("variants"); variants != nil && !goja.IsUndefined(variants) && !goja.IsNull(variants) {
		if arr, ok := variants.Export().([]any); ok {
			for _, item := range arr {
				out.Variants = append(out.Variants, jsProviderMediaFromValue(vm, vm.ToValue(item), seen+1))
			}
		}
	}
	return out
}

// jsMediaMap 把核心 providerMedia 转成 JS 对象 map（与 resolveMedia 同构）。
func jsMediaMap(media providerMedia) map[string]any {
	obj := map[string]any{
		"url":        media.URL,
		"referer":    media.Referer,
		"playlist":   media.Playlist,
		"quality":    media.Quality,
		"durationMs": media.Duration.Milliseconds(),
	}
	// label/official：线路名与官方线标记随取流结果回传模块。此前缺这两个
	// 字段，prepareWebMedia 往返一圈后线路名被剥掉，起播线路表整列无名、
	// 官方分组缺席（线路面板只能显示「线路 N」）。
	if media.Label != "" {
		obj["label"] = media.Label
	}
	if media.Official {
		obj["official"] = true
	}
	if len(media.HLSKey) > 0 {
		obj["hlsKey"] = media.HLSKey
	}
	if len(media.CENCKey) > 0 {
		obj["cencKey"] = media.CENCKey
	}
	// credentials：播放凭证随取流结果回传模块。缺了它，prepareWebMedia
	// 往返一圈后签名 Cookie 被剥掉，模块再返回时防盗链 CDN 判 403。
	if media.credentials != nil {
		credentials := map[string]any{
			"cookie": media.credentials.cookie,
			"origin": media.credentials.origin,
		}
		if media.credentials.referer != "" {
			credentials["referer"] = media.credentials.referer
		}
		if media.credentials.userAgent != "" {
			credentials["userAgent"] = media.credentials.userAgent
		}
		if !media.credentials.expires.IsZero() {
			credentials["expiresMs"] = media.credentials.expires.UnixMilli()
		}
		if media.credentials.omitFetchMetadata {
			credentials["omitFetchMetadata"] = true
		}
		obj["credentials"] = credentials
	}
	if len(media.Variants) > 0 {
		variants := make([]any, 0, len(media.Variants))
		for _, variant := range media.Variants {
			variants = append(variants, jsMediaMap(variant))
		}
		obj["variants"] = variants
	}
	return obj
}

// jsMediaValue 把核心 providerMedia 转成 JS 模块可消费的对象。
