package core

// CENC 加密样本布局的导出包装（录制包装，已随仓库入库）：
// moov/key/data 一律 hex 编码；PortCencLayout 返回布局 JSON（含改写后的 moov），
// PortCencApply 按布局对任意偏移的数据流做 CTR 解密并还原 moov 区间。
// 错误原样透出（harness 记为错误用例，Rust 侧返回 Err 对齐）。
// 两项已切 Rust（portapi-cenc-rs）：行为以迁移期对拍用例为准；包装层 Go
// 复刻实现随切换删除（media_cenc.go 生产实现保留，未在本批范围内）。

import (
	rustCenc "rust-anything.local/portapi_cenc_rs"
)

// PortCencLayout 复刻 newCENCLayout：解析 moov、抽取各轨道加密样本并原位改写 moov。
// 已切 Rust（portapi-cenc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortCencLayout(moovHex string, start, total int64, keyHex string) (string, error) {
	// 已切 Rust（portapi-cenc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCenc.PortCencLayout(moovHex, start, total, keyHex)
}

// PortCencLayout 复刻 cencLayout.apply：按布局解密 data 并拷回 moov 区间。
// 已切 Rust（portapi-cenc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortCencApply(layoutJSON string, offset int64, dataHex string) (string, error) {
	// 已切 Rust（portapi-cenc-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustCenc.PortCencApply(layoutJSON, offset, dataHex)
}
