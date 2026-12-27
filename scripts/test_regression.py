import os
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

import regression


class RegressionTests(unittest.TestCase):
    def preview_results(self, diff):
        return [subprocess.CompletedProcess([], 0, value) for value in
                (b'a' * 40 + b'\n', b'b' * 40 + b'\n', diff)]

    def test_preview_only_reads_git(self):
        note = b'M\0crates/netcatty-notes-core/src/lib.rs\0'
        args = ['--preview-changes', 'base', 'head']
        for extra in (b'', note, b'D\0crates/netcatty-notes-core/src/old.rs\0',
                      b'M\0Cargo.toml\0', b'A\0unknown\0', b'M\0crates/netcatty-chat-ui/src/lib.rs\0',
                      b'D\0crates/netcatty-notes-core/src/a.rs\0A\0crates/netcatty-notes-core/src/b.rs\0'):
            with self.subTest(extra=extra), patch('builtins.print') as output:
                code, calls = self.invoke(args, self.preview_results(note + extra))
                self.assertEqual(code, 0)
                base, head, git = calls
                for call, rev in [(base, 'base'), (head, 'head')]:
                    self.assertEqual(call.args[0], ['git', 'rev-parse', '--verify', '--end-of-options',
                                                    rev + '^{commit}^{tree}'])
                self.assertEqual(git.args[0][-3:], ['a' * 40, 'b' * 40, '--'])
                self.assertEqual(git.args[0][:2], ['git', 'diff'])
                self.assertIn('--no-renames', git.args[0])
                lines = [call.args[0] for call in output.call_args_list]
                self.assertEqual(lines[0], 'Target tree: ' + 'b' * 40)
                self.assertEqual(sum('--only notes' in line for line in lines), 1)
                if extra.startswith(b'D'):
                    self.assertTrue(any('required: D' in line for line in lines))
                self.assertEqual(any('full default' in line for line in lines), extra not in (b'', note))
        for step in range(3):
            with patch('builtins.print') as output:
                results = self.preview_results(note)[:step] + [subprocess.CompletedProcess([], 128)]
                self.assertEqual(self.invoke(args, results)[0], 128)
                output.assert_not_called()
        for conflict in (['--list'], ['--only', 'notes'], ['filter']):
            self.assertEqual(self.invoke(args + conflict, []), (2, []))

    def invoke(self, args, results):
        with patch.object(sys, 'platform', 'win32'), patch.object(sys, 'argv', ['regression', *args]), \
                patch.object(sys, 'stdout'), patch.object(sys, 'stderr'), \
                patch.object(subprocess, 'run', side_effect=results) as run:
            try:
                code = regression.main()
            except SystemExit as error:
                code = error.code
            return code, run.call_args_list

    def test_quick_connect_parser_legacy_name(self):
        name = 'chrome::vault::tests::quick_connect_parser_matches_official_test_suite'
        code, calls = self.invoke([name], [subprocess.CompletedProcess([], 0, 'test result: ok. 1 passed;')])
        self.assertEqual(code, 0)
        self.assertEqual(len(calls), 1)
        self.assertIn('netcatty-quick-connect', calls[0].args[0])
        self.assertIn(name.removeprefix('chrome::vault::'), calls[0].args[0])
        self.assertEqual(self.invoke(['--only', 'vault', name], []), (2, []))

    def test_transport_is_explicit_and_excludes_plugins(self):
        names = ['sftp::sftp_tests::tests::filename_encoding_preserves_bytes_and_rejects_lossy_names',
                 'sftp::sftp_tests::tests::resume_checkpoint_rejects_endpoint_or_size_mismatch',
                 'ai::session_queue::tests::preserves_fifo_reservation_order_despite_out_of_order_prework']
        args = ['--only', 'transport']
        for mode, end in [([], '--test-threads=1'), (['--list'], '--list')]:
            for filters, expected in [([], names), (['sftp::'], names[:2])]:
                lines = [f'{n}: test' if mode else f'test {n} ... ok' for n in expected]
                if not mode:
                    lines.append(f'test result: ok. {len(expected)} passed;')
                for start in (0, 1):
                    output = '\n'.join(lines[start:])
                    code, calls = self.invoke(args + mode + filters, [subprocess.CompletedProcess([], 0, output)])
                    self.assertEqual(code, 2 if start else 0)
                    command, = calls
                    cmd = command.args[0]
                    self.assertEqual(cmd[cmd.index('-p'):], ['-p', 'netcatty-transport', '--lib', '--',
                                                             '--exact', *expected, end])
            self.assertEqual(self.invoke(args + mode + ['unknown'], []), (2, []))
        src = b'M\0crates/netcatty-transport/src/sftp.rs\0'
        plugin = b'M\0crates/netcatty-transport/src/plugin_host/store.rs\0'
        queue = b'M\0crates/netcatty-transport/src/ai_session_queue.rs\0'
        for diff in (src, queue, plugin, src + plugin, src + b'M\0app/src/main.rs\0',
                     src.replace(b'sftp.rs', b'ssh.rs'), src.replace(b'M', b'D')):
            with patch('builtins.print') as output:
                code, calls = self.invoke(['--preview-changes', 'base', 'head'],
                                          self.preview_results(diff))
                self.assertEqual(code, 0)
                self.assertEqual(len(calls), 3)
                lines = [call.args[0] for call in output.call_args_list]
                self.assertEqual(any('--only transport' in line for line in lines), src in diff or queue in diff)
                self.assertTrue(any('full default' in line for line in lines))

    def test_default_routes_upload_to_library_and_marquee_to_app(self):
        for mode in (['--list'], []):
            with self.subTest(mode=mode):
                output = 'example: test\n' if mode else 'test result: ok. 1 passed;'
                code, calls = self.invoke(mode, lambda *a, **kw: subprocess.CompletedProcess([], 0, output))
                self.assertEqual(code, 0)
                commands = [call.args[0] for call in calls]
                self.assertEqual(len(commands), 13)
                sync, = [cmd for cmd in commands if 'netcatty-sync-core' in cmd]
                self.assertEqual(sync[sync.index('--') + 1:], mode or ['--test-threads=1'])
                self.assertFalse(any('netcatty-transport' in cmd for cmd in commands))
                apps = [cmd for cmd in commands if 'scripts/dev-windows.py' in cmd]
                self.assertEqual(len(apps), 1)
                end = mode or ['--test-threads=1']
                self.assertEqual(apps[0][apps[0].index('--') + 1:], [
                    '--skip', 'runtime::terminal_runtime::upload::plan::tests::', *end])
                self.assertEqual(sum(cmd.count('netcatty-quick-connect') for cmd in commands), 1)
                self.assertEqual(sum(cmd.count('netcatty-upload-plan') for cmd in commands), 1)
                self.assertFalse(any('netcatty-forms' in cmd or 'rustc' in cmd for cmd in commands))
                ui, = [cmd for cmd in commands if 'netcatty-ui' in cmd]
                self.assertEqual(ui[ui.index('--') + 1:], ['protocol_visuals::', 'shell_icon::', *end])

    def test_library_filters_never_launch_the_desktop(self):
        for args, packages, query in [
            (['--only', 'forms', 'input::tests::'], ['netcatty-forms'], 'input::tests::'),
            (['--only', 'chat-ui', 'ai::'], ['netcatty-chat-ui'], 'ai::'),
            (['--only', 'ui', 'ai::'], ['netcatty-ui', 'netcatty-forms', 'netcatty-chat-ui'], 'ai::'),
            (['--only', 'ui', 'tool_artifacts'], ['netcatty-ui', 'netcatty-forms', 'netcatty-chat-ui'], 'tool_artifacts'),
            (['--only', 'ui', 'input::'], ['netcatty-ui', 'netcatty-forms'], 'input::'),
            (['chrome::shell_icon::'], ['netcatty-ui'], 'shell_icon::'),
            (['--only', 'ui', 'shell_icon::tests::wsl'], ['netcatty-ui'], 'shell_icon::tests::wsl'),
            (['--only', 'sync', 'history::'], ['netcatty-sync-core'], 'history::'),
            (['runtime::terminal_runtime::upload::plan::tests::'], ['netcatty-upload-plan'], 'tests::'),
        ]:
            with self.subTest(args=args):
                code, calls = self.invoke(['--list', *args], [subprocess.CompletedProcess([], 0, 'x: test\n')])
                self.assertEqual(code, 0)
                call, = calls
                cmd = call.args[0]
                self.assertEqual(cmd[0], 'cargo')
                self.assertIn('--lib', cmd)
                self.assertEqual([cmd[i + 1] for i, arg in enumerate(cmd) if arg == '-p'], packages)
                self.assertEqual(cmd[-3:], ['--', query, '--list'])

    def test_schedule_alias_excludes_history_only_for_legacy_filters(self):
        prefix = 'runtime::sync_runtime::schedule::'
        names = ['tests::concurrent_edits_restart_debounce_at_the_latest_stamp',
                 'history::tests::webdav_history_filters_device_labels']

        def listing(cmd, **kwargs):
            flags = cmd[cmd.index('--') + 1:-1]
            selected = names
            if '--skip' in flags:
                i = flags.index('--skip')
                selected = [n for n in selected if flags[i + 1] not in n]
                del flags[i:i + 2]
            matches = [n for n in selected if not flags or flags[0] in n]
            self.assertEqual(matches, expected)
            return subprocess.CompletedProcess(cmd, 0, ''.join(f'{n}: test\n' for n in matches))

        for args, expected in [([prefix], names[:1]), ([prefix + 'concurrent_edits'], names[:1]),
                               ([prefix + 'tests::webdav_history'], []),
                               (['--only', 'sync'], names), (['--only', 'sync', 'tests::'], names),
                               (['--only', 'sync', 'webdav_history'], names[1:])]:
            with self.subTest(args=args):
                code, calls = self.invoke(['--list', *args], listing)
                self.assertEqual(code, 0 if expected else 2)
                call, = calls
                self.assertIn('netcatty-sync-core', call.args[0])

    def test_empty_filters_and_zero_matches_are_errors(self):
        for args in (['--only', 'forms', ''], ['chrome::sftp::'], ['upload::plan::']):
            with self.subTest(args=args):
                self.assertEqual(self.invoke(args, []), (2, []))
        for mode, output in [(['--list'], '0 tests, 0 benchmarks'), ([], 'test result: ok. 0 passed;')]:
            code, _ = self.invoke([*mode, '--only', 'upload', 'missing'], [
                subprocess.CompletedProcess([], 0, output)])
            self.assertEqual(code, 2)

    def test_windows_uses_the_private_source_and_cleans_up(self):
        code, calls = self.invoke(['--offline', '--list', 'chrome::vault::marquee::rules::tests::toggle'], [
            subprocess.CompletedProcess([], 0), subprocess.CompletedProcess([], 0, 'tests::toggle: test\n')])
        self.assertEqual(code, 0)
        build, run = calls
        directory = Path(build.kwargs['cwd'])
        binary = directory / 'rules.exe'
        source = Path(__file__).resolve().parents[1] / 'app/src/chrome/vault/marquee/rules.rs'
        self.assertEqual(build.args[0], ['rustc', '+1.100.1', '--edition=2021', '--test', source, '-o', binary])
        self.assertEqual(run.args[0], [binary, 'tests::toggle', '--list'])
        self.assertEqual(Path(run.kwargs['cwd']), directory)
        self.assertFalse(directory.exists())

    def test_cleanup_error_preserves_test_exit_code(self):
        with patch.object(regression.tempfile, 'TemporaryDirectory') as temp:
            temp.return_value.__enter__.return_value = 'temporary test directory'
            temp.return_value.__exit__.side_effect = PermissionError('busy')
            code, _ = self.invoke(['--only', 'marquee'], [
                subprocess.CompletedProcess([], 0), subprocess.CompletedProcess([], 101, 'failed')])
            self.assertEqual(code, 101)

    def test_failures_and_empty_filters_do_not_pass(self):
        for build, run, expected in [(7, None, 7), (0, 101, 101), (0, 0, 2)]:
            with self.subTest(build=build, run=run):
                results = [subprocess.CompletedProcess([], build)]
                if not build:
                    results.append(subprocess.CompletedProcess([], run, 'test result: ok. 0 passed;'))
                code, calls = self.invoke(['--only', 'marquee', 'missing'], results)
                self.assertEqual(code, expected)
                self.assertEqual(len(calls), len(results))
                self.assertFalse(Path(calls[0].kwargs['cwd']).exists())
        self.assertEqual(self.invoke(['--only', 'vault', 'marquee::rules::'], []), (2, []))


@unittest.skipUnless(os.environ.get('NETCATTY_CHECK_LISTS') == '1', 'requires cached Rust dependencies')
class InventoryTests(unittest.TestCase):
    def test_default_matches_individual_lists_on_this_platform(self):
        root = Path(__file__).resolve().parents[1]

        def names(script, *args):
            output = subprocess.check_output([sys.executable, 'scripts/' + script, *args, '--list'],
                                             cwd=root, text=True)
            return [line.removesuffix(': test') for line in output.splitlines() if line.endswith(': test')]

        def library(suite):
            return names('regression.py', '--offline', '--only', suite)

        launcher = {'linux': 'dev-linux.py', 'darwin': 'dev-macos.py', 'win32': 'dev-windows.py'}
        app = names(launcher[sys.platform], 'test', '--offline', '--')
        upload = 'runtime::terminal_runtime::upload::plan::'
        marquee = 'chrome::vault::marquee::rules::'
        for prefix, suite in [(upload, 'upload'), (marquee, 'marquee')]:
            standalone = library(suite)
            self.assertEqual(len(standalone), len(set(standalone)))
            self.assertCountEqual([n.removeprefix(prefix) for n in app if n.startswith(prefix)], standalone)

        ui = library('ui')
        icons = [n for n in ui if n.startswith(('protocol_visuals::', 'shell_icon::'))]
        self.assertEqual(len(icons), 3)
        forms = library('forms')
        inputs = names('regression.py', '--offline', '--only', 'ui', 'input::')
        self.assertCountEqual([n for n in ui if 'input::' in n], inputs)
        self.assertTrue(set(forms) < set(inputs))
        expected = [n.removeprefix(upload) for n in app] + icons
        for suite in ('sftp', 'notes', 'editor', 'vault', 'settings', 'rdp', 'sync', 'catty', 'catty-read'):
            expected.extend(library(suite))
        actual = names('regression.py', '--offline')
        self.assertCountEqual(actual, expected)
        self.assertTrue(set(forms).isdisjoint(actual))


if __name__ == '__main__':
    unittest.main()
