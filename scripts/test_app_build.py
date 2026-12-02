import base64
import plistlib
import tempfile
import unittest
from pathlib import Path

from app_build import APP_NAME, APP_SLUG, flutter_arguments, linker_flags
from configure_ios_branding import configure


def dart_defines(*values):
    return ','.join(base64.b64encode(value.encode()).decode() for value in values)


class AppBuildTests(unittest.TestCase):
    def test_single_edition_constants(self):
        # 红果鉴（单源）变体已删除：应用固定为真果鉴（全源）。
        self.assertEqual(APP_NAME, '真果鉴')
        self.assertEqual(APP_SLUG, 'zhenguojian')
        self.assertEqual(linker_flags(), '-s -w')

    def test_flutter_arguments_only_inject_version(self):
        # 变体开关已删除：dart-define 只保留版本号注入（pubspec 有版本号时）。
        arguments = flutter_arguments()
        for item in arguments:
            self.assertTrue(item.startswith('--dart-define=APP_VERSION='), item)

    def test_ios_branding_fixed_to_single_edition(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / 'Info.plist'
            original = {'CFBundleIdentifier': 'com.duanju.duanjuApp', 'CFBundleVersion': '9'}
            path.write_bytes(plistlib.dumps(original))
            configure(path)
            actual = plistlib.loads(path.read_bytes())
            self.assertEqual(actual['CFBundleDisplayName'], '真果鉴')
            self.assertEqual(actual['CFBundleName'], 'zhenguojian')
            for key, value in original.items():
                self.assertEqual(actual[key], value)


if __name__ == '__main__':
    unittest.main()
