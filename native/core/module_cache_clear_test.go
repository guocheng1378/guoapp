// ClearModuleCache 单测：清空缓存落盘的语义——有文件返回 true 并删除，
// 没有文件返回 false；与 saveModuleCache 的落盘契约（module-cache/<id>.json）对齐。
package core

import (
	"os"
	"path/filepath"
	"testing"

	"duanjuapp/native/provider"
)

func TestClearModuleCache(t *testing.T) {
	dir := t.TempDir()
	d := &Downloader{cfg: Config{dataDir: dir}}

	// 没有缓存文件：返回 false
	if d.ClearModuleCache("huangju") {
		t.Fatal("无缓存文件时应返回 false")
	}

	// 写入缓存文件后清空：返回 true 且文件消失
	path := filepath.Join(dir, "module-cache", "huangju.json")
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(`{"k":{"value":"v"}}`), 0o600); err != nil {
		t.Fatal(err)
	}
	if !d.ClearModuleCache("huangju") {
		t.Fatal("有缓存文件时应返回 true")
	}
	if _, err := os.Stat(path); !os.IsNotExist(err) {
		t.Fatal("清空后缓存文件应不存在")
	}

	// 再清一次：文件已不在，返回 false
	if d.ClearModuleCache("huangju") {
		t.Fatal("重复清空应返回 false")
	}
}

// 清空缓存要连在途运行时的内存副本一起清：只删落盘文件的话，运行时下次
// cacheSet 会把旧缓存整包写回，用户看到「清了又回来」（2026-11-30 反馈）。
func TestClearModuleCacheAlsoClearsRuntimeCopy(t *testing.T) {
	dir := t.TempDir()
	d := &Downloader{cfg: Config{dataDir: dir}}

	runtime := &jsModuleRuntime{
		manifest: JSModuleManifest{ID: "huangju"},
		caches:   map[string]jsModuleCacheEntry{"k": {value: "v"}},
	}
	// 模块已注册时（provider 表里有该模块），清空应同时清内存副本。
	provider.Register(&jsModuleProvider{
		manifest: JSModuleManifest{ID: "huangju"},
		runtime:  runtime,
	})
	defer provider.Unregister("huangju")

	path := filepath.Join(dir, "module-cache", "huangju.json")
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte("{}"), 0o600); err != nil {
		t.Fatal(err)
	}
	if !d.ClearModuleCache("huangju") {
		t.Fatal("有缓存文件时应返回 true")
	}
	runtime.cacheMu.Lock()
	empty := len(runtime.caches) == 0
	runtime.cacheMu.Unlock()
	if !empty {
		t.Fatal("清空后在途运行时的内存副本应一并清掉")
	}
}

// 模块未注册（无在途运行时）时清空不 panic，落盘语义不变。
func TestClearModuleCacheWithoutRuntime(t *testing.T) {
	dir := t.TempDir()
	d := &Downloader{cfg: Config{dataDir: dir}}
	path := filepath.Join(dir, "module-cache", "nomod.json")
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte("{}"), 0o600); err != nil {
		t.Fatal(err)
	}
	if !d.ClearModuleCache("nomod") {
		t.Fatal("有缓存文件时应返回 true")
	}
}
