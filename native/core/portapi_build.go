package core

// 本文件为 rust-anything 迁移录制包装（录制包装，已随仓库入库）。
// 覆盖 app_build.go 站源可用性集群。录制环境为旧红果鉴变体
// （AllSources=false）；变体已删除，现口径为注册表命中即可用，
// 豆瓣为榜单专用源恒可用。重录制前 Rust 侧行为以旧口径对拍。
// nativeDramaAvailable/nativeChapterAvailable/nativeAuthorizeInput 的入参按
// 字段平铺（第 45/46 单元先例），只取函数实际消费的 ID/Source 字段，
// 避免整结构体解码语义进入本单元行为面。

// PortNativeSourceAvailable 是 nativeSourceAvailable 的录制包装。
func PortNativeSourceAvailable(source string) bool {
	return nativeSourceAvailable(source)
}

// PortNativeDramaAvailable 是 nativeDramaAvailable 的录制包装（平铺入参）。
func PortNativeDramaAvailable(dramaID, dramaSource string) bool {
	return nativeDramaAvailable(nativeDrama{ID: dramaID, Source: dramaSource})
}

// PortNativeChapterAvailable 是 nativeChapterAvailable 的录制包装（平铺入参）。
func PortNativeChapterAvailable(dramaID, dramaSource, chapterID, chapterSource string) bool {
	return nativeChapterAvailable(nativeDrama{ID: dramaID, Source: dramaSource},
		Chapter{ID: chapterID, Source: chapterSource})
}

// PortNativeAuthorizeInput 是 nativeAuthorizeInput 的录制包装（平铺入参）：
// 返回 "OK" 或错误文案。
func PortNativeAuthorizeInput(action, board, source, dramaID, dramaSource, chapterID, chapterSource string) string {
	input := nativeInput{
		Action:  action,
		Board:   board,
		Source:  source,
		Drama:   nativeDrama{ID: dramaID, Source: dramaSource},
		Chapter: Chapter{ID: chapterID, Source: chapterSource},
	}
	if err := nativeAuthorizeInput(input); err != nil {
		return err.Error()
	}
	return "OK"
}
