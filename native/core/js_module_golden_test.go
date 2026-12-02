package core

// L3 模块金样本回放：证明「能力下沉改动前后，模块行为不变」。
//
// 原理：模块全部 HTTP 流量经 Downloader.client 发出；测试把 client.Transport
// 换成回放 RoundTripper，按「方法 + 规范化地址 + 规范化请求体」签名回放录制
// 的响应。模块 JS 代码原样执行，四个入口（分类/目录/详情/搜索）的输出与
// testdata/golden/<家族>.golden 快照逐字段对比，全程离线、不碰真实站点
// （沙箱出口 IP 已被部分站点风控，在线验证不可靠）。
//
// 家族复用：同一实现脚本（如 maccmsapi.js 覆盖 20 个采集站）共享一套回放
// 样本与快照；manifest 差异（id/名称/域名）由 js_module_bundled_test.go 的
// 清单断言单独覆盖，不在本文件重复。
//
// 快照更新：go test ./core -run TestModuleGolden -update 重新生成；
// 日常运行只读对比，任何输出差异都意味着模块行为变化，需要说明理由。

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"testing"

	"duanjuapp/native/provider"
)

// goldenUpdate 由 -update 传入：重新生成快照而不是对比。
var goldenUpdate = flag.Bool("update", false, "重新生成模块金样本快照")

// replaySample 是一条录制的请求-响应样本。
type replaySample struct {
	Method   string          `json:"method"`
	URL      string          `json:"url"` // 相对路径（含 query），与回放基址拼接
	Response struct {
		Status  int            `json:"status"`
		Headers map[string]any `json:"headers,omitempty"`
		Body    any            `json:"body"` // 字符串或 JSON 值（序列化后发送）
	} `json:"response"`
}

// replayFile 是一个家族的回放样本文件。
type replayFile struct {
	Base     string         `json:"base"`     // 回放基址（模块清单的 base 指向它）
	Requests []replaySample `json:"requests"` // 按签名索引
}

// replayTransport 按「方法 + 规范化地址 + 规范化请求体」回放样本；
// 未命中的请求直接报错——静默联网会让对比失去意义。
type replayTransport struct {
	samples map[string]replaySample
	base    string
}

// canonicalRequest 生成请求签名：方法 + 路径 + 按 key 排序的 query + 请求体。
// query 排序后匹配，避免参数顺序差异造成脆弱断言；请求体原样参与。
func canonicalRequest(method, rawURL, body string) string {
	parsed, err := url.Parse(rawURL)
	if err != nil {
		return method + " " + rawURL + " " + body
	}
	query := parsed.Query()
	keys := make([]string, 0, len(query))
	for key := range query {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	var normalized strings.Builder
	normalized.WriteString(method)
	normalized.WriteString(" ")
	normalized.WriteString(parsed.Path)
	for _, key := range keys {
		values := query[key]
		sort.Strings(values)
		for _, value := range values {
			normalized.WriteString(" ")
			normalized.WriteString(key)
			normalized.WriteString("=")
			normalized.WriteString(value)
		}
	}
	if body != "" {
		normalized.WriteString("\n")
		normalized.WriteString(body)
	}
	return normalized.String()
}

func (t *replayTransport) RoundTrip(request *http.Request) (*http.Response, error) {
	var body string
	if request.Body != nil {
		raw, err := readModuleRequestBody(request)
		if err != nil {
			return nil, err
		}
		body = raw
	}
	signature := canonicalRequest(request.Method, request.URL.String(), body)
	sample, found := t.samples[signature]
	if !found {
		return nil, fmt.Errorf("回放未命中请求（金样本缺录制或模块发起了新请求）：%s", signature)
	}
	payload, err := json.Marshal(sample.Response.Body)
	if err != nil {
		return nil, err
	}
	// JSON 字符串样本带引号序列化：剥掉外层引号，按原始文本发送。
	text := string(payload)
	if unquoted, err := strconv.Unquote(text); err == nil {
		text = unquoted
	}
	headers := map[string][]string{"Content-Type": {"application/json"}}
	for key, value := range sample.Response.Headers {
		headers[key] = []string{fmt.Sprint(value)}
	}
	return &http.Response{
		Status:     fmt.Sprintf("%d %s", sample.Response.Status, http.StatusText(sample.Response.Status)),
		StatusCode: sample.Response.Status,
		Header:     http.Header(headers),
		Body:       io.NopCloser(strings.NewReader(text)),
		Request:    request,
	}, nil
}

// readModuleRequestBody 读取请求体（回放层只关心文本形态）。
func readModuleRequestBody(request *http.Request) (string, error) {
	raw, err := io.ReadAll(request.Body)
	if err != nil {
		return "", err
	}
	return string(raw), nil
}

// loadReplayTransport 读取家族样本文件，构造回放传输层。
func loadReplayTransport(t *testing.T, family string) (*replayTransport, string) {
	t.Helper()
	path := filepath.Join("testdata", "golden", family+".requests.json")
	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("回放样本读取失败 %s: %v", path, err)
	}
	var file replayFile
	if err := json.Unmarshal(raw, &file); err != nil {
		t.Fatalf("回放样本解析失败 %s: %v", path, err)
	}
	transport := &replayTransport{samples: map[string]replaySample{}, base: file.Base}
	for _, sample := range file.Requests {
		signature := canonicalRequest(sample.Method, file.Base+sample.URL, "")
		transport.samples[signature] = sample
	}
	return transport, file.Base
}

// runModuleGolden 对一个家族跑全部入口，输出规范化 JSON 快照。
func runModuleGolden(t *testing.T, family, moduleID string) {
	t.Helper()
	transport, base := loadReplayTransport(t, family)
	downloader := &Downloader{client: &http.Client{Transport: transport}}

	// 从内置源码目录安装模块（换成回放基址），注册进临时注册表。
	modules, failures := readBundledJSModules()
	if len(failures) > 0 {
		t.Fatalf("内置模块读取失败: %v", failures)
	}
	source, found := modules[moduleID]
	if !found {
		t.Fatalf("内置模块缺失: %s", moduleID)
	}
	manifest := source.manifest
	manifest.ID = moduleID + "golden"
	manifest.Base = base
	raw, err := json.Marshal(manifest)
	if err != nil {
		t.Fatalf("清单序列化失败: %v", err)
	}
	root := t.TempDir()
	if err := writeJSModuleDir(root, manifest.ID, raw, source.code); err != nil {
		t.Fatalf("模块写入失败: %v", err)
	}
	if _, err := RegisterJSModules(downloader, root); err != nil {
		t.Fatalf("模块注册失败: %v", err)
	}
	defer provider.Unregister(manifest.ID)
	entry, found := provider.Get(manifest.ID)
	if !found {
		t.Fatal("模块未进入注册表")
	}

	ctx := t.Context()
	outputs := map[string]any{}

	if cataloguer, ok := entry.(provider.Cataloguer); ok {
		categories, err := cataloguer.Categories(ctx, nil)
		outputs["categories"] = map[string]any{"value": categories, "err": errString(err)}
		items, hasMore, err := cataloguer.CatalogPage(ctx, nil, 1, "12", "")
		outputs["catalogPage"] = map[string]any{"value": items, "hasMore": hasMore, "err": errString(err)}
	}
	if detailer, ok := entry.(provider.Detailer); ok {
		drama, chapters, err := detailer.Detail(ctx, nil, "42")
		outputs["detail"] = map[string]any{"drama": drama, "chapters": chapters, "err": errString(err)}
	}
	if searcher, ok := entry.(provider.Searcher); ok {
		hits, err := searcher.Search(ctx, nil, "测试")
		outputs["search"] = map[string]any{"value": hits, "err": errString(err)}
	}

	normalized, err := json.MarshalIndent(outputs, "", "  ")
	if err != nil {
		t.Fatalf("快照序列化失败: %v", err)
	}
	goldenPath := filepath.Join("testdata", "golden", family+".golden")
	if *goldenUpdate {
		if err := os.MkdirAll(filepath.Dir(goldenPath), 0o755); err != nil {
			t.Fatalf("快照目录创建失败: %v", err)
		}
		if err := os.WriteFile(goldenPath, normalized, 0o644); err != nil {
			t.Fatalf("快照写入失败: %v", err)
		}
		return
	}
	existing, err := os.ReadFile(goldenPath)
	if err != nil {
		t.Fatalf("快照缺失（先跑 -update 生成）%s: %v", goldenPath, err)
	}
	if !bytes.Equal(existing, normalized) {
		t.Fatalf("模块输出与金样本不一致（行为发生变化）：%s\n--- 期望 ---\n%s\n--- 实际 ---\n%s",
			goldenPath, existing, normalized)
	}
}

// errString 把错误转成可对比的字符串（nil → 空串）。
func errString(err error) string {
	if err == nil {
		return ""
	}
	return err.Error()
}

// TestModuleGolden 全家族金样本对比入口。
func TestModuleGolden(t *testing.T) {
	// maccmsapi 家族：采集站七件套等 20 个站点共享一份实现。
	t.Run("maccmsapi", func(t *testing.T) {
		runModuleGolden(t, "maccmsapi", "yingshigongchang")
	})
}
