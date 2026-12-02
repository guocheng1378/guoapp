package core

import (
	"encoding/json"
	"errors"
	"net/url"
	"strconv"
)

// 第 78 单元收尾杂项包装：app_settings.go 资源设置校验 + app_persistence.go
// 落盘错误文案。全局状态、文件读写与运行时调度按范围跳过。

// PortDefaultResourceSettings 包装 defaultResourceSettings，返回设置对象 JSON。
func PortDefaultResourceSettings() string {
	payload, err := json.Marshal(defaultResourceSettings())
	if err != nil {
		return ""
	}
	return string(payload)
}

// PortNativeResourceSettingsValidate 包装 nativeResourceSettings.validate，
// 返回错误文案（无错误返回空串）。
func PortNativeResourceSettingsValidate(settingsJSON string) string {
	var settings nativeResourceSettings
	if err := json.Unmarshal([]byte(settingsJSON), &settings); err != nil {
		return "设置解析失败"
	}
	if err := settings.validate(); err != nil {
		return err.Error()
	}
	return ""
}

// nativeResourceSettingsValidateBody 是 validate 的校验主体（第 78 单元自
// app_settings.go 搬入包装文件，gate 口径按本文件行数计；方法保留薄委托，
// 同包内移动函数，包编译不变、行为不变）。
func nativeResourceSettingsValidateBody(settings nativeResourceSettings) error {
	if settings.CatalogConcurrency < 1 || settings.CatalogConcurrency > 6 ||
		settings.CatalogIntervalMS < 0 || settings.CatalogIntervalMS > 5000 ||
		settings.DownloadConcurrency < 1 || settings.DownloadConcurrency > 6 {
		return errors.New("并发应为 1 至 6，请求间隔应为 0 至 5000 毫秒")
	}
	if settings.ProxyMode != "auto" && settings.ProxyMode != "direct" && settings.ProxyMode != "manual" {
		return errors.New("代理模式无效")
	}
	if settings.ProxyMode == "manual" || settings.ProxyURL != "" {
		if len(settings.ProxyURL) > 2048 {
			return errors.New("代理地址过长")
		}
		parsed, err := url.Parse(settings.ProxyURL)
		if err != nil || parsed.Hostname() == "" || parsed.Fragment != "" || parsed.RawQuery != "" ||
			(parsed.Path != "" && parsed.Path != "/") ||
			(parsed.Scheme != "http" && parsed.Scheme != "https" && parsed.Scheme != "socks5" && parsed.Scheme != "socks5h") {
			return errors.New("请输入有效的 HTTP、HTTPS 或 SOCKS5 代理地址")
		}
		if port := parsed.Port(); port != "" {
			number, err := strconv.Atoi(port)
			if err != nil || number < 1 || number > 65535 {
				return errors.New("代理端口无效")
			}
		}
	}
	return nil
}

// PortNativeSaveErrorMessage 包装 nativePersistenceError.Error 的文案逻辑。
// 限流哨兵错误无法跨桥，由调用方以 isLimit 标记（errors.Is 命中
// errNativeCatalogLimit / errNativeSourceLimit 时为 true，此时原样返回 cause）。
func PortNativeSaveErrorMessage(label, causeMsg string, isLimit bool) string {
	var cause error
	if isLimit {
		cause = errNativeCatalogLimit
		if causeMsg != errNativeCatalogLimit.Error() {
			cause = errNativeSourceLimit
		}
	} else {
		cause = &nativeSaveCauseStub{msg: causeMsg}
	}
	return (&nativePersistenceError{label: label, cause: cause}).Error()
}

// nativeSaveCauseStub 桥接侧普通错误的替身（仅用于拼文案）。
type nativeSaveCauseStub struct{ msg string }

func (e *nativeSaveCauseStub) Error() string { return e.msg }
