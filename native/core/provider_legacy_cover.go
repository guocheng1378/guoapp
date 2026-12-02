package core

import (
	"encoding/json"
	rustMiscSmall3 "rust-anything.local/portapi_misc_small3_rs"
)

func legacyCoverURL(value any) string {
	// 已切 Rust（portapi-misc-small3-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	valueJSON, err := json.Marshal(value)
	if err != nil {
		return ""
	}
	return rustMiscSmall3.PortLegacyCoverURL(string(valueJSON))
}

func repairLegacyCoverURL(drama nativeDrama) string {
	// 已切 Rust（portapi-misc-small3-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustMiscSmall3.PortRepairLegacyCoverURL(drama.ID, drama.Source, drama.Cover)
}
