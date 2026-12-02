# 维护与发布手册（AI 操作指南）

> 面向后续接手的 AI：本项目的升级、构建、发布按此执行。所有命令在本仓库根目录运行。
> 面向用户的说明见 `README.md`；开发约定见 `AGENTS.md`。

## 0. 一句话现状

Flutter + Go 多端短剧 App，四端产物全部由 GitHub Actions 构建并直接挂到 Release：
Android（3 ABI APK）、Windows（zip）、macOS（universal zip）、iOS（未签名 ipa）。
**在线模块是站源修复的第一路径**（尤其红果），改模块→发布到模块商店即可全用户生效，不用重装 App；只有 Dart UI 改动才需要重新构建发版。详见 `AGENTS.md`。

## 1. 固定版本（升级时先核对）

| 组件 | 版本 | 位置 |
|---|---|---|
| Flutter | 3.47.4 (stable) | 各 workflow `subosito/flutter-action` |
| Go | 1.27.2 | 各 workflow `actions/setup-go` + `README` |
| Python | 3.12 | `actions/setup-python` |
| JDK | 17 (temurin) | `build_android.yml` |
| 应用版本 | `0.2.96+NNNN` | `pubspec.yaml` 的 `version:` |
| 模块发布仓库 | `guocheng1378/guoapp-modules` | 商店索引 `index.json` |

升级工具链时：**四个 workflow + `test.yml` 一起改**，别漏。

## 2. Workflow 结构（优化后）

```
.github/workflows/
  test.yml           # 门禁：Go test / flutter analyze / Dart 测试矩阵（push main + PR）
  build_android.yml  # 四端构建，每个都监听 push v* tag + workflow_dispatch
  build_windows.yml
  build_macos.yml
  build_ios.yml
.github/actions/attach-release/action.yml  # 统一发布动作（composite）
```

- **发布=打 `v*` tag**：四个 build workflow 各自被 tag 触发，四端并行构建，产物都挂到该 tag 的同一个 Release（`--clobber` 幂等，重跑不重复）。
- 单独构建某一端：该 workflow 的 `workflow_dispatch`，可填 `release_tag` 挂到指定 Release；留空挂到 `manual-<platform>-<run_id>`。
- `attach-release` 决定 Release tag：tag 构建→tag 名；手动指定→`inputs.release_tag`；都没有→`manual-<platform>-<run_id>`。
- 产物**直接 `gh release upload --clobber`**，不上传 Actions artifact（免费账户 artifact 配额容易满）。
- 注：曾尝试 `build-all`（workflow_call 编排四端）但 GitHub 报 `startup_failure`，已移除；打 tag 是验证可靠的发布方式。

## 3. 升级流程（改代码）

1. 改动前确认是否需要动 Dart UI。能靠在线模块解决的（站源取流/目录/搜索/榜单/弹幕数据），**只改模块并发布模块**，不动 App 版本。
2. 需要动 App 时：
   - 改代码 → `flutter analyze` 通过 → `python scripts/test_matrix.py` 相关测试通过。
   - Go 侧改动跑 `cd native && go test ./...`。
   - **bump 版本**：`pubspec.yaml` 的 `build` 号 +1（当前 2331 → 2332）。
   - **刷新 lock 到镜像源**：跑一次 repub 后，`pubspec.lock` 会被规范化成 `https://pub.dev`：
     ```bash
     python -c "import io;p='pubspec.lock';t=io.open(p,encoding='utf-8').read();n=t.count('https://pub.dev');io.open(p,'w',encoding='utf-8',newline='\n').write(t.replace('https://pub.dev','https://pub.flutter-io.cn'));print('replaced',n)"
     ```
     确认 `grep -c 'pub.dev' pubspec.lock == 0`。**这是 CI 成败关键**：workflow 设 `PUB_HOSTED_URL=pub.flutter-io.cn`，lock 若是 pub.dev，构建脚本的 `flutter pub get --enforce-lockfile` 会报 `Would change N dependencies`（PUB_EXIT=65）。
   - commit + push 到 `private` remote（`guocheng1378/zhenguojian-private` 的 `main`）。
3. 本地快速验证（可选，耗时）：`python scripts/build_android.py --all-sources` 等；CI 是最终权威。

## 4. 发布流程（AI 执行清单）

```bash
# 0) 前置：确认 lock 是镜像源、版本号已 bump、测试通过
grep -c 'pub.dev' pubspec.lock          # 必须为 0
git status --short                        # 工作区干净
python scripts/test_matrix.py            # 全绿

# 1) 提交并推送
git add -A && git commit -m "release <版本>: <变更摘要>"
git push private HEAD:main

# 2) 打 tag 触发四端构建（tag 用版本号 build 号）
git tag v0.2.96.2332 && git push private v0.2.96.2332

# 3) 监控（四端约 5-15 分钟，macOS/Windows 较慢）
gh run list --repo guocheng1378/zhenguojian-private --limit 6
gh run view <run_id> --repo guocheng1378/zhenguojian-private --log-failed   # 失败时

# 4) 验证四端资产都已挂到 Release
gh api repos/guocheng1378/zhenguojian-private/releases \
  --jq '.[] | {tag:.tag_name, n:(.assets|length), names:[.assets[].name]}'
```

期望资产（`<版本>` 如 `0.2.96+2332`）：
- `zhenguojian-<版本>-arm64-v8a.apk` / `-armeabi-v7a.apk` / `-x86_64.apk`
- `zhenguojian-<版本>-windows-x64.zip`
- `zhenguojian-<版本>-macos.zip`
- `zhenguojian-<版本>-ios-unsigned.ipa`

不想打 tag 也能单独构建某端并挂到指定 Release：
```bash
gh workflow run build_android.yml --repo guocheng1378/zhenguojian-private --ref main \
  -f release_tag=v0.2.96.2332
```
（四端全发推荐打 tag，让四个 workflow 各自触发，无需 build-all。）

## 5. 已知坑（都是踩过的，别再犯）

| 坑 | 症状 | 解法 |
|---|---|---|
| lock 源不匹配 | `Would change 127 dependencies` / PUB_EXIT=65 | 提交前把 lock 全部替换为 `pub.flutter-io.cn`（见 §3） |
| `app_build.py` 缺 `pubspec_version()` | macOS `NameError` | 已在仓库修复，勿回退 |
| macOS 链接缺 resolv | `Undefined symbols _res_9_*` | xcconfig 的 `OTHER_LDFLAGS` 含 `-lresolv` |
| macOS 产物名 | 找 `Runner.app` 失败 | 实际是 `zhenguojian.app`，`build_macos.py` 用 glob |
| Windows mpv/ANGLE 下载 22 | CI 下载 GitHub release 被限流 | 两个 7z 已 vendored 在 `packages/media_kit_libs_windows_video/windows/`，CMakeLists 优先用本地 |
| artifact 配额满 | `Artifact storage quota has been hit` | 不用 upload-artifact，直挂 Release |
| build-all 编排失败 | reusable workflow `startup_failure` | 已移除 build-all；打 tag 让四个子 workflow 各自触发（验证可靠） |
| 只改模块却构建软件 | 浪费时间且用户明确反对 | 红果等站源问题优先改在线模块并发布到 `guoapp-modules` |
| test workflow 红名单 | `test_matrix.py` 报多个测试失败（如 TV playback retry）| 已修 Windows `flutter.bat` 查找（WinError 2）；剩余是真实测试失败，非构建问题，发布以 build workflow 成功为准。后续应逐项修测试而非跳过 |

## 6. 模块发布（独立于 App 发版）

站源修复走模块商店，不改 App 版本、不构建：

- 上游模块索引：`https://raw.githubusercontent.com/guoapp-modules/index/main/index.json`
- 我们商店：`guocheng1378/guoapp-modules`，索引 `index.json`，tag `v2.0.x`
- 发布流程（以红果为例）：拉上游新 `main.js`+`manifest.json` → manifest 补 `category`/`family` → git plumbing 建独立 tag → 更新 `index.json` 条目 → push → 远程回读校验。
- 用户 App 内「检查模块更新」即可生效。详情弹窗+更新结果弹窗已实现（`lib/js_module_screen.dart`）。

## 7. 本仓库 remote

- `origin`: `guocheng1378/guoapp`（公开源码镜像）
- `private`: `guocheng1378/zhenguojian-private`（**发布用**，CI 在此跑）

发布目标永远是 `private`。`origin` 仅作源码镜像，改动按需同步即可。
