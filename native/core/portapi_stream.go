package core

// 迁移试点导出包装，录制包装，已随仓库入库。

// PortNativePruneAdSegments 包装 nativePruneAdSegments。
func PortNativePruneAdSegments(lines []string, base string) []string {
	return nativePruneAdSegments(lines, base)
}

// PortNativePlaylistGlobalTag 包装 nativePlaylistGlobalTag。
func PortNativePlaylistGlobalTag(text string) bool {
	return nativePlaylistGlobalTag(text)
}

// PortNativeRenewedURL 包装 nativeRenewedURL；providerMedia 平铺为
// mediaURL 与 variantURLs（函数只消费 URL 字段），oldAddress 原样传入。
func PortNativeRenewedURL(mediaURL string, variantURLs []string, oldAddress string) string {
	media := providerMedia{URL: mediaURL}
	for _, u := range variantURLs {
		media.Variants = append(media.Variants, providerMedia{URL: u})
	}
	return nativeRenewedURL(media, oldAddress)
}
