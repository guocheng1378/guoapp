#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成合并版 Rust 动态库 portapi-combined-rs。

背景：全切迁移后每个 portapi-* 包各自产出一份 cdylib，每份都静态内嵌
一份 Rust std，54+ 份库随 APK 重复打包，体积翻倍。本脚本把所有带 Go
包装层的包合并成一个 cdylib：std 与公共依赖只链接一次，APK 只带一份
libportapi_combined_rs.so。

产物（native/rust/portapi-combined-rs/）：
  Cargo.toml  每个成员包一个 feature（默认全开，宿主机 cargo build 即全量）；
              Android 构建按 go list 解析的依赖闭包传 --features 裁剪。
  src/lib.rs  每个成员包一段 #[used] 保活静态：引用其全部 no_mangle 导出，
              确保合并库对外符号与逐包产物完全一致。

成员判定：native/rust/ 下 Cargo.toml 声明 crate-type 含 cdylib、且带 go/
包装层目录的包。新增或删除成员包后重跑本脚本再提交。

用法：
  python3 scripts/gen_rust_combined.py            # 生成/刷新合并包
  python3 scripts/gen_rust_combined.py --check    # 只校验产物是否过期
"""
import argparse
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]
rust_dir = root / 'native' / 'rust'
combined_dir = rust_dir / 'portapi-combined-rs'

# 导出符号：统一由 rust-anything 生成，命名固定为 rust_anything_ 前缀。
SYMBOL_RE = re.compile(
    r'pub\s+(?:unsafe\s+)?extern\s+"C"\s+fn\s+(rust_anything_\w+)')
CRATE_TYPE_RE = re.compile(r'crate-type\s*=\s*\[([^\]]*)\]')
MODULE_RE = re.compile(r'^module\s+rust-anything\.local/(\w+)\s*$', re.M)


def find_members():
    """返回 [(目录名, go模块名, [导出符号名])]，按目录名排序保证产物稳定。"""
    members = []
    for cargo in sorted(rust_dir.glob('*/Cargo.toml')):
        crate = cargo.parent
        if crate.name == combined_dir.name:
            continue
        text = cargo.read_text(encoding='utf-8')
        types = CRATE_TYPE_RE.search(text)
        if not types or 'cdylib' not in types.group(1):
            continue
        go_mod = crate / 'go' / 'go.mod'
        if not go_mod.is_file():
            continue  # 无 Go 包装层的包不直接对外暴露，无需进合并库
        module = MODULE_RE.search(go_mod.read_text(encoding='utf-8'))
        if not module:
            raise SystemExit(f'{go_mod} 未找到 rust-anything.local 模块名')
        symbols = sorted({m.group(1) for path in crate.glob('src/*.rs')
                          for m in SYMBOL_RE.finditer(path.read_text(encoding='utf-8'))})
        if not symbols:
            raise SystemExit(f'{crate.name} 未扫描到导出符号，请确认 src/*.rs')
        members.append((crate.name, module.group(1), symbols))
    if not members:
        raise SystemExit('未找到任何可合并的成员包')
    return members


def generate(members):
    """写出 Cargo.toml 与 src/lib.rs，内容完全由成员清单决定。"""
    deps, features, keeps = [], [], []
    for crate, module, symbols in members:
        feature = module  # go 模块名即 feature 名，与 build_native 的闭包解析对齐
        ident = module  # 包名带连字符不能作 Rust 标识符，统一用下划线重命名引用
        deps.append(f'{ident} = {{ path = "../{crate}", package = "{crate}", optional = true }}')
        features.append(f'{feature} = ["dep:{ident}"]')
        keep_items = '\n'.join(
            f'    Keep({ident}::{sym} as *const ()),'
            for sym in symbols)
        keeps.append(f'''
// {crate}：{len(symbols)} 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "{feature}")]
#[used]
static KEEP_{module.upper()}: [Keep; {len(symbols)}] = [
{keep_items}
];
''')
    cargo_toml = f'''# 本文件由 scripts/gen_rust_combined.py 生成，请勿手改；成员变化后重跑该脚本。
# 合并全部 portapi 包装包为单一 cdylib：std 与公共依赖只链接一次，
# 替代逐包 cdylib 随 APK 重复打包的旧方案（体积减半以上）。
[package]
name = "portapi-combined-rs"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
{chr(10).join(deps)}

[features]
# 默认全开：宿主机直接 cargo build 即得全量库，供 go build/tests 链接。
default = [
{chr(10).join(f'    "{f}",' for f in [f.split(" =")[0] for f in features])}
]
{chr(10).join(features)}

[profile.release]
lto = true
# 产物直接进 APK，构建期剥掉符号表，省去额外 strip 步骤。
strip = "symbols"
'''
    lib_rs = f'''//! 合并版 Rust 动态库入口，由 scripts/gen_rust_combined.py 生成，请勿手改。
//!
//! 每个成员包的 no_mangle 导出必须原样出现在本库的导出表里，Go 包装层
//! 才能按原符号名动态链接。#[used] 保活静态把成员包的全部导出钉在最终
//! 产物里，防止链接器裁剪；feature 关闭时对应成员整段不参与编译。

#![allow(dead_code)]

/// 保活载体：只关心指针本身，不关心被引用函数的签名。
struct Keep(*const ());
// 静态量要求 Sync，裸指针不满足，这里只读不碰，手动声明线程安全。
unsafe impl Sync for Keep {{}}
{chr(10).join(keeps)}
'''
    combined_dir.mkdir(parents=True, exist_ok=True)
    (combined_dir / 'src').mkdir(exist_ok=True)
    (combined_dir / 'Cargo.toml').write_text(cargo_toml, encoding='utf-8')
    (combined_dir / 'src' / 'lib.rs').write_text(lib_rs, encoding='utf-8')


def check(members):
    """校验已提交的生成物与当前成员清单一致，过期则报错。"""
    stale = []
    for crate, module, symbols in members:
        lib_rs = combined_dir / 'src' / 'lib.rs'
        cargo = combined_dir / 'Cargo.toml'
        if not lib_rs.is_file() or not cargo.is_file():
            stale.append('生成物缺失，请运行 scripts/gen_rust_combined.py')
            break
        if f'static KEEP_{module.upper()}' not in lib_rs.read_text(encoding='utf-8'):
            stale.append(crate)
        # 依赖行按「下划线标识符 = { path = "../目录名", package = "目录名" }」生成。
        if f'{{ path = "../{crate}", package = "{crate}"' not in cargo.read_text(encoding='utf-8'):
            stale.append(crate)
    if stale:
        raise SystemExit('合并包过期，缺少成员：' + ', '.join(sorted(set(stale))))
    print('合并包与成员清单一致。')


def main():
    parser = argparse.ArgumentParser(description='生成/校验合并版 Rust 动态库')
    parser.add_argument('--check', action='store_true', help='只校验生成物是否过期')
    options = parser.parse_args()
    members = find_members()
    print(f'成员包 {len(members)} 个，导出符号 '
          f'{sum(len(s) for _, _, s in members)} 个。')
    if options.check:
        check(members)
    else:
        generate(members)
        print(f'已生成 {combined_dir.relative_to(root)}')


if __name__ == '__main__':
    sys.exit(main())
