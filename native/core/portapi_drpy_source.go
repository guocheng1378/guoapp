package core

// 本文件为 rust-anything 迁移导出包装（录制包装，已随仓库入库）。
// 与被迁逻辑同包（package core），仅薄封装 Port* 导出。
//
// provider_drpy_source.go 的纯函数集群：脚本规范化（base64/gzip 打包形态）/
// gzip 解压（带脚本特征校验）/函数风格判定/TVBox 列表条目转 Drama/播放串转章节。
// drpySource/drpyFuncEngine 的方法（Categories/CatalogPage/Search/Detail/
// ResolveMedia/engineFor）依赖网络与 goja 运行时，按范围跳过。

import (
	"encoding/hex"
	"encoding/json"
)

// PortDrpySourceNormalizeScript 对应 drpyNormalizeScript：单行 base64 或
// base64(gzip(脚本)) 形态解包，解不出脚本特征原样返回。
func PortDrpySourceNormalizeScript(script string) string {
	return drpyNormalizeScript(script)
}

// PortDrpySourceGunzipScript 对应 drpyGunzipScript；data 以 hex 传入，
// 输出 JSON {"ok":bool,"text":...}（ok=false 时 text 恒为空串）。
func PortDrpySourceGunzipScript(dataHex string) string {
	data, err := hex.DecodeString(dataHex)
	if err != nil {
		return "ERR:" + err.Error()
	}
	text, ok := drpyGunzipScript(data)
	out, err := json.Marshal(struct {
		OK   bool   `json:"ok"`
		Text string `json:"text"`
	}{OK: ok, Text: text})
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortDrpySourceIsFuncStyleScript 对应 drpyIsFuncStyleScript。
func PortDrpySourceIsFuncStyleScript(script string) bool {
	return drpyIsFuncStyleScript(script)
}

// PortDrpySourceVodsToDramas 对应 drpyVodsToDramas；vods 以 JSON 串传入
// （普通 Unmarshal 语义，错型整体报 ERR:），输出 Go json.Marshal 口径的
// []Drama（marshal_drama 对齐，含 HTML 转义与键序）。
func PortDrpySourceVodsToDramas(source, vodsJSON string) string {
	var vods []drpyVod
	if err := json.Unmarshal([]byte(vodsJSON), &vods); err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(drpyVodsToDramas(source, vods))
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}

// PortDrpySourceChapters 对应 drpyChapters；vod 以 JSON 串传入（普通
// Unmarshal 语义），输出 Go json.Marshal 口径的 []Chapter，错误返回 ERR: 前缀。
func PortDrpySourceChapters(source, base, sourceID, vodJSON string) string {
	var vod drpyVod
	if err := json.Unmarshal([]byte(vodJSON), &vod); err != nil {
		return "ERR:" + err.Error()
	}
	chapters, err := drpyChapters(source, base, sourceID, vod)
	if err != nil {
		return "ERR:" + err.Error()
	}
	out, err := json.Marshal(chapters)
	if err != nil {
		return "ERR:" + err.Error()
	}
	return string(out)
}
