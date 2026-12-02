package core

// 迁移试点导出包装，仅本地副本不入库。集群 B：纯解析/计算函数。

// PortNativeContentRange 包装 nativeContentRange（HTTP Content-Range 解析）。
func PortNativeContentRange(value string) (int64, int64, int64, bool) {
	start, end, total, ok := nativeContentRange(value)
	return start, end, total, ok
}
