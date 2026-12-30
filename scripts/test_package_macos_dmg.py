import importlib.util
from pathlib import Path
import subprocess
import plistlib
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
        self.binary = self.app / 'Contents/MacOS/Netcatty'
        self.binary.parent.mkdir(parents=True)
        self.binary.write_bytes(b'original')
        (self.app / 'Contents/Info.plist').write_bytes(plistlib.dumps(dict(CFBundleExecutable='Netcatty', NetcattyNativeRuntime='gpui')))
        self.output = self.root / 'Netcatty Preview.dmg'

    def test_failed_verification_does_not_publish(self):
        def run(command, check, **kwargs):
            self.assertTrue(check)
            if command[1] == 'create':
                self.assertIn('ULFO', command)
                command[-1].write_bytes(b'unverified')
            if command[1] == 'verify':
                raise subprocess.CalledProcessError(1, command)

        with patch.object(subprocess, 'run', side_effect=run), self.assertRaises(subprocess.CalledProcessError):
            dmg.package(self.app, self.output)
        self.assertFalse(self.output.exists())
        self.assertEqual(self.binary.read_bytes(), b'original')

    def test_resource_busy_retries_with_distinct_unpublished_image(self):
        created = []
        def run(command, check, **kwargs):
            self.assertTrue(check)
            if command[1] == 'create':
                image = command[-1]
                created.append(image)
                if len(created) == 1:
                    image.write_bytes(b'partial image')
                    raise subprocess.CalledProcessError(1, command, stderr='hdiutil: create failed - Resource busy')
                image.write_bytes(b'verified image')
            if command[1] == 'verify':
                self.assertEqual(command[-1], created[-1])
        with patch.object(subprocess, 'run', side_effect=run), patch.object(dmg.time, 'sleep'):
            dmg.package(self.app, self.output)
        self.assertEqual(len(set(created)), 2)
        self.assertEqual(self.output.read_bytes(), b'verified image')

    def test_dmg_other_error_does_not_retry_or_publish(self):
        created = []
        def run(command, check, **kwargs):
            if command[1] == 'create':
                created.append(command[-1])
                raise subprocess.CalledProcessError(1, command, stderr='other failure')
        with patch.object(subprocess, 'run', side_effect=run), patch.object(dmg.time, 'sleep'), self.assertRaises(subprocess.CalledProcessError):
            dmg.package(self.app, self.output)
        self.assertEqual(len(created), 1)
        self.assertFalse(self.output.exists())

    def test_old_same_name_and_electron_payload_are_not_native_package(self):
        info = self.app / 'Contents/Info.plist'
        info.write_bytes(plistlib.dumps(dict(CFBundleExecutable='Netcatty')))
        with patch.object(subprocess, 'run') as run, self.assertRaises(ValueError):
            dmg.package(self.app, self.output)
        run.assert_not_called()
        info.write_bytes(plistlib.dumps(dict(CFBundleExecutable='Netcatty', NetcattyNativeRuntime='gpui')))
        asar = self.app / 'Contents/Resources/app.asar'
        asar.parent.mkdir(parents=True)
        asar.write_bytes(b'legacy')
        with patch.object(subprocess, 'run') as run, self.assertRaises(ValueError):
            dmg.package(self.app, self.output)
        run.assert_not_called()

    def test_existing_image_is_untouched(self):
        self.output.write_bytes(b'existing')
        with patch.object(subprocess, 'run') as run, self.assertRaises(ValueError):
            dmg.package(self.app, self.output)
        run.assert_not_called()
        self.assertEqual(self.output.read_bytes(), b'existing')


if __name__ == '__main__':
    unittest.main()
