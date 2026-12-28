import importlib.util
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location('stage', Path(__file__).with_name('stage-native-app.py'))
stage = importlib.util.module_from_spec(spec)
spec.loader.exec_module(stage)
notice = Path('app/assets/fonts/JetBrainsMono-OFL.txt')


class LocalSigningTests(unittest.TestCase):
    def test_uses_development_identity_and_verifies_result(self):
        app = Path('Preview.app')
        dev = 'A' * 40
        identities = f'1) {"B" * 40} "Developer ID Application: Example"\n2) {dev} "Apple Development: Local"'
        with patch.object(subprocess, 'check_output', return_value=identities), patch.object(subprocess, 'run') as run:
            stage.sign_local_preview(app)
        sign, verify = run.call_args_list
        self.assertEqual(sign.args[0], ['/usr/bin/codesign', '--force', '--sign', dev, '--timestamp=none', app])
        self.assertEqual(verify.args[0], ['/usr/bin/codesign', '--verify', '--deep', '--strict', app])
        self.assertTrue(sign.kwargs['check'] and verify.kwargs['check'])

    def test_refuses_missing_or_ambiguous_development_identity(self):
        for count in (0, 2):
            identities = '\n'.join(f'{i}) {i:040x} "Apple Development: User {i}"' for i in range(1, count + 1))
            with self.subTest(count=count), patch.object(subprocess, 'check_output', return_value=identities), \
                    patch.object(subprocess, 'run') as run, self.assertRaises(SystemExit):
                stage.sign_local_preview(Path('Preview.app'))
            run.assert_not_called()

    def test_rejects_ci_and_non_mac_before_keychain_access(self):
        for mac, env in [(True, {'CI': '1'}), (True, {'GITHUB_ACTIONS': 'true'}), (False, {})]:
            with self.subTest(mac=mac, env=env), patch.object(stage, 'MAC', mac), \
                    patch.dict(stage.os.environ, env, clear=True), patch.object(sys, 'stderr') as stderr, \
                    patch.object(sys, 'argv', ['stage', '--output', 'Preview.app', '--sign-local']), \
                    patch.object(subprocess, 'check_output') as lookup, self.assertRaises(SystemExit):
                stage.main()
            self.assertIn('only supported for local macOS previews', str(stderr.write.call_args_list))
            lookup.assert_not_called()


class HelperArchitectureTests(unittest.TestCase):
    def test_single_architecture_keeps_only_its_slice_in_the_copy(self):
        for arch in ('x86_64', 'arm64'):
            with self.subTest(arch=arch), patch.object(subprocess, 'check_output',
                    return_value='x86_64 arm64'), patch.object(subprocess, 'run') as run:
                stage.match_helper_archs(Path('source/et'), Path('copy/et'), {arch})
                run.assert_called_once_with(['/usr/bin/lipo', Path('source/et'), '-thin',
                                             arch, '-output', Path('copy/et')], check=True)

    def test_already_matching_and_universal_builds_are_preserved(self):
        for archs in ('x86_64 arm64', 'arm64'):
            with patch.object(subprocess, 'check_output', return_value=archs), \
                    patch.object(subprocess, 'run') as run:
                stage.match_helper_archs(Path('source/et'), Path('copy/et'), set(archs.split()))
                run.assert_not_called()

    def test_missing_architecture_fails_packaging(self):
        with patch.object(subprocess, 'check_output', return_value='arm64'), self.assertRaises(SystemExit):
            stage.match_helper_archs(Path('source/et'), Path('copy/et'), {'x86_64'})


class FontLicenseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.binary = self.root / 'fixture'
        self.binary.write_bytes(b'--check-bundled-assets')
        self.output = self.root / 'Netcatty.app'
        self.source = self.root / notice
        self.source.parent.mkdir(parents=True)

    def stage_app(self, platform, result=b'Verified 2144 embedded interface assets\n', extra_args=(), version='1.0.0'):
        mac = platform == 'darwin'
        win = platform == 'win32'
        suffix = '.exe' if win else ''
        target = platform + '-x64'
        for family, name in [('mosh', 'mosh-client'), ('et', 'et')]:
            helper = self.root / 'resources' / family / ('darwin-universal' if mac else target) / (name + suffix)
            helper.parent.mkdir(parents=True)
            helper.touch()
        (self.root / 'resources/media' / target).mkdir(parents=True)
        if mac:
            (self.root / 'Cargo.toml').write_text(f'[workspace.package]\nversion="{version}"')
            (self.root / 'app/assets/brand').mkdir()
            (self.root / 'app/assets/brand/Netcatty.icns').touch()
            tls = self.root / 'opt/openssl@3'
            (tls / 'lib').mkdir(parents=True)
            (tls / 'LICENSE.txt').write_text('OpenSSL notice')
            for name in ['libssl', 'libcrypto']:
                (tls / 'lib' / (name + '.3.dylib')).touch()

        def tool_output(cmd, **kwargs):
            if cmd[0] == 'brew':
                return str(self.root)
            if cmd[0].endswith('otool'):
                if Path(cmd[-1]).name == 'libssl.dylib':
                    return '\t@loader_path/libcrypto.3.dylib (compatibility version 3.0.0)'
                return '\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)'
            return 'x86_64 arm64'

        with patch.multiple(stage, ROOT=self.root, MAC=mac, WINDOWS=win, OS=platform,
                            ARCH='x64', SUFFIX=suffix, EXE='netcatty-gpui' + suffix), \
                patch.object(sys, 'argv', ['stage', '--binary', str(self.binary), '--output', str(self.output), *extra_args]), \
                patch.object(subprocess, 'check_output', side_effect=tool_output), \
                patch.object(subprocess, 'run', return_value=subprocess.CompletedProcess([], 0, result)) as run:
            stage.main()
            return run.call_args_list

    def test_local_preview_strips_only_the_staged_copy(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        with patch.dict(stage.os.environ, {'CI': '', 'GITHUB_ACTIONS': ''}), patch.object(stage, 'sign_local_preview'):
            calls = self.stage_app('darwin', extra_args=['--sign-local'])
        target, = [call.args[0][1] for call in calls if call.args[0][0] == '/usr/bin/strip']
        self.assertNotEqual(target, self.binary)
        self.assertEqual(target.relative_to(target.parents[3]), Path('Netcatty.app/Contents/MacOS/Netcatty'))

    def test_local_preview_can_keep_debug_symbols(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        with patch.dict(stage.os.environ, {'CI': '', 'GITHUB_ACTIONS': ''}), patch.object(stage, 'sign_local_preview'):
            calls = self.stage_app('darwin', extra_args=['--sign-local', '--keep-symbols'])
        self.assertFalse(any(call.args[0][0] == '/usr/bin/strip' for call in calls))

    def test_optimized_check_does_not_require_contiguous_argument_bytes(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        self.binary.write_bytes(b'embedded interface assets')
        self.stage_app('darwin')
        self.assertTrue(self.output.is_dir())

    def test_missing_or_empty_verification_does_not_publish(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        for platform, result in [('darwin', b''), ('linux', b'Verified 0 embedded interface assets')]:
            with self.subTest(platform=platform), patch.object(sys, 'stderr'), self.assertRaises(SystemExit):
                self.stage_app(platform, result)
            self.assertFalse(self.output.exists())

    def test_staged_license(self):
        original = (stage.ROOT / notice).read_bytes()
        self.source.write_bytes(original)
        for platform in ('win32', 'linux', 'darwin'):
            with self.subTest(platform=platform):
                self.output = self.root / (platform + '.app')
                self.stage_app(platform)
                resources = 'Contents/Resources' if platform == 'darwin' else 'resources'
                self.assertEqual((self.output / resources / 'licenses/JetBrainsMono/OFL.txt').read_bytes(), original)

    def test_windows_portable_marker_is_adjacent_to_executable_without_forcing_portable_mode(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        self.stage_app('win32')
        self.assertTrue((self.output / 'netcatty-gpui.exe').is_file())
        self.assertTrue((self.output / 'resources' / 'netcatty-package').is_file())
        self.assertFalse((self.output / 'data').exists())

    def test_mac_stages_legacy_rdp_runtime_and_license(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        calls = self.stage_app('darwin')
        contents = self.output / 'Contents'
        for name in ('libssl', 'libcrypto'):
            self.assertTrue((contents / 'Frameworks' / (name + '.dylib')).is_file())
        self.assertEqual((contents / 'Resources/licenses/OpenSSL/LICENSE.txt').read_text(), 'OpenSSL notice')
        change, = [c.args[0] for c in calls if '-change' in c.args[0]]
        self.assertEqual(change[change.index('-change') + 2], '@loader_path/libcrypto.dylib')
        probe, = [c for c in calls if '--check-bundled-assets' in c.args[0]]
        self.assertEqual(probe.kwargs['env']['PATH'], '')

    def test_mac_candidate_version(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        self.stage_app('darwin', version='2.0.1-rc.10')
        info = plistlib.loads((self.output / 'Contents/Info.plist').read_bytes())
        self.assertEqual(info['CFBundleShortVersionString'], '2.0.1')
        self.assertEqual(info['CFBundleVersion'], '2.0.1fc10')
        self.assertEqual(info['NetcattyVersion'], '2.0.1-rc.10')

    def test_mac_protocol_schemes(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes())
        self.stage_app('darwin')
        with (self.output / 'Contents/Info.plist').open('rb') as stream:
            info = plistlib.load(stream)
        self.assertEqual(info['CFBundleIdentifier'], 'com.netcatty.app')
        self.assertEqual(info['CFBundleName'], 'Netcatty')
        self.assertEqual(info['CFBundleExecutable'], 'Netcatty')
        self.assertEqual(info['NetcattyNativeRuntime'], 'gpui')
        self.assertTrue((self.output / 'Contents/MacOS/Netcatty').is_file())
        self.assertFalse((self.output / 'Contents/MacOS/netcatty-gpui').exists())
        self.assertEqual(info['CFBundleShortVersionString'], '1.0.0')
        declarations = info['CFBundleURLTypes']
        self.assertEqual([entry['CFBundleURLSchemes'] for entry in declarations],
                         [['ssh'], ['telnet'], ['jms']])
        self.assertTrue(all(entry['CFBundleTypeRole'] == 'Viewer' for entry in declarations))

    def test_missing_license(self):
        with self.assertRaises(FileNotFoundError) as failure:
            self.stage_app('win32')
        self.assertEqual(Path(failure.exception.filename), self.source)
        self.assertFalse(self.output.exists())

    def test_truncated_license(self):
        self.source.write_bytes((stage.ROOT / notice).read_bytes()[:-1])
        with patch.object(sys, 'stderr'), self.assertRaises(SystemExit) as failure:
            self.stage_app('linux')
        self.assertEqual(failure.exception.code, 2)
        self.assertFalse(self.output.exists())


if __name__ == '__main__':
    unittest.main()
