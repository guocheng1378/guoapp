package core

import "encoding/json"

// 迁移导出包装（剧库目录缓存合并纯函数集群）：app_catalog_cache.go 的
// migrateNativeDrama / mergeNativeCatalog / mergeNativeDrama /
// nativeGenericCategory / catalogBaseSource。录制包装，已随仓库入库。
//
// 桥接口径：nativeDrama / []nativeDrama 以 JSON 串入参，json.Unmarshal
// 解码（解码错误原样以 "ERR:"+err 返回，供错误路径对齐）；结果经
// json.Marshal 回传（字段声明序 + omitempty，HTML 转义与 Go 一致）。

// PortMigrateNativeDrama 包装 migrateNativeDrama。
func PortMigrateNativeDrama(dramaJSON string) string {
	var drama nativeDrama
	if err := json.Unmarshal([]byte(dramaJSON), &drama); err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(migrateNativeDrama(drama))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortMergeNativeCatalog 包装 mergeNativeCatalog。
func PortMergeNativeCatalog(firstJSON, secondJSON string) string {
	var first, second []nativeDrama
	if err := json.Unmarshal([]byte(firstJSON), &first); err != nil {
		return "ERR:" + err.Error()
	}
	if err := json.Unmarshal([]byte(secondJSON), &second); err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(mergeNativeCatalog(first, second))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortMergeNativeDrama 包装 mergeNativeDrama。
func PortMergeNativeDrama(previousJSON, freshJSON string) string {
	var previous, fresh nativeDrama
	if err := json.Unmarshal([]byte(previousJSON), &previous); err != nil {
		return "ERR:" + err.Error()
	}
	if err := json.Unmarshal([]byte(freshJSON), &fresh); err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(mergeNativeDrama(previous, fresh))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortNativeGenericCategory 包装 nativeGenericCategory。
func PortNativeGenericCategory(category string) bool {
	return nativeGenericCategory(category)
}

// PortCatalogBaseSource 包装 catalogBaseSource。
func PortCatalogBaseSource(key string) string {
	return catalogBaseSource(key)
}
