"""Run the GPUI app and extracted regression suites, or one fast library."""
import argparse
from contextlib import nullcontext
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def run_marquee(root, flags):
    result = None
    try:
        with tempfile.TemporaryDirectory(prefix='netcatty-marquee-') as temp:
            directory = Path(temp).resolve()
            binary = directory / ('rules.exe' if sys.platform == 'win32' else 'rules')
            source = root / 'app/src/chrome/vault/marquee/rules.rs'
            result = subprocess.run(['rustc', '+1.100.1', '--edition=2021', '--test', source, '-o', binary],
                                    cwd=directory)
            if not result.returncode:
                result = subprocess.run([binary, *flags], cwd=directory, stdout=subprocess.PIPE,
                                        text=True, errors='replace')
    except OSError as error:
        if result is None or not result.returncode:
            raise
        print(f'Could not clean up {directory}: {error}', file=sys.stderr)
    return result


TRANSPORT_TESTS = (
    'sftp::sftp_tests::tests::filename_encoding_preserves_bytes_and_rejects_lossy_names',
    'sftp::sftp_tests::tests::resume_checkpoint_rejects_endpoint_or_size_mismatch',
    'ai::session_queue::tests::preserves_fifo_reservation_order_despite_out_of_order_prework',
)


def preview_changes(root, revisions, suites):
    # Pin both inputs so a moving branch cannot change the diff after identification.
    trees = []
    for revision in revisions:
        resolved = subprocess.run(['git', 'rev-parse', '--verify', '--end-of-options',
                                   revision + '^{commit}^{tree}'], cwd=root, stdout=subprocess.PIPE)
        if resolved.returncode:
            return resolved.returncode
        trees.append(resolved.stdout.decode('ascii').strip())
    # With rename detection off Git emits both the deletion and the addition.
    result = subprocess.run(['git', 'diff', '--name-status', '-z', '--no-renames',
                             '--no-ext-diff', '--end-of-options', *trees, '--'],
                            cwd=root, stdout=subprocess.PIPE)
    if result.returncode:
        return result.returncode
    packages = {args[1]: name for name, args in suites.items() if name != 'app'}
    suggested = set()
    fallback = []
    fields = iter(result.stdout.decode(errors='replace').split('\0')[:-1])
    for status in fields:
        path = next(fields)
        parts = path.split('/')
        suite = None
        if len(parts) >= 4 and parts[0] == 'crates' and parts[2] == 'src' and path.endswith('.rs'):
            suite = packages.get(parts[1])
            if suite == 'transport' and (status not in ('A', 'M') or path not in (
                    'crates/netcatty-transport/src/sftp.rs',
                    'crates/netcatty-transport/src/ai_session_queue.rs')):
                suite = None
        if suite:
            suggested.add(suite)
        if not suite or suite == 'transport' or status not in ('A', 'M'):
            fallback.append((status, path))
    print(f'Target tree: {trees[1]}')
    print('Preview only (committed changes). Independent checks first:')
    for suite in sorted(suggested):
        print(f'python scripts/regression.py --offline --only {suite}')
    for status, path in fallback:
        print(f'Full regression required: {status} {path!r}')
    if len(suggested) > 1:
        print('Multiple suites changed.')
    if fallback or len(suggested) != 1:
        print('Keep the full default regression including the app: python scripts/regression.py --offline')
    print('Library checks do not verify app callers. Build and test affected app flows separately.')
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--preview-changes', nargs=2, metavar=('BASE', 'HEAD'),
                        help='suggest checks between two commits; never build or run tests')
    parser.add_argument('--list', action='store_true', help='list selected tests without running them')
    parser.add_argument('--offline', action='store_true')
    parser.add_argument('-j', '--jobs', type=int)
    parser.add_argument('--no-incremental', action='store_true', help='use the repository dev profile')
    parser.add_argument('--only', choices=['sftp', 'upload', 'notes', 'editor', 'vault', 'quick-connect', 'marquee', 'settings', 'rdp', 'sync', 'catty', 'catty-read', 'ui', 'forms', 'chat-ui', 'transport', 'domain'], help='skip the desktop build; transport excludes plugin tests')
    parser.add_argument('filter', nargs='?', help='library test substring or old app module path')
    args = parser.parse_args()

    if args.preview_changes and (args.only or args.filter is not None or args.list):
        parser.error('--preview-changes cannot be combined with --only, --list or a filter')
    needle = args.filter or ''
    if needle == 'chrome::vault::tests::quick_connect_parser_matches_official_test_suite':
        if args.only not in (None, 'quick-connect'):
            parser.error('Filter and --only select different packages')
        args.only = 'quick-connect'
        needle = needle.removeprefix('chrome::vault::')
    if needle.startswith('shell::ai_context::notes::'):
        if args.only not in (None, 'catty-read'):
            parser.error('Filter and --only select different packages')
        args.only = 'catty-read'
        needle = needle.removeprefix('shell::ai_context::')
    if needle.startswith(("chrome::protocol_visuals::", "chrome::shell_icon::")):
        if args.only not in (None, 'ui'):
            parser.error('Filter and --only select different packages')
        args.only = 'ui'
        needle = needle.removeprefix('chrome::')
    split_modules = {'notes': 'chrome::vault::notes::', 'settings': 'chrome::settings::',
                     'catty-read': 'shell::ai_context::',
                     'catty': 'runtime::vault_runtime::chat_backup::'}
    if needle.startswith('runtime::vault_runtime::chat_sessions::concurrent::'):
        if args.only not in (None, 'catty'):
            parser.error('Filter and --only select different packages')
        args.only = 'catty'
        needle = needle.removeprefix('runtime::vault_runtime::chat_sessions::')
    split_suite = next((name for name, prefix in split_modules.items() if needle.startswith(prefix)), None)
    if split_suite and args.only not in (None, split_suite):
        parser.error('Filter and --only select different packages')
    legacy_schedule = False
    for prefix, suite in [('runtime::sync_runtime::schedule::', 'sync'),
                          ('chrome::vault::marquee::rules::', 'marquee'), ('marquee::rules::', 'marquee'),
                          ('chrome::sftp::', 'sftp'), ('runtime::terminal_runtime::upload::plan::', 'upload'),
                          ('terminal_runtime::upload::plan::', 'upload'), ('upload::plan::', 'upload')]:
        if needle.startswith(prefix):
            if args.only and args.only != suite:
                parser.error('Filter and --only select different packages')
            args.only = suite
            legacy_schedule = suite == 'sync'
            needle = needle[len(prefix):] or ('tests::' if suite in ('sync', 'marquee') else '')
            break
    if args.filter is not None and (not (args.only or split_suite) or not needle or needle.startswith('-')):
        parser.error('Use --only with a nonempty test filter')

    cargo = []
    if args.offline or sys.platform == 'linux':
        cargo.append('--offline')
    if args.jobs is not None:
        cargo.extend(['-j', str(args.jobs)])
    elif sys.platform == 'linux':
        cargo.extend(['-j', '5'])
    suites = {
        'sftp': ['-p', 'netcatty-sftp-core', '--lib'],
        'upload': ['-p', 'netcatty-upload-plan', '--lib'],
        'notes': ['-p', 'netcatty-notes-core', '--lib'],
        'editor': ['-p', 'netcatty-editor-core', '--lib'],
        'quick-connect': ['-p', 'netcatty-quick-connect', '--lib'],
        'vault': ['-p', 'netcatty-vault-core', '--lib'],
        'settings': ['-p', 'netcatty-settings-core', '--lib'],
        'rdp': ['-p', 'netcatty-rdp-core', '--lib'],
        'sync': ['-p', 'netcatty-sync-core', '--lib'],
        'catty': ['-p', 'netcatty-catty-core', '--lib'],
        'catty-read': ['-p', 'netcatty-catty-read', '--lib'],
        'ui': ['-p', 'netcatty-ui', '--lib'],
        'app': ['-p', 'netcatty-gpui', '--bin', 'netcatty-gpui', '--features', 'ui-tests'],
    }
    root = Path(__file__).resolve().parents[1]
    if args.preview_changes or args.only == 'transport':
        suites['transport'] = ['-p', 'netcatty-transport', '--lib']
    if args.preview_changes or args.only == 'forms':
        suites['forms'] = ['-p', 'netcatty-forms', '--lib']
    if args.preview_changes or args.only == 'chat-ui':
        suites['chat-ui'] = ['-p', 'netcatty-chat-ui', '--lib']
    if args.preview_changes or args.only == 'domain':
        suites['domain'] = ['-p', 'netcatty-domain', '--lib']
    if args.preview_changes:
        return preview_changes(root, args.preview_changes, suites)
    if args.only == 'ui' and not needle.startswith('shell_icon::'):
        suites['ui'].extend(['-p', 'netcatty-forms'])
        if not needle.startswith(('input::', 'protocol_visuals::')):
            suites['ui'].extend(['-p', 'netcatty-chat-ui'])
    selected = [args.only] if args.only else suites
    if split_suite and not args.only:
        selected = [split_suite, 'app']
    matched = False
    for suite in selected:
        query = needle.removeprefix(split_modules[suite]) if suite in split_modules else needle
        if query.startswith('-'):
            parser.error('Invalid test filter')
        flags = [query] if query else []
        if legacy_schedule:
            flags.extend(['--skip', 'history::'])
        if suite == 'transport':
            cases = [name for name in TRANSPORT_TESTS if query in name]
            if not cases:
                parser.error('No approved transport tests matched. Check the filter.')
            flags = ['--exact', *cases]
        if suite == 'ui' and not args.only:
            flags = ['protocol_visuals::', 'shell_icon::']
        if suite != 'marquee':
            command = ['cargo', '+1.100.1', 'test', '--locked', *cargo, *suites[suite]]
        if suite == 'app':
            # The app retains the original upload tests for legacy app-only invocations.
            flags.extend(['--skip', 'runtime::terminal_runtime::upload::plan::tests::'])
            launcher = {'win32': 'dev-windows.py', 'darwin': 'dev-macos.py', 'linux': 'dev-linux.py'}.get(sys.platform)
            if launcher:
                command = [sys.executable, 'scripts/' + launcher]
                if args.no_incremental:
                    command.append('--no-incremental')
                command.extend(['test', *cargo])
        if args.list:
            flags.append('--list')
        else:
            flags.append('--test-threads=1')
        lock = nullcontext()
        if sys.platform in ('darwin', 'linux') and suite != 'app':
            from unix_cargo import cargo_lock
            lock = cargo_lock()
        with lock:
            if suite == 'marquee':
                result = run_marquee(root, flags)
            else:
                result = subprocess.run(command + ['--', *flags], cwd=root,
                                        stdout=subprocess.PIPE, text=True, errors='replace')
        if result.stdout:
            print(result.stdout, end='', flush=True)
        if result.returncode:
            return result.returncode
        if suite == 'transport':
            lines = set(result.stdout.splitlines())
            for name in cases:
                expected = f'{name}: test' if args.list else f'test {name} ... ok'
                if expected not in lines:
                    parser.error(f'Missing transport test result: {name}')
        pattern = r': test$' if args.list else r'^test result: ok\. [1-9]\d* passed;'
        if re.search(pattern, result.stdout, re.MULTILINE):
            matched = True
        elif not split_suite:
            parser.error(f'No {suite} tests matched. Check the filter.')
    if not matched:
        parser.error('No tests matched. Check the filter.')
    return 0


if __name__ == '__main__':
    sys.exit(main())
