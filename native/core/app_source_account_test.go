package core

import (
	"os"
	"path/filepath"
	"testing"
)

// 站源账号接口的宿主侧行为（对齐上游 #280）：安装标识稳定复用、坏标识
// 重生成、账号动作的门控。模块侧 account 函数的转发由云机构建验证
// （沙箱无 gcc，native/core 无法本地编译运行）。

func TestNativeInstallIDPersistsAcrossCalls(t *testing.T) {
	engine := &nativeEngine{directory: t.TempDir()}
	first, err := engine.installID()
	if err != nil {
		t.Fatal(err)
	}
	if !nativeInstallIDPattern.MatchString(first) {
		t.Fatalf("install id %q is not 32 hex chars", first)
	}
	// 二次读取必须复用同一标识：游客注册靠它当账号名，变了就等于换号。
	again, err := engine.installID()
	if err != nil {
		t.Fatal(err)
	}
	if again != first {
		t.Fatalf("install id changed: %q -> %q", first, again)
	}
	raw, err := os.ReadFile(filepath.Join(engine.directory, "install-id"))
	if err != nil {
		t.Fatal(err)
	}
	if string(raw) != first {
		t.Fatalf("persisted id = %q, want %q", raw, first)
	}
}

func TestNativeInstallIDRegeneratesInvalidFile(t *testing.T) {
	directory := t.TempDir()
	path := filepath.Join(directory, "install-id")
	if err := os.WriteFile(path, []byte("not-a-valid-id"), 0o600); err != nil {
		t.Fatal(err)
	}
	engine := &nativeEngine{directory: directory}
	id, err := engine.installID()
	if err != nil {
		t.Fatal(err)
	}
	if !nativeInstallIDPattern.MatchString(id) {
		t.Fatalf("regenerated id %q is invalid", id)
	}
	// 坏标识被替换后，后续读取稳定复用新值。
	again, err := engine.installID()
	if err != nil {
		t.Fatal(err)
	}
	if again != id {
		t.Fatalf("install id changed after regeneration: %q -> %q", id, again)
	}
}

func TestNativeAuthorizeInputGatesSourceAccount(t *testing.T) {
	// 站源账号动作跟着站源走：源不可用或不存在时拒绝，避免借账号动作
	// 探测未授权站源。
	if err := nativeAuthorizeInput(nativeInput{Action: "sourceAccount", Source: "unknown-source"}); err == nil {
		t.Fatal("expected unknown source to be rejected")
	}
	// 注册表内的源放行（模块未提供账号能力由 sourceAccount 转发层报错，
	// 不归门控管）；未注册源拒绝。
	if err := nativeAuthorizeInput(nativeInput{Action: "sourceAccount", Source: sourceHongguo}); err != nil {
		t.Fatalf("available source %q rejected: %v", sourceHongguo, err)
	}
	if err := nativeAuthorizeInput(nativeInput{Action: "sourceAccount", Source: sourceHuangdou}); err == nil {
		t.Fatal("expected unregistered source to be rejected")
	}
}
