"""Static official ShipIt comparison and a synthetic post-install process experiment."""
import argparse
import hashlib
import os
from pathlib import Path
import runpy
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import zipfile


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def references(catalog, work, preflight):
    # Never execute code from a release. Inspect the two native arm64 slices only.
    for version in ('1.2.3', '1.2.4'):
        root = catalog / version
        found, files = preflight['manifest'](root, reference=True)
        require(found == version, 'wrong reference')
        archive = root / f'Netcatty-{version}-mac-arm64.zip'
        preflight['media'](archive, files[archive.name])
        helper = work / version
        with zipfile.ZipFile(archive) as source:
            helper.write_bytes(source.read('Netcatty.app/' + preflight['HELPER']))
        subprocess.run(['/usr/bin/codesign', '--verify', '--strict', '-R=' + preflight['TEAM'], helper], check=True)
        text = subprocess.check_output(['/usr/bin/otool', '-tvV', helper]).split(b'\n', 1)[1]
        require(b'___launch___' in helper.read_bytes() and b'launchAfterInstallation' in text
                and text.index(b'for: _posix_spawn\n') < text.index(b'for: _waitpid\n'), 'unexpected helper')
        print('STATIC', version, hashlib.sha256(text).hexdigest(), flush=True)
        yield text


def old_model():
    # The parent test replaces our synthetic bundle while we wait for its signal.
    path = Path(sys.argv[0])
    app = Path.cwd() / 'Netcatty.app'
    require(path.is_relative_to(app) and os.environ['HOME'] == str(Path.cwd()), 'bad fixture')
    print('ready', flush=True)
    request = sys.stdin.readline().strip()
    if request == 'no-restart':
        print('no-spawn')
        return
    require(request == 'restart', 'missing request')
    try:
        pid = os.posix_spawn(str(path), [str(path), '___launch___', str(app)], os.environ)
    except FileNotFoundError:
        print('missing')
        return
    except PermissionError:
        print('denied')
        return
    _, status = os.waitpid(pid, 0)
    print('wait', os.waitstatus_to_exitcode(status))


def receive(process):
    require(select.select([process.stdout], [], [], 10)[0], 'fixture timed out')
    return process.stdout.readline().decode().strip()


def scenario(home, relative, case):
    app = home / 'Netcatty.app'
    path = app / relative
    path.parent.mkdir(parents=True)
    shutil.copyfile(__file__, path)
    env = {'HOME': str(home), 'TMPDIR': str(home), 'PATH': '/usr/bin:/bin'}
    with subprocess.Popen([sys.executable, '-IB', path, '--model'], env=env, cwd=home,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, start_new_session=True) as old:
        try:
            require(receive(old) == 'ready', 'old model not ready')
            app.rename(home / 'retired')
            path.parent.mkdir(parents=True)
            (app / 'generation').write_text('candidate')
            if case != 'missing':
                path.write_text('''#!/bin/sh
set -eu
printf '%s\\n' "$0" "$#" "$1" "$2" > argv
echo launched
read -r action || exit 99
case "$action" in
    fail) exit 23 ;;
    signal) kill -TERM $$ ;;
    success) exit 0 ;;
    *) exit 98 ;;
esac
''')
                path.chmod(0o600 if case == 'denied' else 0o700)
            shutil.rmtree(home / 'retired')
            old.stdin.write(b'no-restart\n' if case == 'no-restart' else b'restart\n')
            old.stdin.flush()
            first = receive(old)
            if case in ('no-restart', 'missing', 'denied'):
                require(first == ('no-spawn' if case == 'no-restart' else case)
                        and not (home / 'argv').exists(), 'unexpected launch')
                result = first
            else:
                require(first == 'launched', 'new helper did not launch')
                require((home / 'argv').read_text().splitlines() ==
                        [str(path), '2', '___launch___', str(app)], 'unexpected launch arguments')
                try:
                    old.wait(timeout=0.4)
                except subprocess.TimeoutExpired:
                    pass
                else:
                    raise RuntimeError('old model returned before helper release')
                old.stdin.write((case + '\n').encode())
                old.stdin.flush()
                result = receive(old)
                code = {'success': 0, 'fail': 23, 'signal': -signal.SIGTERM}[case]
                require(result == f'wait {code}', 'unexpected child status')
            require(old.wait(timeout=5) == 0 and (app / 'generation').read_text() == 'candidate',
                    'unexpected outer status or bundle')
            print('MODEL', case, result, 'outer=0 candidate retained')
        finally:
            if old.poll() is None:
                os.killpg(old.pid, signal.SIGKILL)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('catalog', type=Path)
    args = parser.parse_args()
    preflight = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'preflight-macos-upgrade.py'))
    with tempfile.TemporaryDirectory(prefix='shipit lab ') as tmp:
        work = Path(tmp).resolve()
        first, second = references(args.catalog, work, preflight)
        require(first == second, 'review changed disassembly before sharing one model')
        for case in ('no-restart', 'missing', 'denied', 'success', 'fail', 'signal'):
            scenario(work / case, preflight['HELPER'], case)


if __name__ == '__main__':
    if sys.argv[1:] == ['--model']:
        old_model()
    else:
        main()
