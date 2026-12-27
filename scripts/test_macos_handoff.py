import runpy
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path


mod = runpy.run_path(str(Path(__file__).with_name('check-macos-handoff.py')))
check = mod['check_shipit']
is_native = mod['is_native']


class HandoffTests(unittest.TestCase):
    def test_same_executable_name_requires_signed_runtime_marker(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / 'Netcatty.app'
            resources = app / 'Contents/Resources'
            resources.mkdir(parents=True)
            info = {'CFBundleExecutable': 'Netcatty'}
            with self.assertRaisesRegex(ValueError, 'runtime identity'):
                is_native(app, info)
            (resources / 'app.asar').write_bytes(b'old Electron')
            self.assertFalse(is_native(app, info))
            info['NetcattyNativeRuntime'] = 'gpui'
            with self.assertRaisesRegex(ValueError, 'Electron runtime'):
                is_native(app, info)
            (resources / 'app.asar').unlink()
            self.assertTrue(is_native(app, info))
            info['CFBundleExecutable'] = 'netcatty-gpui'
            with self.assertRaisesRegex(ValueError, 'Squirrel-compatible executable'):
                is_native(app, info)
            info['CFBundleExecutable'] = 'Netcatty'
            (resources / 'app.asar').symlink_to('missing')
            with self.assertRaisesRegex(ValueError, 'Electron runtime'):
                is_native(app, info)

    def test_missing_or_incompatible_launch_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / 'Netcatty.app'
            framework = app / 'Contents/Frameworks/Squirrel.framework'
            helper = framework / 'Versions/A/Resources/ShipIt'
            helper.parent.mkdir(parents=True)
            with self.assertRaisesRegex(ValueError, 'missing executable'):
                check(app, ['arm64'])
            helper.write_bytes(b'not a launcher')
            helper.chmod(0o700)
            with self.assertRaisesRegex(ValueError, 'aliases'):
                check(app, ['arm64'])
            (framework / 'Versions/Current').symlink_to('A')
            (framework / 'Resources').symlink_to('Versions/Current/Resources')
            with self.assertRaisesRegex(ValueError, 'launch marker'):
                check(app, ['arm64'])
            helper.write_bytes(b'___launch___')
            with self.assertRaisesRegex(ValueError, 'launch marker'):
                check(app, ['arm64'], native=True)
            helper.write_bytes(b'No signed compatibility rescue ZIP; keep both profiles')
            with patch('subprocess.run') as run:
                check(app, ['arm64'], native=True)
                self.assertEqual([call.args[0][0] for call in run.call_args_list], ['lipo', 'codesign'])


if __name__ == '__main__':
    unittest.main()
