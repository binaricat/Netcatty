import base64
import gzip
import hashlib
import json
import os
import plistlib
import runpy
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch


p = runpy.run_path(str(Path(__file__).with_name('preflight-macos-upgrade.py')))


class UpgradeMedia(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_media_binding(self):
        path = self.root / 'Netcatty-2.0.0-migration-mac-arm64.zip'
        path.write_bytes(b'abc')
        digest = base64.b64encode(hashlib.sha512(b'abc').digest()).decode()
        check = base64.b64encode(hashlib.blake2b(b'abc', digest_size=18).digest()).decode()
        entry = dict(name='file', offset=0, sizes=[3], checksums=[check])
        with gzip.open(str(path) + '.blockmap', 'wb') as out:
            out.write(json.dumps(dict(version='2', files=[entry])).encode())
        yml = self.root / 'latest-mac.yml'
        text = (f'version: 2.0.0\nfiles:\n  - url: {path.name}\n    sha512: {digest}\n    size: 3\n'
                f"path: {path.name}\nsha512: {digest}\nreleaseDate: '2026-12-23T00:00:00Z'\n")
        row = text.split('files:\n')[1].split('path: ')[0]
        full = text.replace(row, row.replace('arm64', 'x64') + row).replace(
            'path: ' + path.name, 'path: ' + path.name.replace('arm64', 'x64'))
        yml.write_text(full)
        expected = p['manifest'](self.root)[1][path.name]
        p['media'](path, expected)
        for bad in [text, text.replace('arm64', 'x64'),
                    full.replace('-migration-', '-')]:
            yml.write_text(bad)
            with self.assertRaises(ValueError):
                p['manifest'](self.root)
        yml.write_text(full)
        with self.assertRaisesRegex(ValueError, 'missing release ZIP: .*x64.zip'):
            p['check'](self.root, 'arm64', self.root, previous=True)
        for wrong in [(4, digest), (3, 'bad')]:
            with self.assertRaisesRegex(ValueError, 'manifest mismatch'):
                p['media'](path, wrong)
        for bad in [b'abd', b'abcd', b'ab']:
            path.write_bytes(bad)
            with self.assertRaises(ValueError):
                p['media'](path, expected)
        for bad in [full.replace(row, row + row.replace(path.name, 'Netcatty-GPUI-2.0.0-macos-arm64.zip')),
                    full.replace('url: ', 'url: ../'), full.replace('.zip', '.dmg'),
                    full.replace('path: ', 'path: other-'), full + 'version: 1.2.3\n']:
            yml.write_text(bad)
            with self.assertRaises(ValueError):
                p['manifest'](self.root)

    def test_wrong_archive_root(self):
        path = self.root / 'rollback.zip'
        for name in ['extra', 'Netcatty.app/../file', 'wrapper/Netcatty.app/file']:
            with zipfile.ZipFile(path, 'w') as archive:
                archive.writestr('Netcatty.app/' + p['HELPER'], b'fixture')
                archive.writestr(name, b'bad')
            with self.assertRaisesRegex(ValueError, 'layout'):
                p['unpack'](path, self.root / 'out')

    def test_source_evidence(self):
        select = p['select_source']
        source = self.root / 'Netcatty.app'
        reference = self.root / 'verified' / source.name
        with self.assertRaisesRegex(ValueError, 'missing source'):
            select(self.root, None, self.root)
        source.mkdir()
        reference.mkdir(parents=True)
        (source / 'payload').write_bytes(b'other signed build')
        (reference / 'payload').write_bytes(b'official')
        with patch.dict(select.__globals__, inspect=lambda *_: ((1, 2, 3), {'arm64'}),
                        manifest=lambda *a, **kw: ('1.2.3', {}),
                        check=lambda *_: (self.root / 'old.zip', reference)):
            with self.assertRaisesRegex(ValueError, 'wrong CPU'):
                select(self.root, source, self.root, 'x64')
            with self.assertRaisesRegex(ValueError, 'differs'):
                select(self.root, source, self.root)
            with patch.dict(select.__globals__, manifest=lambda *a, **kw: ('1.2.4', {})):
                with self.assertRaisesRegex(ValueError, 'wrong reference version'):
                    select(self.root, source, self.root)
            with patch.dict(select.__globals__, inspect=lambda *_: ((1, 2, 5), {'arm64'})):
                with self.assertRaisesRegex(ValueError, 'unknown source'):
                    select(self.root, source, self.root)

    @unittest.skipUnless(sys.platform == 'darwin' and os.getenv('NETCATTY_MEDIA_CATALOG'),
                         'requires isolated official Mac media')
    def test_official_selection(self):
        catalog = Path(os.environ['NETCATTY_MEDIA_CATALOG'])
        archives = [catalog / v / f'Netcatty-{v}-mac-{cpu}.zip'
                    for v in ('1.2.3', '1.2.4') for cpu in ('arm64', 'x64')]
        for archive in archives:
            with self.subTest(archive=archive.name), tempfile.TemporaryDirectory() as tmp:
                source = p['unpack'](archive, Path(tmp) / 'source')
                selected, cpu = p['select_source'](catalog, source, Path(tmp) / 'verified')
                self.assertEqual(selected[0], archive)
                self.assertTrue(archive.name.endswith(f'-{cpu}.zip'))
                for other in archives:
                    if other != archive:
                        with self.assertRaisesRegex(ValueError, 'rollback differs'):
                            p['compare_backup'](other, selected[0])

    def test_candidate(self):
        app = self.root / 'Netcatty.app'
        main = app / 'Contents/MacOS/Netcatty'
        helper = app / p['HELPER']
        for path in (main, helper):
            path.parent.mkdir(parents=True)
            path.write_bytes(b'___launch___')
            path.chmod(0o755)
        info = app / 'Contents/Info.plist'
        info.write_bytes(plistlib.dumps(dict(CFBundleExecutable=main.name, NetcattyNativeRuntime="gpui")))
        old = self.root / 'old.zip'
        old.write_bytes(b'reference')
        backup = app / 'Contents/Resources/rollback.zip'
        backup.parent.mkdir()
        backup.write_bytes(old.read_bytes())
        bundle = p['bundle']
        if sys.platform == 'darwin':
            with self.assertRaises(subprocess.CalledProcessError):
                bundle(app, '2.0.0', 'arm64', old)
        # Only the structural cases substitute OS trust decisions.
        with patch.dict(bundle.__globals__, inspect=lambda *_: ((2, 0, 0), {'arm64'})), patch('subprocess.run'):
            bundle(app, '2.0.0', 'arm64', old)
            for version, cpu in [('2.0.1', 'arm64'), ('2.0.0', 'x86_64')]:
                with self.assertRaisesRegex(ValueError, 'version or architecture'):
                    bundle(app, version, cpu, old)
            for path in (helper, main):
                path.chmod(0o644)
                with self.assertRaisesRegex(ValueError, 'unsafe executable'):
                    bundle(app, '2.0.0', 'arm64', old)
                path.chmod(0o755)
            backup.write_bytes(b'wrong')
            with self.assertRaisesRegex(ValueError, 'rollback differs'):
                bundle(app, '2.0.0', 'arm64', old)
            with self.assertRaisesRegex(ValueError, 'unexpected native rollback'):
                bundle(app, '2.0.0', 'arm64', native=True)
            backup.unlink()
            bundle(app, '2.0.0', 'arm64', native=True)
            with self.assertRaisesRegex(ValueError, 'missing rollback'):
                bundle(app, '2.0.0', 'arm64', old)


if __name__ == '__main__':
    unittest.main()
