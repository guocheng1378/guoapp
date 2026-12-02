package core

// 站源账号接口（对齐上游 #280：扩展通用站源账号接口并支持自动滑块验证与
// 游客注册）。核心只做两件事：
//  1. installID：为游客注册提供稳定的设备标识（落盘 32 位十六进制，重启不变）；
//  2. sourceAccount：把 Flutter 的账号动作（info/captcha/login/logout）原样
//     转发给站源模块导出的 account(command, payload) 函数。
//
// 账号数据的落盘、会话与滑块验证码全部由模块自己负责：核心不理解任何具体
// 站点的账号协议，只做透明管道。模块没导出 account 时返回
// errModuleCapabilityUnsupported，Flutter 侧据此展示「当前版本不支持登录此站源」。

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"regexp"

	"duanjuapp/native/provider"
)

// nativeInstallIDPattern 校验落盘设备标识的形状：32 位小写十六进制。
var nativeInstallIDPattern = regexp.MustCompile(`^[0-9a-f]{32}$`)

// installID 读取（缺失则生成并落盘）本机安装标识。游客注册拿它当用户名
// 与密码：同一台设备重复注册时模块端报「已存在」，Flutter 侧转登录即可。
// 加锁串行化：并发首启时避免多个 goroutine 各自生成不同 id 互相覆盖。
func (engine *nativeEngine) installID() (string, error) {
	engine.installIDMu.Lock()
	defer engine.installIDMu.Unlock()
	path := filepath.Join(engine.directory, "install-id")
	if data, err := os.ReadFile(path); err == nil && nativeInstallIDPattern.Match(data) {
		return string(data), nil
	}
	buffer := make([]byte, 16)
	if _, err := rand.Read(buffer); err != nil {
		return "", err
	}
	id := hex.EncodeToString(buffer)
	// 原子写（临时文件 + rename），避免写一半被读出残缺标识。
	if err := writeNativeCacheFile(path, []byte(id)); err != nil {
		return "", err
	}
	return id, nil
}

// moduleAccountProvider 站源账号能力：模块导出 account(command, payload) 即生效。
type moduleAccountProvider interface {
	ModuleAccount(ctx context.Context, host provider.Host, command string, payload json.RawMessage) (any, error)
}

// ModuleAccount 调用模块的 account 函数：command 是 info/captcha/login/logout
// 一类动作字，payload 是 Flutter 透传的账号载荷（登录表单、验证码轨迹等）。
// 返回值原样透传（账号信息 / 滑块验证码图），核心不做结构化解析。
func (p *jsModuleProvider) ModuleAccount(ctx context.Context, host provider.Host, command string, payload json.RawMessage) (any, error) {
	if !p.runtime.hasExport("account") {
		return nil, errModuleCapabilityUnsupported
	}
	var result any
	return result, p.runtime.call(ctx, host, "account", &result, command, payload)
}

// sourceAccount 把账号动作转发给站源模块。非模块站源、模块未提供账号能力
// 或调用失败都原样报错，由 Flutter 侧决定提示文案。
func (engine *nativeEngine) sourceAccount(ctx context.Context, source, command string, payload json.RawMessage) (any, error) {
	account, ok := moduleCapabilityProvider(source).(moduleAccountProvider)
	if !ok {
		return nil, errModuleCapabilityUnsupported
	}
	return account.ModuleAccount(ctx, engine.downloader.host(), command, payload)
}
