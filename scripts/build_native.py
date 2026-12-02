import argparse
import os
import platform
import re
import shutil
import subprocess
from pathlib import Path

from app_build import linker_flags

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument('--platform', choices=['android', 'windows', 'darwin'], required=True)
parser.add_argument('--abi', action='append', choices=['arm64-v8a', 'armeabi-v7a', 'x86_64'])
options = parser.parse_args()

environment = os.environ.copy()
environment.setdefault('GOPROXY', 'https://goproxy.cn,direct')
environment.setdefault('GOSUMDB', 'off')
environment['CGO_ENABLED'] = '1'
go = shutil.which('go')
if not go:
    raise SystemExit('请先安装 Go 1.24.1 或更新版本。')
bootstrap_env = environment.copy()
bootstrap_env['GOSUMDB'] = os.environ.get('GOSUMDB', 'sum.golang.org')
if bootstrap_env['GOSUMDB'] == 'off':
    bootstrap_env['GOSUMDB'] = 'sum.golang.org'
toolchain_root = subprocess.check_output([go, 'env', 'GOROOT'], cwd=root / 'native',
    env=bootstrap_env, text=True).strip()
go = str(Path(toolchain_root) / 'bin' / ('go.exe' if platform.system() == 'Windows' else 'go'))

RUST_DIR = root / 'native' / 'rust'

def rust_needed_crates(architecture):
    """静态解析安卓桥接层实际引用的 Rust 包装包名集合。

    依赖集随 GOOS/GOARCH 变化（平台专属代码路径），不能用宿主链接结果代替；
    go list -deps 不需要链接，直接给出目标平台的完整依赖闭包。
    """
    env = environment.copy()
    env.update(GOOS='android', GOARCH=architecture)
    if architecture == 'arm':
        env['GOARM'] = '7'
    out = subprocess.run([go, 'list', '-deps', './bridge'],
                         cwd=root / 'native', env=env, text=True, check=True,
                         capture_output=True).stdout
    return {m.group(1) for m in
            (re.fullmatch(r'rust-anything\.local/(portapi_\w+)', line) for line in out.splitlines())
            if m}

def build_rust_android(ndk, host, abis, staging_root):
    """交叉编译合并库 portapi-combined-rs 并把产物归位到 jniLibs。

    全部 portapi 包装包合并为单一 cdylib（scripts/gen_rust_combined.py 生成）：
    std 与公共依赖只链接一次，APK 只带一份 libportapi_combined_rs.so，替代
    逐包 cdylib 重复打包的旧方案。每个 ABI 按 go list 解析的依赖闭包传
    --features，只编该平台实际引用的成员包。

    包装层 cgo 固定链接 ${SRCDIR}/../../portapi-combined-rs/target/release
    （宿主机产物），交叉编译时通过 CGO_LDFLAGS 追加 -L 指向本函数产出的
    目标平台目录；该 -L 排在包装层路径之前，lld 会优先命中目标平台库，
    不会碰到宿主机库。
    """
    if not shutil.which('cargo'):
        raise SystemExit('请先安装 Rust 工具链（rustup），再运行本脚本。')
    combined = RUST_DIR / 'portapi-combined-rs'
    if not combined.is_dir():
        raise SystemExit('缺少合并包，请先运行 scripts/gen_rust_combined.py。')
    bin_dir = ndk / 'toolchains' / 'llvm' / 'prebuilt' / host / 'bin'
    triples = {
        'arm64-v8a': ('aarch64-linux-android', 'aarch64-linux-android26-clang'),
        'armeabi-v7a': ('armv7-linux-androideabi', 'armv7a-linux-androideabi26-clang'),
        'x86_64': ('x86_64-linux-android', 'x86_64-linux-android26-clang'),
    }
    # 各 ABI 的依赖闭包可能不同，逐个解析；包目录 portapi-x-y-rs 对应
    # go.mod 里的模块名 rust-anything.local/portapi_x_y_rs。
    goarch = {'arm64-v8a': 'arm64', 'armeabi-v7a': 'arm', 'x86_64': 'amd64'}
    needed = {abi: rust_needed_crates(goarch[abi]) for abi in abis}
    # 尊重 CARGO_TARGET_DIR：磁盘紧张的机器可指到共享目录，构建完统一清理。
    cargo_target_dir = os.environ.get('CARGO_TARGET_DIR')
    for abi in abis:
        triple, linker_name = triples[abi]
        linker = bin_dir / (linker_name + ('.cmd' if platform.system() == 'Windows' else ''))
        if not linker.exists():
            raise SystemExit('缺少 Android NDK 编译器：' + str(linker))
        staging = staging_root / abi
        staging.mkdir(parents=True, exist_ok=True)
        env = os.environ.copy()
        # cargo 按 triple 命名链接器环境变量，例如 aarch64-linux-android →
        # CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER。
        env['CARGO_TARGET_' + triple.upper().replace('-', '_') + '_LINKER'] = str(linker)
        # 传递依赖里的 cc-rs（如 psl）按 CC_<triple> 找 C 编译器；NDK 只提供
        # 带 API 等级的版本化 clang，显式指过去，ar 同理。
        env['CC_' + triple.replace('-', '_')] = str(linker)
        env['AR_' + triple.replace('-', '_')] = str(bin_dir / 'llvm-ar')
        # rquickjs-sys 在 android 目标走 bindgen 生成绑定，libclang 默认找不到
        # NDK 头文件；显式给 sysroot 与目标子目录，并声明 API 等级。
        sysroot = ndk / 'toolchains' / 'llvm' / 'prebuilt' / host / 'sysroot'
        env['BINDGEN_EXTRA_CLANG_ARGS'] = (
            f'--sysroot={sysroot} -isystem {sysroot}/usr/include/{triple} -D__ANDROID_API__=26'
        )
        features = ' '.join(sorted(needed[abi]))
        print(f'[rust:{abi}] portapi-combined-rs（{len(needed[abi])} 个成员）', flush=True)
        subprocess.run(['cargo', 'build', '--release', '--target', triple,
                        '--no-default-features', '--features', features],
                       cwd=combined, env=env, check=True)
        crate_target = Path(cargo_target_dir) if cargo_target_dir else combined / 'target'
        for lib in (crate_target / triple / 'release').glob('lib*.so'):
            shutil.copy2(lib, staging / lib.name)
    return staging_root

def build(goos, architecture, compiler, output, extra=None):
    output.parent.mkdir(parents=True, exist_ok=True)
    build_env = environment.copy()
    build_env.update(GOOS=goos, GOARCH=architecture, CC=str(compiler))
    if extra:
        build_env.update(extra)
    print('Building ' + str(output.relative_to(root)), flush=True)
    subprocess.run([go, 'build', '-mod=mod', '-trimpath', '-buildmode=c-shared',
                    '-ldflags=' + linker_flags(), '-o', str(output), './bridge'],
                   cwd=root / 'native', env=build_env, check=True)

if options.platform == 'android':
    sdk = os.environ.get('ANDROID_HOME') or os.environ.get('ANDROID_SDK_ROOT')
    if not sdk:
        raise SystemExit('请设置 ANDROID_HOME 为 Android SDK 目录。')
    ndk = Path(os.environ.get('ANDROID_NDK_HOME', Path(sdk) / 'ndk' / '28.2.13676358'))
    host = {'Darwin': 'darwin-x86_64', 'Linux': 'linux-x86_64', 'Windows': 'windows-x86_64'}[platform.system()]
    compilers = ndk / 'toolchains' / 'llvm' / 'prebuilt' / host / 'bin'
    mappings = {
        'arm64-v8a': ('arm64', 'aarch64-linux-android26-clang'),
        'armeabi-v7a': ('arm', 'armv7a-linux-androideabi26-clang'),
        'x86_64': ('amd64', 'x86_64-linux-android26-clang'),
    }
    # 先交叉编译 Rust 库并归位 jniLibs，再编 Go 桥接层。
    rust_staging = build_rust_android(ndk, host, options.abi or list(mappings),
                                      root / 'native' / 'build' / 'rust-android')
    jni_libs = root / 'android' / 'app' / 'src' / 'main' / 'jniLibs'
    for abi in options.abi or list(mappings):
        (jni_libs / abi).mkdir(parents=True, exist_ok=True)
        # 合并库方案下逐包 cdylib 已废弃；清掉历史构建残留，避免旧库混进 APK。
        for stale in (jni_libs / abi).glob('libportapi_*.so'):
            if stale.name != 'libportapi_combined_rs.so':
                stale.unlink()
        for lib in (root / 'native' / 'build' / 'rust-android' / abi).glob('lib*.so'):
            shutil.copy2(lib, jni_libs / abi / lib.name)
    for abi in options.abi or list(mappings):
        architecture, name = mappings[abi]
        compiler = compilers / (name + ('.cmd' if platform.system() == 'Windows' else ''))
        if not compiler.exists():
            raise SystemExit('缺少 Android NDK 编译器：' + str(compiler))
        output = root / 'android' / 'app' / 'src' / 'main' / 'jniLibs' / abi / 'libduanju_core.so'
        # 桥接层动态链接的 Rust 库必须与 libduanju_core.so 一同进入 jniLibs，
        # 否则设备上 dlopen 时因缺库失败；-L 指向交叉编译产物目录。
        rust_libs = rust_staging / abi
        extra = {'CGO_LDFLAGS': f'-L{rust_libs} -Wl,-z,max-page-size=16384'}
        if architecture == 'arm':
            extra['GOARM'] = '7'
        build('android', architecture, compiler, output, extra)
elif options.platform == 'windows':
    combined_lib = RUST_DIR / 'portapi-combined-rs' / 'target' / 'release' / 'portapi_combined_rs.dll'
    if not combined_lib.exists():
        raise SystemExit('缺少合并库，请先运行 scripts/build_rust_all.py 产出 '
                         'portapi-combined-rs 的宿主机产物。')
    compiler = shutil.which('x86_64-w64-mingw32-gcc') or (shutil.which('gcc') if platform.system() == 'Windows' else None)
    if not compiler:
        raise SystemExit('请安装 MinGW-w64，并将其 bin 目录加入 PATH。')
    build('windows', 'amd64', compiler, root / 'windows' / 'runner' / 'duanju_core.dll',
          {'CGO_LDFLAGS': '-static-libgcc'})
else:
    combined_lib = (RUST_DIR / 'portapi-combined-rs' / 'target' / 'release' /
                    ('libportapi_combined_rs.dylib' if platform.system() == 'Darwin'
                     else 'libportapi_combined_rs.so'))
    if not combined_lib.exists():
        raise SystemExit('缺少合并库，请先运行 scripts/build_rust_all.py 产出 '
                         'portapi-combined-rs 的宿主机产物。')
    compiler = shutil.which('clang')
    if not compiler:
        raise SystemExit('需要安装 Xcode Command Line Tools。')
    build('darwin', 'arm64' if platform.machine() == 'arm64' else 'amd64', compiler,
          root / 'native' / 'build' / 'darwin' / 'libduanju_core.dylib')
