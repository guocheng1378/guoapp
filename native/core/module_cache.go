package core

import (
	"encoding/json"
	"os"
	"path/filepath"
	"time"
)

// 模块共享缓存落盘：cacheGet/cacheSet 此前只存进程内 map（见
// portapi_jsmodule.go），App 每次重启缓存全丢。黄果旧版模块把访客会话
// 存在缓存里（CACHE_KEY_CRED + ".session"），重启即丢会话、重新注册新号，
// 反复注册触发站点 4007「login too frequently」限频——上游果果同机同网
// 正常、真果鉴报错的根因即此（2026-11-30 用户检测报告）。
//
// 落盘契约：<dataDir>/module-cache/<模块ID>.json，键 → {value, expires_ms}；
// 运行时创建时整包加载（过期条目就地丢弃），cacheSet 后整包原子写回。
// Downloader 为 nil（Port 桥接的纯 JS 探针路径）或无数据目录时退化为
// 纯内存缓存，不影响功能正确性（与 module_device.go 同口径）。

// moduleCachePath 模块缓存落盘位置；无数据目录时返回空串表示跳过读写。
func (d *Downloader) moduleCachePath(moduleID string) string {
	if d == nil || d.cfg.dataDir == "" || moduleID == "" {
		return ""
	}
	return filepath.Join(d.cfg.dataDir, "module-cache", moduleID+".json")
}

// moduleCacheFile 单个模块缓存文件的大小上限：512 条 × 1MB 的理论上限
// 不可能整包落盘，超限按「写不进」处理（下次 set 重试），内存语义不变。
const moduleCacheFileBytes = 8 << 20

// loadModuleCache 启动时把落盘缓存读回内存；缺失、损坏或超大都按空处理。
func (d *Downloader) loadModuleCache(moduleID string) map[string]jsModuleCacheEntry {
	path := d.moduleCachePath(moduleID)
	if path == "" {
		return nil
	}
	raw, err := os.ReadFile(path)
	if err != nil || len(raw) == 0 || len(raw) > moduleCacheFileBytes {
		return nil
	}
	var persisted map[string]jsModuleCachePersisted
	if json.Unmarshal(raw, &persisted) != nil {
		return nil
	}
	now := time.Now()
	entries := make(map[string]jsModuleCacheEntry, len(persisted))
	for key, item := range persisted {
		if item.Value == "" {
			continue
		}
		entry := jsModuleCacheEntry{value: item.Value}
		if item.ExpiresMs > 0 {
			entry.expires = time.UnixMilli(item.ExpiresMs)
			if !now.Before(entry.expires) {
				continue // 已过期：就地丢弃，不回内存
			}
		}
		entries[key] = entry
	}
	return entries
}

// loadModuleCacheMap 运行时创建时的缓存装载入口：落盘有货用落盘，
// 否则给空 map（运行时初始化要求非 nil）。
func loadModuleCacheMap(d *Downloader, moduleID string) map[string]jsModuleCacheEntry {
	if entries := d.loadModuleCache(moduleID); entries != nil {
		return entries
	}
	return map[string]jsModuleCacheEntry{}
}

// saveModuleCache 把整包缓存原子写回磁盘；失败静默（缓存丢得起，会话
// 下次注册重试即可）。空缓存也写（清空语义）。
// ClearModuleCache 清空模块共享缓存：站源管理页「清空缓存」入口。
// 落盘文件与在途运行时的内存副本一起清——只删文件的话，在途运行时下次
// cacheSet 会把旧缓存整包写回，表现为「清了又回来」。
// 返回是否确有缓存被清（文件不存在视为没有可清缓存）。
func (d *Downloader) ClearModuleCache(moduleID string) bool {
	path := d.moduleCachePath(moduleID)
	if path == "" {
		return false
	}
	// 在途运行时的内存副本一并清空；模块未装载（无运行时）时跳过。
	if module, ok := moduleCapabilityProvider(moduleID).(*jsModuleProvider); ok && module != nil && module.runtime != nil {
		module.runtime.clearInMemoryCaches()
	}
	if _, err := os.Stat(path); err != nil {
		return false
	}
	// 删除失败不致命：缓存丢得起，会话下次注册重试即可（与 saveModuleCache 同口径）。
	return os.Remove(path) == nil
}

func (d *Downloader) saveModuleCache(moduleID string, caches map[string]jsModuleCacheEntry) {
	path := d.moduleCachePath(moduleID)
	if path == "" {
		return
	}
	persisted := make(map[string]jsModuleCachePersisted, len(caches))
	for key, entry := range caches {
		item := jsModuleCachePersisted{Value: entry.value}
		if !entry.expires.IsZero() {
			item.ExpiresMs = entry.expires.UnixMilli()
		}
		persisted[key] = item
	}
	raw, err := json.Marshal(persisted)
	if err != nil || len(raw) > moduleCacheFileBytes {
		return
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return
	}
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, raw, 0o600); err != nil {
		return
	}
	_ = os.Rename(tmp, path)
}
// clearInMemoryCaches 清空在途运行时的内存缓存副本。
//
// 此前「清空缓存」只删落盘文件，在途运行时仍持旧副本，且下次 cacheSet 会把
// 旧缓存整包写回磁盘——用户看到的就是「清了又回来」。落盘与内存一起清，
// 才是清空语义（2026-11-30 用户反馈）。
func (runtime *jsModuleRuntime) clearInMemoryCaches() {
	runtime.cacheMu.Lock()
	defer runtime.cacheMu.Unlock()
	runtime.caches = map[string]jsModuleCacheEntry{}
}
