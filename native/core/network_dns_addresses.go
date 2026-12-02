package core

import (
	"errors"
	"net/netip"
	"strings"
	"encoding/json"
	rustMiscSmall "rust-anything.local/portapi_misc_small_rs"
)

var nonPublicCDNNetworks = []netip.Prefix{
	netip.MustParsePrefix("0.0.0.0/8"), netip.MustParsePrefix("100.64.0.0/10"),
	netip.MustParsePrefix("192.0.0.0/24"), netip.MustParsePrefix("192.0.2.0/24"),
	netip.MustParsePrefix("198.18.0.0/15"), netip.MustParsePrefix("198.51.100.0/24"),
	netip.MustParsePrefix("203.0.113.0/24"), netip.MustParsePrefix("240.0.0.0/4"),
	netip.MustParsePrefix("64:ff9b::/96"), netip.MustParsePrefix("64:ff9b:1::/48"),
	netip.MustParsePrefix("100::/64"), netip.MustParsePrefix("2001::/32"),
	netip.MustParsePrefix("2001:db8::/32"), netip.MustParsePrefix("2002::/16"),
}

func protectedCDNHost(host string) bool {
	host = strings.ToLower(strings.TrimSuffix(host, "."))
	for _, domain := range []string{"tuafjz.cn", "zdmhyg.cn", "lkkwip.cn", "bnfuiu.cn"} {
		if host == domain || strings.HasSuffix(host, "."+domain) {
			return true
		}
	}
	return false
}

func validateCDNAddresses(addresses []string) (err error) {
	// 已切 Rust（portapi-misc-small-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	// Rust 端错误路径以 panic（ERR: 文案）传出，这里恢复成原实现的 error 语义。
	defer func() {
		if r := recover(); r != nil {
			if msg, ok := r.(string); ok && strings.HasPrefix(msg, "ERR:") {
				err = errors.New(strings.TrimPrefix(msg, "ERR:"))
				return
			}
			panic(r)
		}
	}()
	raw, err := json.Marshal(addresses)
	if err != nil {
		return errors.New("地址列表解码失败")
	}
	if out := rustMiscSmall.PortValidateCDNAddresses(string(raw)); out != "" {
		return errors.New(strings.TrimPrefix(out, "ERR:"))
	}
	return nil
}
