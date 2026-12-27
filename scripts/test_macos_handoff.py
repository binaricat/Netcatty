import runpy
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path


check = runpy.run_path(str(Path(__file__).with_name('check-macos-handoff.py')))['check_shipit']


class HandoffTests(unittest.TestCase):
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
            helper.write_bytes(b'Cannot establish the overwritten version after replacement.')
            with patch('subprocess.run') as run:
                check(app, ['arm64'], native=True)
                self.assertEqual([call.args[0][0] for call in run.call_args_list], ['lipo', 'codesign'])


if __name__ == '__main__':
    unittest.main()
