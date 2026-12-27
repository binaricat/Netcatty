import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('package_dmg', Path(__file__).with_name('package-macos-dmg.py'))
dmg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dmg)


class PackageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.app = self.root / 'Netcatty Preview.app'
        self.binary = self.app / 'Contents/MacOS/netcatty-gpui'
        self.binary.parent.mkdir(parents=True)
        self.binary.write_bytes(b'original')
        self.output = self.root / 'Netcatty Preview.dmg'

    def test_failed_verification_does_not_publish(self):
        def run(command, check):
            self.assertTrue(check)
            if command[1] == 'create':
                self.assertIn('ULMO', command)
                command[-1].write_bytes(b'unverified')
            if command[1] == 'verify':
                raise subprocess.CalledProcessError(1, command)

        with patch.object(subprocess, 'run', side_effect=run), self.assertRaises(subprocess.CalledProcessError):
            dmg.package(self.app, self.output)
        self.assertFalse(self.output.exists())
        self.assertEqual(self.binary.read_bytes(), b'original')

    def test_existing_image_is_untouched(self):
        self.output.write_bytes(b'existing')
        with patch.object(subprocess, 'run') as run, self.assertRaises(ValueError):
            dmg.package(self.app, self.output)
        run.assert_not_called()
        self.assertEqual(self.output.read_bytes(), b'existing')


if __name__ == '__main__':
    unittest.main()
