# Rust 迁移总账（MIGRATION LEDGER）

> 本文件是 Go→Rust 迁移的权威总账：哪些单元已切换、哪些还在 Go、哪些是
> 无业务引用的候选清理。生成于 2026-12-02（main 009d35bb + 本地
> c9346530/f8bedb1b），此后新增迁移单元请同步更新本表。

## 判定方法

- **已切 Rust（带注释）**：Go 业务代码带 `// 已切 Rust（portapi-X-rs）` 注释（全库 317 处标记）。
- **已切 Rust（源文件已删）**：crate 的 `recorded-from.json` 指向的 Go 源文件已物理删除——迁移完成后 Go 实现删除、功能由 crate（经 combined 库）或同 id 内置 JS 模块承载。多为注释规范统一前完成的早期单元。
- **录制包装（未接线）**：`portapi_*.go` 为 rust-anything 录制/对拍用包装，业务代码未 import 其 crate 模块。
- **不可达**：从业务代码 import 的 crate 出发做 Cargo path 依赖闭包，不在闭包内的 crate。

## A. 已切 Rust，Go 侧带切换注释（57 个）

portapi-xbpq-rs、portapi-xbpq-maccms-rs、portapi-xbpq-dom-rs、portapi-netlimit-rs、
portapi-sources-rs、portapi-jsmodule-rs、portapi-misc-small-rs、portapi-misc-small2-rs、
portapi-misc-small3-rs、portapi-helpers-rs、portapi-maccmsapi-rs、portapi-liveepg-rs、
portapi-live-parse-rs、portapi-live-aux-rs、portapi-html-parser-rs、portapi-html-tokenizer-rs、
portapi-html-entity-rs、portapi-custom-sources-rs、portapi-stream-rs、portapi-stream-cache-rs、
portapi-stream-diag-rs、portapi-stream-rewrite-rs、portapi-net-misc-rs、portapi-proxy-rs、
portapi-drpy-rs、portapi-drpy-parse-rs、portapi-drpy-rule-rs、portapi-drpy-source-rs、
portapi-cenc-rs、portapi-webdav-rs、portapi-rankings-huangdou-rs、portapi-rankings-hongguo-rs、
portapi-rankings-douban-rs、portapi-legacy-rs、portapi-lan-rs、portapi-jsmanifest-rs、
portapi-duanju-rs、portapi-downloads-rs、portapi-download-hls-rs、portapi-runtime-rs、
portapi-runtime-normalize-rs、portapi-runtime-hosts-rs、portapi-danmaku-rs、portapi-danmaku-page-rs、
portapi-cover-rs、portapi-categories-rs、portapi-catalog-key-rs、portapi-catalog-merge-rs、
portapi-config-source-rs、portapi-core-misc-rs、portapi-heif-rs、portapi-hongguo-rs、
portapi-playback-routes-rs、portapi-sort-rs、portapi-suggest-rs、portapi-models-rs、
portapi-cluster-b-rs。

（各单元 Go 侧证据见 `grep -rn "已切 Rust" native/`，此处不逐条罗列。）

## B. 已切 Rust，Go 源文件已删、无切换注释（12 个）

功能由 crate（经 combined 库）或同 id 内置 JS 模块（`native/core/bundled/`）承载：

| crate | 已删的 Go 源文件 | 现状 |
|---|---|---|
| portapi-beabox-rs | core/provider_beabox.go | 站源已迁内置 JS 模块，crate 无业务引用（见 D） |
| portapi-dongpiandi-rs | core/provider_dongpiandi.go | 同上 |
| portapi-hanxiaoquan-rs | core/provider_hanxiaoquan.go | 同上 |
| portapi-heitao-rs | core/provider_heitao.go | Go 源已删，但 crate 被 portapi-misc-small3-rs 当库依赖（集数解析），**仍活跃** |
| portapi-hongguo-search-seasons-rs | core/provider_hongguo_search_seasons.go | 站源已迁内置 JS 模块，crate 无业务引用（见 D） |
| portapi-hongguo-sign-rs | core/provider_hongguo_comment_sign.go | 同上 |
| portapi-hongguo-v5-sign-rs | core/portapi_hongguo_v5_sign.go | 同上 |
| portapi-huangdou-rs | core/provider_huangdou.go | 部分恢复（见 C），crate 本体无业务引用（见 D） |
| portapi-huangju-rs | core/provider_huangju.go | 站源已迁内置 JS 模块，crate 无业务引用（见 D） |
| portapi-jinguoduanju-rs | core/provider_jinguoduanju_client.go | 同上 |
| portapi-merge-rs | core/provider_huangguo.go | Go 源已删，但 crate 被 portapi-misc-small3-rs、portapi-danmaku-page-rs 当库依赖，**仍活跃** |
| portapi-yeguo-rs | core/provider_yeguo.go | 站源已迁内置 JS 模块，crate 无业务引用（见 D） |

## C. 特殊状态

| crate | 状态 | 依据 |
|---|---|---|
| portapi-huangdou-rs | 黄豆源混合态：网络客户端子集已从 Go 恢复（provider_rankings.go:259 注释），解析纯函数仍走 Rust（经 portapi-rankings-huangdou-rs 桥接） | provider_rankings.go:259-266 |
| portapi-build-rs | 录制包装未接线（native/core/portapi_build.go 无 crate import），crate 无业务引用（见 D） | portapi_build.go:3 |
| portapi-cluster-a-rs | 对应 Go 包装文件已不存在（recorded-from: core/app_metadata.go），crate 完全孤儿（见 D） | 目录核查 |
| portapi-misc-small4-rs | 录制包装未接线（native/core/portapi_misc_small4.go 无 crate import），crate 无业务引用（见 D） | portapi_misc_small4.go |
| portapi-webmedia-rs | 录制包装未接线（native/provider/portapi_webmedia.go 无 crate import），crate 无业务引用（见 D） | portapi_webmedia.go |
| portapi-normalize-rs | 无业务引用，疑被 portapi-runtime-normalize-rs 取代（见 D） | 依赖闭包分析 |
| portapi-sortmeta-rs | 无业务引用（见 D） | 依赖闭包分析 |
| portapi-rankings-core-rs | 无业务引用（见 D） | 依赖闭包分析 |
| portapi-rankings-hongguo-doc-rs | 无业务引用，疑被 portapi-rankings-hongguo-rs 取代（见 D） | 依赖闭包分析 |
| portapi-go-compat | Go 标准库行为兼容层（对拍基建），非业务单元 | 目录 go-compat/ |
| portapi-combined-rs | 合并动态库，非独立单元（scripts/gen_rust_combined.py 自动发现成员） | gen_rust_combined.py |

## D. 不可达 crate（依赖闭包分析，2026-12-02）

从业务代码 import 的 58 个 crate 出发做 Cargo path 依赖传递闭包，可达 61 个。
以下 16 个不可达（不含 combined / go-compat 两个基建）。**注意：不可达 ≠ 可删——
其中录制包装保留对拍价值，站源类 crate 保留录制用例（cases.jsonl）供重录参考。
删除前须确认 combined 库构建与 CI 不受影响。**

**决定（2026-12-02，用户确认）：全部保留，不删除。** 它们不占安装包体积
（构建按依赖裁剪），仅占仓库空间；录制用例与对拍价值优先。后续如需清理，
须重新评估并再次征得确认。

| crate | 性质 |
|---|---|
| portapi-beabox-rs | 站源已迁 JS 模块，Go 源已删 |
| portapi-cluster-a-rs | 录制包装，Go 包装文件已不存在 |
| portapi-dongpiandi-rs | 站源已迁 JS 模块 |
| portapi-hanxiaoquan-rs | 站源已迁 JS 模块 |
| portapi-hongguo-search-seasons-rs | 站源已迁 JS 模块 |
| portapi-hongguo-sign-rs | 站源已迁 JS 模块 |
| portapi-hongguo-v5-sign-rs | 站源已迁 JS 模块 |
| portapi-huangdou-rs | 黄豆旧全量移植，客户端已回 Go、解析走 rankings-huangdou |
| portapi-huangju-rs | 站源已迁 JS 模块 |
| portapi-jinguoduanju-rs | 站源已迁 JS 模块 |
| portapi-misc-small4-rs | 录制包装未接线 |
| portapi-normalize-rs | 疑被 runtime-normalize 取代 |
| portapi-rankings-core-rs | 疑被 rankings-hongguo/rankings-huangdou 取代 |
| portapi-rankings-hongguo-doc-rs | 疑被 rankings-hongguo 取代 |
| portapi-sortmeta-rs | 无引用 |
| portapi-webmedia-rs | 录制包装未接线 |
| portapi-yeguo-rs | 站源已迁 JS 模块 |

（heitao、merge 虽 Go 源已删，但被 misc-small3 / danmaku-page 当库依赖，**不在**此列。）

## 统计

- crate 总数：80（含 combined 合并库 + go-compat 兼容层，实际迁移单元 78）
- 已切 Rust 且带注释：57
- 已切 Rust（Go 源已删、无注释）：12（其中 heitao、merge 仍作为库依赖活跃）
- 录制包装/未接线/疑似取代：11
- 业务直接引用：58；传递可达：61

## 维护约定

1. 新迁移单元收口时，在 Go 侧留 `// 已切 Rust（portapi-X-rs）` 注释；若 Go 源文件
   物理删除，在本表 B 节补一行。
2. 录制包装文件头统一写「录制包装，已随仓库入库」（2026-12-02 已修正 42 处
   「仅本地副本，不入库」的陈旧说法——包装层自第 64 单元 a55ef5e6 起已批量入库）。
3. 删除 crate 前先重跑依赖闭包分析，并重跑 `python3 scripts/gen_rust_combined.py --check`。
