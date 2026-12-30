import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import unix_cargo


class DevStripTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def check(self, args, expected=False, platform='darwin', **env):
        with patch.dict(os.environ, dict(CARGO_HOME=str(self.root), **env), clear=True), \
                patch.object(sys, 'platform', platform), patch.object(sys, 'argv', ['dev', *args]), \
                patch.object(os, 'chdir'), patch.object(Path, 'cwd', return_value=self.root), \
                patch.object(unix_cargo, 'cargo_lock'), patch.object(unix_cargo, 'subprocess') as proc:
            proc.run.return_value.returncode = 1  # Stop before execv.
            unix_cargo.main()
            command = proc.method_calls[0].args[0]
            self.assertEqual([arg for arg in command if '.strip=' in arg],
                             ['profile.dev.package.netcatty-gpui.strip="none"'] if expected else [])

    def test_local_dev_only(self):
        self.check(['build'], True)
        self.check(['run', '--', '--release'], True)  # Application argument.
        self.check(['test', '--no-run'])
        self.check(['build'], platform='linux')
        self.check(['--no-incremental', 'run'])
        self.check(['build'], CARGO_INCREMENTAL='0')
        self.check(['build'], CI='true')
        self.check(['run'], CI='')

    def test_non_dev_commands_are_rejected(self):
        for args in (['build', '--release'], ['run', '--profile', 'custom'], ['package']):
            with self.subTest(args=args), patch.object(sys, 'argv', ['dev', *args]), \
                    patch.object(sys, 'stderr'), patch.object(unix_cargo, 'subprocess') as proc:
                with self.assertRaises(SystemExit) as error:
                    unix_cargo.main()
                self.assertEqual(error.exception.code, 2)
                self.assertFalse(proc.method_calls)

    def test_user_settings_win(self):
        self.check(['build'], CARGO_PROFILE_DEV_STRIP='symbols')
        (self.root / 'config.toml').write_text('[profile.dev.package.netcatty-gpui]\nstrip = true\n')
        self.check(['run'])


if __name__ == '__main__':
    unittest.main()
