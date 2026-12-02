package core

// 迁移试点导出包装，录制包装，已随仓库入库。下载纯函数集群（app_downloads.go）。

// PortNativeDownloadID 包装 nativeDownloadID（下载任务 ID）。
func PortNativeDownloadID(drama string, episode int) string {
	return nativeDownloadID(drama, episode)
}

// PortNativeDownloadVersion 包装 nativeDownloadVersion（下载任务版本号）。
func PortNativeDownloadVersion(created int64, bytes int64, actualQuality int, revision int64) string {
	return nativeDownloadVersion(nativeDownloadJob{Created: created, Bytes: bytes, ActualQuality: actualQuality, Revision: revision})
}

// PortNativeDownloadFolderSafe 包装 nativeDownloadFolderSafe（下载目录合法性）。
func PortNativeDownloadFolderSafe(folder string) bool {
	return nativeDownloadFolderSafe(folder)
}

// PortNativeDownloadError 包装 nativeDownloadError（下载错误文案）。
func PortNativeDownloadError(status int) string {
	return nativeDownloadError(status).Error()
}
