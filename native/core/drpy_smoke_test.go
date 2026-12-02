//go:build smoke

// drpy 真实源联网冒烟：对样本脚本目录逐个跑「加载 → 分类 → 目录」，
// 统计各环节成功率与失败原因分布。仅用于本地冒烟，不进常规测试。
// 运行：go test -tags smoke -run TestDRPYSmoke -v -timeout 30m ./core
package core

import (
	"context"
	"crypto/tls"
	"net/http"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestDRPYSmoke(t *testing.T) {
	dir := os.Getenv("DRPY_SMOKE_DIR")
	if dir == "" {
		t.Skip("未设置 DRPY_SMOKE_DIR，跳过联网冒烟")
	}
	entries, err := os.ReadDir(dir)
	if err != nil {
		t.Fatalf("读取样本目录失败: %v", err)
	}
	type script struct {
		name string
		body string
	}
	var scripts []script
	for _, entry := range entries {
		if entry.IsDir() || !strings.HasSuffix(entry.Name(), ".js") {
			continue
		}
		body, err := os.ReadFile(filepath.Join(dir, entry.Name()))
		if err != nil || len(body) == 0 {
			continue
		}
		scripts = append(scripts, script{name: entry.Name(), body: string(body)})
	}
	t.Logf("样本脚本数: %d", len(scripts))

	type result struct {
		Name    string `json:"name"`
		Style   string `json:"style"`
		Loaded  bool   `json:"loaded"`
		Cates   int    `json:"cates"`
		Catalog bool   `json:"catalog"`
		Items   int    `json:"items"`
		Err     string `json:"err"`
	}
	var (
		mu        sync.Mutex
		results   []result
		loadedCnt atomic.Int64
		cateCnt   atomic.Int64
		catCnt    atomic.Int64
	)

	sem := make(chan struct{}, 12)
	var wg sync.WaitGroup
	for _, sc := range scripts {
		wg.Add(1)
		go func(sc script) {
			defer wg.Done()
			sem <- struct{}{}
			defer func() { <-sem }()

			res := result{Name: sc.name}
			func() {
				defer func() {
					if r := recover(); r != nil {
						res.Err = fmt.Sprintf("panic: %v", r)
					}
				}()
				// 手工构造带真实 HTTP 客户端的下载器（生产路径的精简版）。
				transport := http.DefaultTransport.(*http.Transport).Clone()
				transport.TLSClientConfig = &tls.Config{MinVersion: tls.VersionTLS12}
				transport.MaxIdleConnsPerHost = 8
				transport.ResponseHeaderTimeout = 20 * time.Second
				d := &Downloader{cfg: defaultConfig(), client: &http.Client{Transport: transport, Timeout: 45 * time.Second}}
				base := drpySmokeBase(sc.body)
				// 与生产路径一致：先走 base64 兜底解码再分发。
				normalized := drpyNormalizeScript(sc.body)
				runtime, err := newDRPYRuleRuntime(d, "custom-drpy", base, normalized)
				if err != nil {
					res.Err = "load: " + err.Error()
					return
				}
				res.Loaded = true
				ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
				defer cancel()
				cates, err := runtime.Categories(ctx)
				if err != nil {
					res.Err = "categories: " + err.Error()
					return
				}
				res.Cates = len(cates)
				if len(cates) == 0 {
					res.Err = "categories: empty"
					return
				}
				dramas, _, err := runtime.CatalogPage(ctx, 1, cates[0].ID, "")
				if err != nil {
					res.Err = "catalog: " + err.Error()
					return
				}
				res.Catalog = true
				res.Items = len(dramas)
				if len(dramas) == 0 {
					res.Err = "catalog: empty"
				}
			}()

			style := "rule"
			if drpyIsFuncStyleScript(drpyNormalizeScript(sc.body)) {
				style = "func"
			}
			res.Style = style
			mu.Lock()
			results = append(results, res)
			mu.Unlock()
			if res.Loaded {
				loadedCnt.Add(1)
			}
			if res.Cates > 0 {
				cateCnt.Add(1)
			}
			if res.Catalog {
				catCnt.Add(1)
			}
		}(sc)
	}
	wg.Wait()

	// 汇总：按失败原因归类统计。
	reasons := map[string]int{}
	for _, r := range results {
		if r.Err == "" {
			continue
		}
		key := r.Err
		if i := strings.Index(key, ": "); i >= 0 {
			key = key[:i]
		}
		// 归并常见网络错误。
		switch {
		case strings.Contains(key, "load") && strings.Contains(r.Err, "Syntax"):
			key = "load: syntax"
		case strings.Contains(r.Err, "context deadline") || strings.Contains(r.Err, "timeout"):
			key = "timeout"
		case strings.Contains(r.Err, "connection") || strings.Contains(r.Err, "dial") || strings.Contains(r.Err, "refused") || strings.Contains(r.Err, "no such host"):
			key = "network unreachable"
		}
		reasons[key]++
	}
	out, _ := json.MarshalIndent(map[string]any{
		"total":    len(scripts),
		"loaded":   loadedCnt.Load(),
		"category": cateCnt.Load(),
		"catalog":  catCnt.Load(),
		"reasons":  reasons,
	}, "", "  ")
	t.Logf("冒烟汇总:\n%s", out)

	// 详细结果落盘，便于逐条排查。
	detail := make([]result, len(results))
	copy(detail, results)
	sort.Slice(detail, func(i, j int) bool { return detail[i].Name < detail[j].Name })
	if path := os.Getenv("DRPY_SMOKE_OUT"); path != "" {
		data, _ := json.MarshalIndent(detail, "", "  ")
		_ = os.WriteFile(path, data, 0o644)
	}
}

// drpySmokeBase 从脚本里粗提主页地址作为 base；取不到就用脚本目录，
// 相对地址解析会失败但不影响绝对地址请求。
func drpySmokeBase(script string) string {
	for _, re := range []string{`主页url["']?\s*[:=]\s*["'](https?://[^"']+)`, `(https?://[a-zA-Z0-9.-]+\.[a-z]{2,}(?::\d+)?)`} {
		m := drpySmokeReFind(re, script)
		if m != "" {
			return m
		}
	}
	return "https://example.invalid"
}

func drpySmokeReFind(pattern, value string) string {
	re := regexp.MustCompile(pattern)
	m := re.FindStringSubmatch(value)
	if len(m) > 1 {
		return m[1]
	}
	return ""
}
