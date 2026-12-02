package core

import (
	"net/http"
	"testing"

	"github.com/dop251/goja"
)

// TestOmitFetchMetadataDropsSecFetchHeaders 验证模块媒体凭证声明
// omitFetchMetadata 后，请求不再携带 Sec-Fetch-Mode / Sec-Fetch-Dest：
// 个别 CDN 见到这类头直接断开连接。
func TestOmitFetchMetadataDropsSecFetchHeaders(t *testing.T) {
	request, _ := http.NewRequest(http.MethodGet, "https://cdn.omit-test.example/v.mp4", nil)
	request.Header.Set("Sec-Fetch-Mode", "navigate")
	request.Header.Set("Sec-Fetch-Dest", "video")

	// 未声明时保留两个头。
	keep := &providerMediaCredentials{userAgent: "UA"}
	if err := keep.apply(request); err != nil {
		t.Fatalf("apply: %v", err)
	}
	if request.Header.Get("Sec-Fetch-Mode") == "" || request.Header.Get("Sec-Fetch-Dest") == "" {
		t.Fatal("credentials without omitFetchMetadata must keep Sec-Fetch headers")
	}

	// 声明后两个头都被删除，其余头不受影响。
	omit := &providerMediaCredentials{userAgent: "UA", omitFetchMetadata: true}
	if err := omit.apply(request); err != nil {
		t.Fatalf("apply: %v", err)
	}
	if request.Header.Get("Sec-Fetch-Mode") != "" || request.Header.Get("Sec-Fetch-Dest") != "" {
		t.Fatalf("omitFetchMetadata must drop Sec-Fetch headers: %+v", request.Header)
	}
	if request.Header.Get("User-Agent") != "UA" {
		t.Fatalf("omitFetchMetadata must not affect other headers: %+v", request.Header)
	}
}

// TestModuleMediaParsesOmitFetchMetadata 验证模块返回的媒体对象里
// credentials.omitFetchMetadata 布尔能被解析进凭证。
func TestModuleMediaParsesOmitFetchMetadata(t *testing.T) {
	vm := goja.New()
	value, _ := vm.RunScript("omit.js", `({url:"https://cdn.omit-test.example/v.mp4", credentials:{cookie:"c", omitFetchMetadata:true}})`)
	media := jsProviderMediaFromValue(vm, value, 0)
	if media.credentials == nil || !media.credentials.omitFetchMetadata {
		t.Fatalf("omitFetchMetadata not parsed: %+v", media.credentials)
	}

	// 缺省（未声明）时为 false。
	value, _ = vm.RunScript("omit-default.js", `({url:"https://cdn.omit-test.example/v.mp4", credentials:{cookie:"c"}})`)
	media = jsProviderMediaFromValue(vm, value, 0)
	if media.credentials == nil || media.credentials.omitFetchMetadata {
		t.Fatalf("omitFetchMetadata must default to false: %+v", media.credentials)
	}
}
