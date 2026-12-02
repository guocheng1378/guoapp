package core

import (
	"net/http"
	"path/filepath"
	"testing"
	"time"
)

// 缓存探针脚本：读写宿主共享缓存，验证落盘恢复语义。
const jsCachePersistProbeScript = `
module.exports = {
	set: function (key, value, ttl) {
		host.cacheSet(key, value, ttl || 0);
		return "ok";
	},
	get: function (key) {
		var v = host.cacheGet(key);
		return v === null ? "" : v;
	}
};
`

func newCachePersistRuntime(t *testing.T, d *Downloader) *jsModuleRuntime {
	t.Helper()
	manifest := JSModuleManifest{ID: "cacheprobe", Name: "缓存探针", Version: "1.0.0", API: 1}
	runtime, err := newJSModuleRuntime(d, manifest, jsCachePersistProbeScript)
	if err != nil {
		t.Fatalf("runtime load: %v", err)
	}
	return runtime
}

func callCacheProbe(t *testing.T, runtime *jsModuleRuntime, fn string, args ...string) string {
	t.Helper()
	var result string
	parsed := make([]any, len(args))
	for i, a := range args {
		parsed[i] = a
	}
	if err := runtime.call(nil, nil, fn, &result, parsed...); err != nil {
		t.Fatalf("%s call: %v", fn, err)
	}
	return result
}

// TestModuleCachePersistsAcrossRestart 回归：黄果旧版把访客会话存共享缓存，
// 宿主缓存此前只存内存，重启即丢会话、重新注册新号触发 4007 限频。
// 落盘后：第一个运行时写入，第二个运行时（模拟重启）应能读回。
func TestModuleCachePersistsAcrossRestart(t *testing.T) {
	d := &Downloader{client: &http.Client{}, cfg: Config{dataDir: t.TempDir()}}

	first := newCachePersistRuntime(t, d)
	callCacheProbe(t, first, "set", "guest.session", `{"token":"abc"}`)

	// 模拟 App 重启：全新运行时，同一数据目录。
	second := newCachePersistRuntime(t, d)
	if got := callCacheProbe(t, second, "get", "guest.session"); got != `{"token":"abc"}` {
		t.Fatalf("重启后应读回会话，实际 %q", got)
	}
}

// TestModuleCacheTTLNotRestored 过期条目落盘后不复活：带 TTL 的缓存到期
// 即视为未命中，与内存语义一致。
func TestModuleCacheTTLNotRestored(t *testing.T) {
	d := &Downloader{client: &http.Client{}, cfg: Config{dataDir: t.TempDir()}}

	first := newCachePersistRuntime(t, d)
	callCacheProbe(t, first, "set", "temp.key", "temp-value", "50")

	// 等过期后再开新运行时。
	time.Sleep(120 * time.Millisecond)
	second := newCachePersistRuntime(t, d)
	if got := callCacheProbe(t, second, "get", "temp.key"); got != "" {
		t.Fatalf("过期缓存不应恢复，实际 %q", got)
	}
}

// TestModuleCachePathIsolated 确认落盘位置按模块隔离，互不串写。
func TestModuleCachePathIsolated(t *testing.T) {
	d := &Downloader{cfg: Config{dataDir: "/data"}}
	if got := d.moduleCachePath("cloudfront"); got != filepath.Join("/data", "module-cache", "cloudfront.json") {
		t.Fatalf("落盘路径不符: %s", got)
	}
	if got := (&Downloader{}).moduleCachePath("cloudfront"); got != "" {
		t.Fatalf("无数据目录应跳过落盘，实际 %q", got)
	}
}