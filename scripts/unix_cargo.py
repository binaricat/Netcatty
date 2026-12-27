"""Build the desktop app or run UI tests with package-scoped incremental compilation."""
import argparse
from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import subprocess
import sys


@contextmanager
def cargo_lock():
    fd = os.open('/tmp/netcatty-cargo.lock', os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, 'r+') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def has_strip_override():
    if any(key.startswith('CARGO_PROFILE_DEV_') and key.endswith('_STRIP')
           for key in os.environ):
        return True
    # macOS ships Python 3.9 without tomllib. Defer to Cargo on any possible
    # strip setting or config include, even if it belongs to another profile.
    root = Path.cwd()
    home = Path(os.environ.get('CARGO_HOME') or Path.home() / '.cargo')
    paths = [root / 'Cargo.toml']
    for directory in [home, *(p / '.cargo' for p in (root, *root.parents))]:
        paths.extend([directory / 'config', directory / 'config.toml'])
    for path in paths:
        if path.is_file():
            text = path.read_text(encoding='utf-8')
            if 'strip' in text or (path.name != 'Cargo.toml' and 'include' in text):
                return True
    return False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--no-incremental', action='store_true', help='use the repository dev profile')
    commands = parser.add_subparsers(dest='command', required=True)
    commands.add_parser('build', help='build the ordinary development app')
    run = commands.add_parser('run', help='build and launch the development app')
    run.add_argument('arguments', nargs='*')
    tests = commands.add_parser('test', help='run the ui-tests binary, optionally filtered')
    tests.add_argument('--offline', action='store_true')
    tests.add_argument('-j', '--jobs', type=int)
    tests.add_argument('--no-run', action='store_true', help='only build the test binary')
    tests.add_argument('--print-test-binary', action='store_true', help='build and print the UI test executable path without running it')
    tests.add_argument('arguments', nargs='*')
    args = parser.parse_args()

    os.chdir(Path(__file__).resolve().parents[1])
    linux = sys.platform == 'linux'
    # A local CMake wheel can supply the macOS LevelDB build without a system install.
    if sys.platform == 'darwin':
        cmake = Path('target/cmake-tools/cmake/data/bin/cmake').resolve()
        if cmake.is_file():
            os.environ.setdefault('CMAKE', str(cmake))
        os.environ.setdefault('CMAKE_POLICY_VERSION_MINIMUM', '3.5')
    os.environ.setdefault('CARGO_BUILD_JOBS', '5' if linux else '4')
    os.environ.setdefault('CARGO_PROFILE_DEV_DEBUG', '0')
    # Leaving CARGO_INCREMENTAL set would override the package-only profile.
    incremental = os.environ.pop('CARGO_INCREMENTAL', None) != '0' and not args.no_incremental
    cargo = ['cargo', '+1.100.1']
    if incremental:
        cargo.extend(['--config', 'profile.dev.package.netcatty-gpui.incremental=true'])
        if sys.platform == 'darwin' and args.command in ('build', 'run') and not os.environ.get('CI'):
            for package in ('netcatty-ui', 'netcatty-chat-ui', 'netcatty-forms', 'netcatty-terminal'):
                cargo.extend(['--config', f'profile.dev.package.{package}.incremental=true'])
            if 'CI' not in os.environ and not has_strip_override():
                cargo.extend(['--config', 'profile.dev.package.netcatty-gpui.strip="none"'])
    action = 'test' if args.command == 'test' else 'build'
    cargo.extend([action, '--locked', '-p', 'netcatty-gpui', '--bin', 'netcatty-gpui'])
    if linux or (action == 'test' and args.offline):
        cargo.append('--offline')
    if action == 'test':
        cargo.extend(['--features', 'ui-tests', '--no-run'])
        if args.jobs is not None:
            cargo.extend(['-j', str(args.jobs)])
        if (args.no_run or args.print_test_binary) and args.arguments:
            parser.error('Build-only modes do not accept test filters')
        if args.no_run and args.print_test_binary:
            parser.error('Choose either --no-run or --print-test-binary')

    # Release the compiler lock before running the app or tests.
    with cargo_lock():
        if args.command == 'build' or (action == 'test' and args.no_run):
            return subprocess.call(cargo)
        result = subprocess.run([*cargo, '--message-format=json-render-diagnostics'], stdout=subprocess.PIPE)
        if result.returncode:
            return result.returncode

    for line in result.stdout.splitlines():
        artifact = json.loads(line)
        if artifact.get('executable') and artifact['target']['name'] == 'netcatty-gpui':
            binary = artifact['executable']
            if action == 'test' and args.print_test_binary:
                if not artifact['profile']['test'] or 'ui-tests' not in artifact['features']:
                    sys.exit('Expected the netcatty-gpui ui-tests executable')
                print(binary)
                return 0
            if action == 'build' and sys.platform == 'darwin':
                # Match the staged macOS app when running the executable directly.
                os.environ.setdefault('MallocLargeCache', '0')
            os.execv(binary, [binary, *args.arguments])
    sys.exit('Cargo did not report a netcatty-gpui executable')
