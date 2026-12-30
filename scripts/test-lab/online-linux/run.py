"""Offline Linux Portal probe. See README.md for cache layout and safety limits."""
import json
import os
from pathlib import Path
import resource
import shutil
import subprocess as sp
import sys
import tempfile
import time
import tomllib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
MIB = 1024 ** 2


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def guard(tmp):
    available = int(Path('/proc/meminfo').read_text().split('MemAvailable:')[1].split()[0])
    require(available > 7 * 1024 ** 2 and shutil.disk_usage('/').free > 68 * 1024 * MIB,
            'Insufficient RAM or root space')
    # Leave room for one more maximum-sized output between checks.
    size = 0
    for file in tmp.rglob('*'):
        try:
            size += file.stat().st_size
        except FileNotFoundError:
            continue
    require(size < 350 * MIB, 'Temporary output limit')


def build(tmp, cache, src, rustc):
    import fcntl
    with open('/tmp/netcatty-cargo.lock', 'a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        app, = cache.glob('netcatty-gpui/*/fingerprint/bin-netcatty-gpui.json')
        base = json.loads(app.read_text())
        require(base['features'] == '[]', 'Need normal app fingerprint')
        # Cargo stores each dependency fingerprint as a little-endian hex string.
        index = {}
        for file in cache.glob('*/*/fingerprint/lib-*'):
            if not file.suffix:
                index[int.from_bytes(bytes.fromhex(file.read_text().strip()), 'little')] = file

        def externs(unit, wanted=None):
            result = {}
            for _, name, _, key in unit['deps']:
                if wanted and name not in wanted:
                    continue
                file = index[key]
                meta = json.loads(file.with_suffix('.json').read_text())
                require(meta['rustc'] == base['rustc'], 'Mixed compiler fingerprints')
                lib, = [x for x in (file.parents[1] / 'out').glob(f'lib{name}-*')
                        if x.suffix in ('.rlib', '.so')]
                result[name] = (lib, meta)
            return result

        deps = externs(base, {'tokio', 'futures', 'gpui_kit', 'ashpd'})
        lib, portal = deps.pop('ashpd')
        require(str(src) in next(lib.parent.glob('ashpd-*.d')).read_text(), 'Wrong ashpd source')
        features = set(json.loads(portal['features'])) | {'network_monitor'}
        require({'async-io', 'file_chooser'} <= features and 'tokio' not in features,
                'Unexpected ashpd backend')
        inputs = externs(portal)
        require('serde_repr' in inputs and 'zbus-5.19.0/' in
                next(inputs['zbus'][0].parent.glob('zbus-*.d')).read_text(), 'Missing Portal deps')
        print('ashpd:', sorted(features), 'zbus:', inputs['zbus'][1]['features'], flush=True)
        paths = ['-L' + str(x) for x in cache.glob('*/*/out')]

        def compile(name, directory, libraries, args):
            flags = [f'--extern={n}={lib}' for n, (lib, _) in libraries.items()]
            env = dict(os.environ, CARGO_MANIFEST_DIR=str(directory), CARGO_PKG_NAME=name,
                       CARGO_CRATE_NAME=name.replace('-', '_'))
            sp.run([rustc, '-Cstrip=debuginfo', *paths, *flags, *args], env=env, check=True)

        compile('ashpd', src, inputs, ['--crate-type=rlib', '--edition=2024', '--crate-name=ashpd',
                src / 'src/lib.rs', *[f'--cfg=feature="{f}"' for f in sorted(features)]])
        compile('netcatty-gpui', ROOT / 'app', deps, ['--edition=2021', HERE / 'probe.rs',
                '--extern=ashpd=libashpd.rlib'])


def isolated():
    tmp = Path.cwd()
    require(os.readlink('/proc/self/ns/net') != os.environ['PARENT_NET'] and
            len(Path('/proc/net/dev').read_text().splitlines()) == 3 and
            'lo:' in Path('/proc/net/dev').read_text(), 'Network isolation failed')
    require('DBUS_SESSION_BUS_ADDRESS' not in os.environ, 'Inherited session bus')
    resource.setrlimit(resource.RLIMIT_FSIZE, (150 * MIB,) * 2)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    build(tmp, Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4])
    # No service directories: a missing name must never activate the installed desktop portal.
    config = tmp / 'bus.conf'
    config.write_text(f'''<busconfig>
      <type>session</type><listen>unix:path={tmp}/bus</listen><auth>EXTERNAL</auth>
      <policy context="default">
        <allow user="*"/><allow own="org.freedesktop.portal.Desktop"/>
        <allow send_destination="*"/><allow receive_sender="*"/>
      </policy></busconfig>''')
    os.execvp('dbus-run-session', ['dbus-run-session', f'--config-file={config}', '--',
                                  sys.executable, '-B', HERE / 'portal.py', *sys.argv[5:]])


def main():
    require(len(sys.argv) >= 2 and sys.argv[2:] in ([], ['--degraded']) and not sys.flags.optimize,
            'Usage: python3 run.py TARGET [--degraded]')
    cache = Path(sys.argv[1]).resolve() / 'debug/build'
    home = Path(os.getenv('CARGO_HOME', Path.home() / '.cargo'))
    src, = home.resolve().glob('registry/src/*/ashpd-0.13.13')
    locked = tomllib.loads((ROOT / 'Cargo.lock').read_text())['package']
    require(any(p['name'] == 'ashpd' and p['version'] == '0.13.13' for p in locked), 'Wrong lock')
    rustc = sp.check_output(['rustup', 'which', '--toolchain', '1.100.1', 'rustc'], text=True).strip()
    mount = sp.check_output(['findmnt', '-no', 'FSTYPE,OPTIONS', '-T', '/dev/shm'], text=True)
    require(mount.split()[0] == 'tmpfs' and 'noexec' not in mount and
            shutil.disk_usage('/dev/shm').free > 512 * MIB, 'Need executable tmpfs')
    with tempfile.TemporaryDirectory(dir='/dev/shm') as work:
        tmp = Path(work)
        guard(tmp)
        env = dict(PATH=os.environ['PATH'], HOME=work, TMPDIR=work, XDG_RUNTIME_DIR=work,
                   DBUS_SYSTEM_BUS_ADDRESS='unix:path=' + work + '/absent',
                   PARENT_NET=os.readlink('/proc/self/ns/net'))
        process = sp.Popen(['unshare', '-n', sys.executable, '-B', __file__, '--isolated',
                            cache, src, rustc, *sys.argv[2:]], cwd=tmp, env=env, start_new_session=True)
        try:
            deadline = time.monotonic() + 90
            while process.poll() is None:
                guard(tmp)
                require(time.monotonic() < deadline, 'Timeout')
                time.sleep(.05)
            require(process.returncode == 0, 'Probe failed')
        finally:
            if process.poll() is None:
                os.killpg(process.pid, 9)
                process.wait()


if __name__ == '__main__':
    if sys.argv[1:2] == ['--isolated']:
        isolated()
    else:
        main()
