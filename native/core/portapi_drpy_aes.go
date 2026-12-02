package core

// portDrpyAESRun 是包装层的参数处理路径：逐字转写 aesCall 的 base64 解码、
// mode/padding 默认值与块构造逻辑（录制包装，已随仓库入库），再调真实
// drpyAESCBC/drpyAESECB。mode 由 ECB 标志区分（aesCall 的 switch）。

import (
	"encoding/base64"
	"errors"
	"strings"

	rustDrpy "rust-anything.local/portapi_drpy_rs"
)

func portDrpyAESRun(keyB64, ivB64, dataB64 string, encrypt bool, padding string, ecb bool) ([]byte, error) {
	// 已切 Rust（portapi-drpy-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	var out string
	if ecb {
		out = rustDrpy.PortDrpyAESECB(keyB64, ivB64, dataB64, encrypt, padding)
	} else {
		out = rustDrpy.PortDrpyAESCBC(keyB64, ivB64, dataB64, encrypt, padding)
	}
	if out == "null" {
		return nil, nil
	}
	if strings.HasPrefix(out, "ERR:") {
		return nil, errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	data, err := base64.StdEncoding.DecodeString(out)
	if err != nil {
		return nil, err
	}
	return data, nil
}

