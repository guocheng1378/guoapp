package core

import (
	"encoding/json"
	"net/http"

	rustStreamRewrite "rust-anything.local/portapi_stream_rewrite_rs"
)

// 流媒体清单改写与缓存集群（app_stream.go 的 nativeAsset/nativeRewrite +
// app_stream_manifest_cache.go 全部纯函数）迁移导出包装。
// nativeStreamSession/nativeStreamServer 含 mutex/context 等不可序列化字段，
// 桥接用快照 DTO：会话视图（token/origin/key/assets）进、资产表出。
// 清单缓存两项已切 Rust（portapi-stream-rewrite-rs），状态视图类型随切删除。

// streamAssetView 是 nativeStreamAsset 的桥接视图：Data 走 Go []byte 的
// base64 编解码口径（nil → null、空非 nil → ""）。
type streamAssetView struct {
	Address     string `json:"address"`
	Data        []byte `json:"data"`
	ContentType string `json:"contentType"`
	Total       int64  `json:"total"`
	Etag        string `json:"etag"`
	Modified    string `json:"modified"`
}

// streamSessionView 是 nativeRewrite 的会话快照入参：仅携带改写路径消费的
// 字段（token/origin/key/assets），mutex/context 等运行时字段不参与桥接。
type streamSessionView struct {
	Token  string                     `json:"token"`
	Origin string                     `json:"origin"`
	Key    []byte                     `json:"key"`
	Assets map[string]streamAssetView `json:"assets"`
}

type streamRewriteOut struct {
	Output string                     `json:"output"`
	Assets map[string]streamAssetView `json:"assets"`
}

// PortNativeManifestValidator 包装 nativeManifestValidator（上游校验符）。
func PortNativeManifestValidator(headersJSON string) string {
	var header http.Header
	if err := json.Unmarshal([]byte(headersJSON), &header); err != nil {
		return "ERR:" + err.Error()
	}
	return nativeManifestValidator(header)
}

// PortNativeManifestVOD 包装 nativeManifestVOD（点播判定）。
func PortNativeManifestVOD(manifest string) bool {
	return nativeManifestVOD(manifest)
}

// PortNativeRewrite 包装 nativeRewrite（清单地址改写）：会话快照进、
// 改写结果与改写后资产表出；改写失败报 "ERR:" + 原错误文案。
func PortNativeRewrite(viewJSON string, body string, base string) string {
	var view streamSessionView
	if err := json.Unmarshal([]byte(viewJSON), &view); err != nil {
		return "ERR:" + err.Error()
	}
	session := &nativeStreamSession{
		assets: make(map[string]nativeStreamAsset, len(view.Assets)),
		key:    view.Key,
		origin: view.Origin,
	}
	for id, asset := range view.Assets {
		session.assets[id] = nativeStreamAsset{
			address:     asset.Address,
			data:        asset.Data,
			contentType: asset.ContentType,
			total:       asset.Total,
			etag:        asset.Etag,
			modified:    asset.Modified,
		}
	}
	stream := &nativeStreamServer{}
	output, err := stream.nativeRewrite(view.Token, session, body, base)
	if err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(streamRewriteOut{Output: output, Assets: streamAssetViews(session.assets)})
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortNativeManifestStore 包装 nativeStoreManifest（清单缓存写入与逐出）。
// 已切 Rust（portapi-stream-rewrite-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortNativeManifestStore(stateJSON string, base string, validator string, rewritten string) string {
	// 已切 Rust（portapi-stream-rewrite-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustStreamRewrite.PortNativeManifestStore(stateJSON, base, validator, rewritten)
}

// PortNativeManifestCached 包装 nativeCachedManifest（清单缓存命中回放）。
// 已切 Rust（portapi-stream-rewrite-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
func PortNativeManifestCached(stateJSON string, base string, validator string) string {
	// 已切 Rust（portapi-stream-rewrite-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustStreamRewrite.PortNativeManifestCached(stateJSON, base, validator)
}

// streamAssetViews 把会话资产表转成桥接视图。
func streamAssetViews(assets map[string]nativeStreamAsset) map[string]streamAssetView {
	out := make(map[string]streamAssetView, len(assets))
	for id, asset := range assets {
		out[id] = streamAssetView{
			Address:     asset.address,
			Data:        asset.data,
			ContentType: asset.contentType,
			Total:       asset.total,
			Etag:        asset.etag,
			Modified:    asset.modified,
		}
	}
	return out
}
