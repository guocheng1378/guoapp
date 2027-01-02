"""构建 macOS 版真果鉴：Go 核心(c-archive) → universal 静态库 → Flutter .app。

与 iOS 同一套 FFI 入口（DuanjuRequest/DuanjuFree），区别是 macOS 直接链进
可执行文件、Dart 侧走 DynamicLibrary.process()。链接参数在
macos/Flutter/Flutter-{Debug,Release}.xcconfig，本脚本只负责产出静态库并
驱动 flutter build macos。
"""
import argparse
import hashlib
import os
import platform
import re
import shutil
import subprocess
import sys
from pathlib import Path

from app_build import APP_SLUG, flutter_arguments, linker_flags
from build_mirrors import china_mirror_environment, mirrored_pub_lockfile

root = Path(__file__).resolve().parents[1]


def run(arguments, **kwargs):
    subprocess.run(arguments, cwd=kwargs.pop('cwd', root), check=True, **kwargs)


def build_core():
    if platform.system() != 'Darwin':
        raise SystemExit('macOS 构建需要在 macOS 上运行（Go c-archive + Xcode SDK）。')
    go = shutil.which('go')
    if not go:
        raise SystemExit('请安装 Go 1.24.1 或更新版本。')
    environment = os.environ.copy()
    environment.setdefault('GOPROXY', 'https://goproxy.cn,direct')
    environment.setdefault('GOSUMDB', 'off')
    environment['CGO_ENABLED'] = '1'
    environment['GOTOOLCHAIN'] = os.environ.get('GOTOOLCHAIN', 'auto')
    universal = root / 'native' / 'build' / 'macos' / 'universal'
    universal.mkdir(parents=True, exist_ok=True)
    archives = []
    for architecture in ('arm64', 'amd64'):
        directory = root / 'native' / 'build' / 'macos' / architecture
        directory.mkdir(parents=True, exist_ok=True)
        output = directory / 'libDuanjuCore.a'
        build_env = environment | {'GOOS': 'darwin', 'GOARCH': architecture}
        run([go, 'build', '-trimpath', '-buildmode=c-archive',
             '-ldflags=' + linker_flags(),
             '-o', str(output), './bridge'], cwd=root / 'native', env=build_env)
        archives.append(output)
        headers = directory / 'DuanjuCore.h'
        if headers.exists():
            shutil.copy2(headers, universal / 'DuanjuCore.h')
    if len(archives) == 1:
        shutil.copy2(archives[0], universal / 'libDuanjuCore.a')
    else:
        run(['lipo', '-create', *[str(item) for item in archives],
             '-output', str(universal / 'libDuanjuCore.a')])


def main():
    parser = argparse.ArgumentParser(description='构建 macOS 版真果鉴')
    parser.add_argument('--core-only', action='store_true')
    options = parser.parse_args()
    build_core()
    if options.core_only:
        return
    flutter = shutil.which('flutter')
    if not flutter:
        raise SystemExit('请安装 Flutter 并加入 PATH。')
    with china_mirror_environment(os.environ.copy(), False, gradle=False) as env:
        with mirrored_pub_lockfile(root, env):
            run([flutter, 'pub', 'get', '--enforce-lockfile'], env=env)
            # fvp 内核引入 mdk pod：CDN 规格缓存过期会让 flutter build 内部的
            # pod install 报「spec satisfying the dependency: mdk」找不到，
            # 构建前先刷新规格仓库。
            if shutil.which('pod'):
                run(['pod', 'repo', 'update'])
            run([flutter, 'build', 'macos', '--release', '--no-pub',
                 *flutter_arguments()], env=env)
    release_dir = root / 'build' / 'macos' / 'Build' / 'Products' / 'Release'
    apps = list(release_dir.glob('*.app'))
    if not apps:
        raise SystemExit('未找到构建产物：' + str(release_dir))
    application = apps[0]
    # FFI 符号必须在可执行文件动态符号表里（DynamicLibrary.process 依赖）。
    macos_dir = application / 'Contents' / 'MacOS'
    executables = [item for item in macos_dir.iterdir() if item.is_file()]
    if not executables:
        raise SystemExit('未找到可执行文件：' + str(macos_dir))
    executable = executables[0]
    symbols = subprocess.check_output(['nm', '-gU', str(executable)], text=True)
    for symbol in ['_DuanjuRequest', '_DuanjuFree']:
        if symbol not in symbols:
            raise SystemExit('macOS 包缺少 FFI 入口：' + symbol)
    output = root / 'dist' / 'macos'
    output.mkdir(parents=True, exist_ok=True)
    version = re.search(r'^version:\s*(\S+)',
                        (root / 'pubspec.yaml').read_text(encoding='utf-8'),
                        re.MULTILINE).group(1)
    archive = output / f'{APP_SLUG}-{version}-macos.zip'
    if archive.exists():
        archive.unlink()
    subprocess.run(['ditto', '-c', '-k', '--sequesterRsrc', '--keepParent',
                    str(application), str(archive)], check=True)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    (output / 'SHA256SUMS.txt').write_text(
        f'{digest}  {archive.name}\n', encoding='ascii')
    print(archive)


if __name__ == '__main__':
    main()
