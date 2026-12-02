"""应用构建常量：红果鉴（单源）变体已删除，只有真果鉴（全源）一个变体。"""

import re
from pathlib import Path

APP_NAME = '真果鉴'
APP_SLUG = 'zhenguojian'


def pubspec_version():
    """读取 pubspec.yaml 的 version（如 0.2.96+2331），失败返回空串。"""
    try:
        text = (Path(__file__).resolve().parents[1] / 'pubspec.yaml').read_text(encoding='utf-8')
        match = re.search(r'^version:\s*(\S+)', text, re.MULTILINE)
        return match.group(1) if match else ''
    except OSError:
        return ''


def flutter_arguments():
    """传给 flutter build 的 dart-define：版本号注入（变体开关已删除）。"""
    arguments = []
    version = pubspec_version()
    if version:
        arguments.append('--dart-define=APP_VERSION=' + version)
    return arguments


def linker_flags():
    """Go 原生链接参数：仅裁剪符号，不再注入变体开关。"""
    return '-s -w'
