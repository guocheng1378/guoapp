package core

// 站源模块清单（manifest）——与上游（Xanerix/guoapp 2.x）模块包格式对齐。
//
// 模块包结构：
//
//	<id>/manifest.json   清单：id/name/version/api/runtime/hosts/...
//	<id>/main.js        入口脚本，导出 categories/catalogPage/detail/search/resolveMedia
//
// 早期本项目用过 module.json，这里两种文件名都认，方便存量 zip 包继续安装。

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
)

const (
	// jsModuleLegacyManifestFile 是本项目早期模块包的清单文件名（兼容读取）。
	jsModuleLegacyManifestFile = "module.json"
	// jsModuleEntryBytes 是模块入口脚本的体积上限。
	jsModuleEntryBytes = 4 << 20
	// jsModulePackageBytes 是模块 zip 包的体积上限（与 Dart 侧安装校验同口径）。
	jsModulePackageBytes = 8 << 20
)

// 清单结构体、常量与派生方法已迁至 portapi_jsmanifest.go（第 70 单元迁移单元文件）。

// readJSModuleManifestFile 读取一个模块目录里的清单，返回清单与原始字节。
// 优先 manifest.json（上游格式），回退 module.json（本项目早期格式）。
func readJSModuleManifestFile(dir string) (JSModuleManifest, []byte, error) {
	var manifest JSModuleManifest
	candidates := []string{jsModuleManifestFile, jsModuleLegacyManifestFile}
	var lastErr error
	for _, name := range candidates {
		path := filepath.Join(dir, name)
		data, err := os.ReadFile(path)
		if err != nil {
			lastErr = err
			continue
		}
		if len(data) > jsModuleManifestBytes {
			return manifest, nil, fmt.Errorf("%s 超过 %d KB", name, jsModuleManifestBytes>>10)
		}
		if err := json.Unmarshal(data, &manifest); err != nil {
			return manifest, nil, fmt.Errorf("%s 无法解析：%w", name, err)
		}
		return manifest, data, nil
	}
	if lastErr == nil {
		lastErr = errors.New("模块包缺少清单")
	}
	return manifest, nil, lastErr
}
