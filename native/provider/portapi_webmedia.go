package provider

// 迁移试点导出包装（webmedia.go + webhtml.go 纯字符串函数）：把不依赖
// 网络与 DOM 树的纯函数包成导出形式供 rust-anything 识别。录制包装，已随仓库入库。
//
// 依赖说明：
//   - ResolveWebMedia 依赖 Host 接口（真实网络拉播放列表），不迁；
//   - HTMLAttr/HTMLClass/HTMLNodes/HTMLFirstClass/HTMLText 依赖
//     golang.org/x/net/html 的 DOM 树，跨桥无法传树，本批不迁；
//   - M3U8Duration 返回 time.Duration，跨桥改传纳秒 int64。

// PortPlayerURL 包装 PlayerURL。
func PortPlayerURL(body string) string { return PlayerURL(body) }

// PortNormalizePlaybackURL 包装 NormalizePlaybackURL。
func PortNormalizePlaybackURL(raw string) string { return NormalizePlaybackURL(raw) }

// PortDecodeUnicode 包装 DecodeUnicode。
func PortDecodeUnicode(value string) string { return DecodeUnicode(value) }

// PortM3U8Duration 包装 M3U8Duration（返回纳秒）。
func PortM3U8Duration(raw string) int64 { return int64(M3U8Duration(raw)) }

// PortAbsolute 包装 Absolute。
func PortAbsolute(base, reference string) string { return Absolute(base, reference) }

// PortEpisodeNumber 包装 EpisodeNumber。
func PortEpisodeNumber(raw string, fallback int) int { return EpisodeNumber(raw, fallback) }
