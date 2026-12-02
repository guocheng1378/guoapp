package core

// 黄豆短剧加密 API 客户端子集：从第 64 单元 Rust 迁移前的 provider_huangdou.go
// 恢复（该次迁移把编排层连同调用方一起删了，榜单 /drama/rank 断链）。
// 只保留榜单需要的 call 链路；详情/播放/VIP 等编排仍由模块或后续恢复承接。

import (
	"bytes"
	"compress/gzip"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync/atomic"
	"time"
)

const (
	huangdouBaseURL    = "https://seiopcc.icu"
	huangdouVersion    = "2.0.0"
	huangdouDeviceType = "web"

	// huangdouPreferredTimeout 首阶段只打「已学/已配置优选域名」的超时预算。
	huangdouPreferredTimeout = 5 * time.Second
)

// huangdouPlatformKeys — 黄豆短剧加密平台 key 列表（xiadasy/qx-scripts 2026-09 V6）。
// 不同镜像节点可能用不同 key；请求/响应必须用同一个 key 加解密。
// 首 key 为主用，其余 key 在第一个 key 解密失败时降级尝试。
var huangdouPlatformKeys = []string{
	"7961beb44246e3012ce228d6b5ced05a",
	"6be13f303785864aac6a6cc2cb3c9dc6",
	"c10ca2986a31fb46d4481ce8631c2725",
}

// huangdouAPIMirrors — 黄豆短剧站源镜像池（2026-10 双线路全活）。
// 线路 A：hdou api.js（CF Pages 版）里的 10 个 host，由 Cloudflare 代理后端。
// 线路 B：d.txt 解密出的 7 个新 mirror（seiopcc/halobloom/mintgate 等）。
// 所有 17 个 host 均存活：POST /api/drama/{navList,list,rank,detail,play} 加密 API + GET /api/drama/hls/{id}/{seq}/play.m3u8?line=free|vip 直出。
// 并行探测，第一个成功胜出。
var huangdouAPIMirrors = []string{
	// 线路 A：hdou api.js（CF Pages）
	"ahgehbki.cc",
	"jpgrmkkn.cc",
	"ufufukpq.cc",
	"nhuhkizw.cc",
	"hddj01.com",
	"hddj02.com",
	"hddj03.com",
	"hddj08.com",
	"hddj09.com",
	"hddj22.com",
	// 线路 B：d.txt 解密新 mirror
	"seiopcc.icu",
	"halobloom.cc",
	"mintgate.top",
	"vtqzwlyffd.cc",
	"bikhonslkt.cc",
	"mclkhiskya.cc",
	"momodrift.top",
}

// huangdouQuickHosts — 并行快速探测池（17 个 host 双线路）。
// 不共享 context，各自独立超时，第一个成功胜出。
func huangdouQuickHosts() []string {
	return huangdouAPIMirrors
}

type huangdouAPIClient struct {
	d         *Downloader
	host      string
	sessionID string
	deviceID  string
}

func newHuangdouAPIClient(d *Downloader) *huangdouAPIClient {
	id := randomHex(16)
	if id == "" {
		id = strconv.FormatInt(time.Now().UnixNano(), 16)
	}
	host := d.providerBaseURL(sourceHuangdou)
	d.providerMu.Lock()
	if preferred := d.providerHosts[sourceHuangdou]; preferred != "" {
		host = preferred
	}
	d.providerMu.Unlock()
	return &huangdouAPIClient{d: d, host: host, sessionID: id, deviceID: id}
}

func huangdouHostName(raw string) string {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return ""
	}
	if !strings.Contains(trimmed, "://") {
		return strings.TrimRight(trimmed, "/")
	}
	parsed, err := url.Parse(trimmed)
	if err != nil {
		return ""
	}
	return parsed.Host
}

// huangdouProbeCandidates 扩散阶段的镜像池：排除首阶段已试过的同一 hostname，
// 避免对刚失败的那个域名立刻重复请求。
func huangdouProbeCandidates(current string) []string {
	tried := huangdouHostName(current)
	candidates := make([]string, 0, len(huangdouAPIMirrors))
	for _, host := range huangdouQuickHosts() {
		if tried != "" && strings.EqualFold(host, tried) {
			continue
		}
		candidates = append(candidates, host)
	}
	return candidates
}

// 只有用户手动配置 HuangdouURL 时才走串行单 host。
// 否则分两阶段：先打已学优选域名，失败再并发扩散全池——后者保证「任一镜像可用
// 即成功」的能力不变，前者避免每个 API 调用都打满 17 个 host（每个 host 还要
// 串行试 3 个 platform key，最坏 51 个请求/次）。
// 外层 ctx 预算紧张时跳过首阶段，直接并发抢最快镜像（保持原有抢快特性）。
func (c *huangdouAPIClient) call(ctx context.Context, path string, data map[string]any, out *any) error {
	if c.d.cfg.HuangdouURL != "" {
		return c.callOnceAllKeys(ctx, path, data, out)
	}
	var preferredErr error
	budget := huangdouPreferredTimeout
	if deadline, ok := ctx.Deadline(); ok && time.Until(deadline) < budget*2 {
		budget = 0
	}
	if host := strings.TrimSpace(c.host); host != "" && budget > 0 {
		probeCtx, cancel := context.WithTimeout(ctx, budget)
		var dec any
		preferred := *c
		preferred.host = host
		preferredErr = preferred.callOnceAllKeys(probeCtx, path, data, &dec)
		cancel()
		if preferredErr == nil {
			*out = dec
			return nil
		}
	}
	candidates := huangdouProbeCandidates(c.host)
	if len(candidates) == 0 {
		if preferredErr != nil {
			return preferredErr
		}
		return fmt.Errorf("所有黄豆节点均不可用：请检查网络或切换代理")
	}
	resultCh := make(chan error, len(candidates))
	// 并发镜像下只有一个 goroutine 允许写 out：resultCh 容量等于并发数，
	// 缓冲永远装得下所有发送，下方 select 的 default 不会拦截第二个
	// 成功者——若无 CAS，多个成功镜像会同时执行 *out = dec 与主流程
	// 读 out（call 返回后调用方立即反序列化）构成数据竞争。
	var winner atomic.Bool
	for _, host := range candidates {
		go func(h string) {
			cc := *c
			cc.host = "https://" + h
			var dec any
			err := cc.callOnceAllKeys(ctx, path, data, &dec)
			if err == nil && winner.CompareAndSwap(false, true) {
				*out = dec
				c.d.rememberProviderHost(sourceHuangdou, cc.host)
			}
			select {
			case resultCh <- err:
			default:
			}
		}(host)
	}
	// select 提前返回：第一个 nil 胜出；全部失败或 20s 兜底超时则返回最后错误
	deadline := time.After(20 * time.Second)
	var lastErr error
	failCount := 0
	for failCount < len(candidates) {
		select {
		case err := <-resultCh:
			if err == nil {
				return nil
			}
			lastErr = err
			failCount++
		case <-deadline:
			if lastErr != nil {
				return lastErr
			}
			if preferredErr != nil {
				return preferredErr
			}
			return fmt.Errorf("黄豆节点探测超时（20s）")
		}
	}
	if lastErr != nil {
		return lastErr
	}
	if preferredErr != nil {
		return preferredErr
	}
	return fmt.Errorf("所有黄豆节点均不可用：请检查网络或切换代理")
}

// callOnceAllKeys 在当前 host 上尝试所有 platform key。
// 只有 huangdouKeyMismatchError（AES/gzip/JSON 解码失败）才继续换下一个 key；
// HTTP 层/网络层/业务层错误直接返回（换 key 没用，call 会换下一个 mirror host）。
func (c *huangdouAPIClient) callOnceAllKeys(ctx context.Context, path string, data map[string]any, out *any) error {
	var lastErr error
	for i, pk := range huangdouPlatformKeys {
		err := c.callOnceWithKey(ctx, path, data, pk, out)
		if err == nil {
			return nil
		}
		lastErr = err
		if _, ok := err.(*huangdouKeyMismatchError); !ok {
			// 非密钥不匹配错误：直接返回给 call 换 host
			return err
		}
		// 密钥不匹配：继续试下一个 key
		if i == len(huangdouPlatformKeys)-1 {
			return err
		}
	}
	return lastErr
}

type huangdouAPIError struct {
	code    string
	message string
}

// huangdouKeyMismatchError 表示 host 响应成功但密钥不匹配（AES 解码/gzip 解压/JSON 失败）。
// 这种错误需要换 platform key 重试，而不是换 mirror host。
type huangdouKeyMismatchError struct{ msg string }

func (e *huangdouKeyMismatchError) Error() string { return e.msg }

// huangdouHTTPError 表示网络层/HTTP 层错误（403/404/连接失败/超时）。
// 换 key 没用，必须换 mirror host。
type huangdouHTTPError struct {
	status int
	msg    string
}

func (e *huangdouHTTPError) Error() string {
	if e.status > 0 {
		return fmt.Sprintf("huangdou HTTP %d: %s", e.status, truncate(e.msg, 200))
	}
	return e.msg
}

func (failure *huangdouAPIError) Error() string {
	if failure.code != "preview" && isHuangdouAccessError(failure) {
		return failure.message + "（站点权限限制，已停止自动重试；切换代理不会解锁）"
	}
	return failure.message
}

func isHuangdouAccessError(err error) bool {
	var failure *huangdouAPIError
	if !errors.As(err, &failure) {
		return false
	}
	switch failure.code {
	case "813004", "813005", "813006", "813103", "preview":
		return true
	default:
		return false
	}
}

// callOnceWithKey 用指定 platformKey 完成单次加密 API 调用。
func (c *huangdouAPIClient) callOnceWithKey(ctx context.Context, path string, data map[string]any, platformKey string, out *any) error {
	path = "/" + strings.TrimLeft(path, "/")
	rid := uuidLike()
	key, err := huangdouKeyWith(rid, platformKey)
	if err != nil {
		return err
	}
	iv := make([]byte, aes.BlockSize)
	if _, err := rand.Read(iv); err != nil {
		return err
	}
	ridNoDash := strings.ReplaceAll(rid, "-", "")
	plain, err := json.Marshal(map[string]any{"token": "", "deviceId": ridNoDash, "data": data})
	if err != nil {
		return err
	}
	var gz bytes.Buffer
	zw := gzip.NewWriter(&gz)
	if _, err := zw.Write(plain); err != nil {
		return err
	}
	if err := zw.Close(); err != nil {
		return err
	}
	cipherText, err := aesCBCEncrypt(gz.Bytes(), key, iv)
	if err != nil {
		return err
	}
	body := append(append([]byte{}, iv...), cipherText...)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, strings.TrimRight(c.host, "/")+"/api"+path, bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120 Safari/537.36")
	req.Header.Set("Accept", "*/*")
	req.Header.Set("Origin", c.host)
	req.Header.Set("Referer", c.host+"/home")
	req.Header.Set("Content-Type", "application/octet-stream")
	req.Header.Set("version", huangdouVersion)
	req.Header.Set("deviceType", huangdouDeviceType)
	req.Header.Set("requestId", rid)
	req.Header.Set("sessionId", c.sessionID)
	resp, err := c.d.doPreparedCatalogRequest(req, 10*time.Second, func(prepared *http.Request) {
		timestamp := strconv.FormatInt(time.Now().Unix(), 10)
		ridNoDash := strings.ReplaceAll(rid, "-", "")
		signRaw := "Dart|" + ridNoDash + "|" + rid + "|" + timestamp + "|" + path
		signSum := sha256.Sum256([]byte(signRaw))
		prepared.Header.Set("time", timestamp)
		prepared.Header.Set("sign", hex.EncodeToString(signSum[:])+"-"+timestamp)
	})
	if err != nil {
		return &huangdouHTTPError{msg: err.Error()}
	}
	defer resp.Body.Close()
	blob, err := io.ReadAll(io.LimitReader(resp.Body, providerMaxBodyBytes+1))
	if err != nil {
		return err
	}
	if len(blob) > providerMaxBodyBytes {
		return fmt.Errorf("huangdou response exceeds %d bytes", providerMaxBodyBytes)
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return &huangdouHTTPError{status: resp.StatusCode, msg: string(blob)}
	}
	decoded, err := huangdouDecode(blob, key)
	if err != nil {
		return &huangdouKeyMismatchError{msg: err.Error()}
	}
	if envelope, ok := decoded.(map[string]any); ok {
		if status := mapString(envelope, "status"); status != "" && status != "y" {
			return &huangdouAPIError{code: mapString(envelope, "errorCode", "error_code", "code"), message: "黄豆接口拒绝请求: " + firstNonEmpty(mapString(envelope, "msg", "message", "error"), status)}
		}
	}
	if out != nil {
		*out = decoded
	}
	return nil
}

// huangdouKeyWith 用指定 platformKey 派生 AES key（HMAC-SHA256(requestId, platformKey)）。
func huangdouKeyWith(rid, platformKey string) ([]byte, error) {
	clean := strings.ReplaceAll(rid, "-", "")
	b, err := hex.DecodeString(clean)
	if err != nil {
		return nil, err
	}
	mac := hmac.New(sha256.New, []byte(platformKey))
	_, _ = mac.Write(b)
	return mac.Sum(nil), nil
}

func huangdouDecode(blob, key []byte) (any, error) {
	if len(blob) > providerMaxBodyBytes {
		return nil, errors.New("黄豆响应过大")
	}
	if json.Valid(blob) {
		var direct any
		decoder := json.NewDecoder(bytes.NewReader(blob))
		decoder.UseNumber()
		if err := decoder.Decode(&direct); err != nil {
			return nil, err
		}
		return direct, nil
	}
	if len(blob) < aes.BlockSize*2 {
		return nil, fmt.Errorf("huangdou response too short")
	}
	plain, err := aesCBCDecrypt(blob[aes.BlockSize:], key, blob[:aes.BlockSize])
	if err != nil {
		return nil, err
	}
	if len(plain) >= 2 && plain[0] == 0x1f && plain[1] == 0x8b {
		zr, err := gzip.NewReader(bytes.NewReader(plain))
		if err != nil {
			return nil, err
		}
		plain, err = io.ReadAll(io.LimitReader(zr, providerMaxBodyBytes+1))
		_ = zr.Close()
		if err != nil {
			return nil, err
		}
		if len(plain) > providerMaxBodyBytes {
			return nil, errors.New("黄豆解压后响应过大")
		}
	}
	var decoded any
	if !json.Valid(plain) {
		return nil, errors.New("黄豆响应格式异常")
	}
	decoder := json.NewDecoder(bytes.NewReader(plain))
	decoder.UseNumber()
	if err := decoder.Decode(&decoded); err != nil {
		return nil, err
	}
	return decoded, nil
}

func aesCBCEncrypt(plain, key, iv []byte) ([]byte, error) {
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	padded := pkcs7Pad(plain, block.BlockSize())
	out := make([]byte, len(padded))
	cipher.NewCBCEncrypter(block, iv).CryptBlocks(out, padded)
	return out, nil
}

func aesCBCDecrypt(cipherText, key, iv []byte) ([]byte, error) {
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	if len(cipherText) == 0 || len(cipherText)%block.BlockSize() != 0 {
		return nil, errors.New("黄豆响应密文长度无效")
	}
	plain := make([]byte, len(cipherText))
	cipher.NewCBCDecrypter(block, iv).CryptBlocks(plain, cipherText)
	unpadded, err := pkcs7Unpad(plain, block.BlockSize())
	if err != nil {
		return nil, err
	}
	return unpadded, nil
}

// huangdouDataMap 取信封里的 data 对象（仅当 data 是对象时），否则整个对象。
// 与 Rust 桥接 portapi-rankings-huangdou-rs 的同名语义一致（nil 保持 nil）。
func huangdouDataMap(v any) map[string]any {
	if m, ok := v.(map[string]any); ok {
		if data, ok := m["data"].(map[string]any); ok {
			return data
		}
		return m
	}
	return nil
}

func uuidLike() string {
	raw := randomHex(16)
	if len(raw) != 32 {
		return raw
	}
	return raw[:8] + "-" + raw[8:12] + "-" + raw[12:16] + "-" + raw[16:20] + "-" + raw[20:]
}
