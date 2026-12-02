#!/usr/bin/env python3
"""一键构建 native/rust 下全部 Rust 包及其 Go 包装层。

背景：Rust 迁移产物（.a/.so 等库文件）按约定不入库，克隆仓库后
native/rust/*/go 里的 cgo 包装层会因为找不到库而链接失败。
本脚本按正确顺序补齐：先构建合并库 portapi-combined-rs（默认特性全开，
一次产出全部成员的单一动态库），再对带 go/ 包装的包执行 go build 验证
链接，一条命令跑完全程。

用法：
  python3 scripts/build_rust_all.py                 # 全量：构建 + 链接验证
  python3 scripts/build_rust_all.py --check         # 只做 cargo check（快，不产库）
  python3 scripts/build_rust_all.py --crate portapi-beabox-rs   # 只构建单个包
  python3 scripts/build_rust_all.py --skip-go       # 跳过 Go 包装层验证
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

# Windows 控制台默认 cp1252 等遗留编码，收尾的中文 print 会抛
# UnicodeEncodeError（CI go-test 12-01 实测红点：库已构建完成却死在打印）。
# 统一强制 UTF-8 并容忍不可映射字符，避免构建成功却以非零退出。
if hasattr(sys.stdout, 'reconfigure'):
    sys.stdout.reconfigure(encoding='utf-8', errors='replace')
    sys.stderr.reconfigure(encoding='utf-8', errors='replace')

root = Path(__file__).resolve().parents[1]
rust_dir = root / 'native' / 'rust'
combined_dir = rust_dir / 'portapi-combined-rs'


def find_crates():
    """按目录名排序返回所有含 Cargo.toml 的包，保证输出顺序稳定。"""
    return sorted(p.parent for p in rust_dir.glob('*/Cargo.toml')
                  if p.parent.name != combined_dir.name)


def run(cmd, cwd, env=None):
    """统一执行入口：失败直接带包名退出，避免错误被后续输出淹没。"""
    print(f'[{cwd.name}] $ {" ".join(cmd)}', flush=True)
    result = subprocess.run(cmd, cwd=cwd, env=env)
    if result.returncode != 0:
        raise SystemExit(f'[{cwd.name}] 命令失败，退出码 {result.returncode}')


def build_combined(cargo_cmd):
    """构建合并库：所有包装层统一链接它，必须先于 go build 产出。"""
    if not combined_dir.is_dir():
        raise SystemExit('缺少合并包，请先运行 scripts/gen_rust_combined.py。')
    run(cargo_cmd, combined_dir)


def main():
    parser = argparse.ArgumentParser(description='构建 native/rust 全部 Rust 包并验证 Go 包装层链接')
    parser.add_argument('--check', action='store_true', help='用 cargo check 代替完整构建（更快，不产出库文件）')
    parser.add_argument('--crate', help='只构建指定包（目录名，如 portapi-beabox-rs）')
    parser.add_argument('--skip-go', action='store_true', help='跳过 Go 包装层验证')
    options = parser.parse_args()

    if not shutil.which('cargo'):
        raise SystemExit('请先安装 Rust 工具链（rustup），再运行本脚本。')
    # cargo 子命令与构建模式：--check 走 cargo check，否则完整构建产出库文件
    cargo_cmd = ['cargo', 'check'] if options.check else ['cargo', 'build', '--release']

    if options.crate:
        # 单包模式：成员包只做编译检查，链接统一走合并库，最后验证对应包装层。
        crates = [c for c in find_crates() if c.name == options.crate]
        if not crates:
            raise SystemExit(f'未找到包 {options.crate}，可用名单：{", ".join(p.name for p in find_crates())}')
        run(cargo_cmd, crates[0])
        build_combined(cargo_cmd)
    else:
        crates = find_crates()
        if not crates:
            raise SystemExit(f'未在 {rust_dir} 下找到任何 Rust 包。')
        if options.check:
            # 检查模式逐包过一遍，定位编译错误更直接。
            for crate in crates:
                run(cargo_cmd, crate)
        build_combined(cargo_cmd)

    if not options.skip_go:
        if not shutil.which('go'):
            print('[提示] 未找到 go 命令，跳过 Go 包装层验证。', flush=True)
        else:
            env = os.environ.copy()
            env.setdefault('GOPROXY', 'https://goproxy.cn,direct')
            env.setdefault('GOSUMDB', 'off')
            env['CGO_ENABLED'] = '1'
            targets = crates if not options.crate else [crates[0]]
            for crate in targets:
                go_dir = crate / 'go'
                if go_dir.is_dir():
                    run(['go', 'build', './...'], go_dir, env=env)

    if options.crate:
        print(f'包 {options.crate} 构建完成。', flush=True)
    else:
        print(f'全部 {len(crates)} 个包构建完成。', flush=True)


if __name__ == '__main__':
    sys.exit(main())
