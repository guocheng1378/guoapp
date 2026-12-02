package core

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"time"
)

// 模块设备身份落盘：红果模块的设备会话此前只存内存（宿主 cacheGet/cacheSet
// 是进程内 map），App 每次重启、模块每次更新都重新注册全新设备。新生儿号在
// 官方观察期内容易被弹幕等接口拒绝（110001），反复注册还会触发同 IP 限频
// （注册返回 device_id=0）——「沙箱验证全绿、真机弹幕全红」的根因即此：
// 沙箱探针一直复用落盘的成熟设备，真机每次都在烧新号。
//
// 修复契约（模块侧已实现，等待宿主兑现）：
//   - 模块注册成功后调全局 __native_save_device(JSON 字符串)，字段
//     {device_id, iid, cdid}；
//   - 宿主把落盘设备经 host.manifest().config.seedDevice 回喂，字段
//     {deviceId, installId, cdid, tag}（模块两侧的种子消费都认这套键名，
//     tag 非空才生效，换 tag 可强制模块重放种子）。
// 模块拿到种子后不再注册新号，一次注册长期复用，与沙箱行为对齐。

// moduleDevicePath 模块设备落盘位置：<dataDir>/module-devices/<模块ID>.json。
// Downloader 为 nil（Port 桥接的纯 JS 探针路径）或无数据目录时返回空串，
// 调用方跳过读写——设备退化为每次注册的旧行为，不影响功能正确性。
func (d *Downloader) moduleDevicePath(moduleID string) string {
	if d == nil || d.cfg.dataDir == "" || moduleID == "" {
		return ""
	}
	return filepath.Join(d.cfg.dataDir, "module-devices", moduleID+".json")
}

// loadModuleDevice 读取落盘的模块设备身份；缺失、损坏或超大都按未存储处理。
func (d *Downloader) loadModuleDevice(moduleID string) map[string]any {
	path := d.moduleDevicePath(moduleID)
	if path == "" {
		return nil
	}
	raw, err := os.ReadFile(path)
	if err != nil || len(raw) == 0 || len(raw) > 16<<10 {
		return nil
	}
	var device map[string]any
	if json.Unmarshal(raw, &device) != nil {
		return nil
	}
	return device
}

// saveModuleDevice 落盘模块设备身份；写入失败静默（下次注册重试即可）。
// saved_at 记录本次注册时间：诊断用它报告设备号的新旧——越新越接近
// 「新生儿号」，越容易被弹幕等接口拒绝。
func (d *Downloader) saveModuleDevice(moduleID string, device map[string]any) {
	path := d.moduleDevicePath(moduleID)
	if path == "" || device == nil {
		return
	}
	device["saved_at"] = time.Now().Unix()
	raw, err := json.Marshal(device)
	if err != nil || len(raw) > 16<<10 {
		return
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return
	}
	_ = os.WriteFile(path, raw, 0o600)
}

// moduleSeedDevice 把落盘设备转成模块种子契约的键名；字段缺失（无效注册）
// 时不回喂，让模块照常自行注册。
func (d *Downloader) moduleSeedDevice(moduleID string) map[string]any {
	device := d.loadModuleDevice(moduleID)
	if device == nil {
		return nil
	}
	deviceID, installID, cdid := "", "", ""
	if v, ok := device["device_id"].(string); ok {
		deviceID = v
	}
	if v, ok := device["iid"].(string); ok {
		installID = v
	}
	if v, ok := device["cdid"].(string); ok {
		cdid = v
	}
	if deviceID == "" || installID == "" || cdid == "" {
		return nil
	}
	return map[string]any{"deviceId": deviceID, "installId": installID, "cdid": cdid, "tag": "core"}
}

// moduleDeviceStatus 汇总模块设备身份的落盘状态，供站源健康诊断的「设备身份」
// 观察项展示。ok=false 时 message 是失败原因（尚无落盘 / 设备号无效）：
//   - 尚无落盘：本次会话刚注册的新号，重启后又会重新注册（旧版行为）；
//   - 设备号为空或 "0"：注册被官方限频，弹幕等接口大概率拒绝（110001）。
//
// 注册时间来自 saved_at；旧版落盘文件没有该字段，报告「注册时间未知」。
func (d *Downloader) moduleDeviceStatus(moduleID string) (message string, ok bool) {
	device := d.loadModuleDevice(moduleID)
	if device == nil {
		return "尚无落盘设备身份（本次会话注册的新号，重启后会重新注册）", false
	}
	deviceID, _ := device["device_id"].(string)
	if deviceID == "" || deviceID == "0" {
		return "落盘的设备号无效（注册被限频），弹幕等接口可能拒绝", false
	}
	age := "，注册时间未知"
	if savedAt, number := device["saved_at"].(float64); number && savedAt > 0 {
		age = "，注册于 " + moduleDeviceAge(time.Since(time.Unix(int64(savedAt), 0)))
	}
	return "设备身份已落盘并复用" + age, true
}

// moduleDeviceAge 把注册距今的时长转成可读文案；诊断展示用，不追求精确。
func moduleDeviceAge(duration time.Duration) string {
	switch {
	case duration < time.Hour:
		return fmt.Sprintf("%d 分钟前", int(duration.Minutes()))
	case duration < 48*time.Hour:
		return fmt.Sprintf("%d 小时前", int(duration.Hours()))
	default:
		return fmt.Sprintf("%d 天前", int(duration.Hours()/24))
	}
}
