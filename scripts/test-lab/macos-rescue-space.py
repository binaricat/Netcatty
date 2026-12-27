"""Exercise real allocation failures on a disposable fixed-size APFS image only."""
import errno
import os
from pathlib import Path
import plistlib
import shutil
import signal
import socket
import subprocess as sp
import sys
import tempfile

MIB = 1024 ** 2
LIMIT = 1536 * MIB


def verify_volume(mount):
    info = plistlib.loads(sp.check_output(['diskutil', 'info', '-plist', mount]))
    if not (info['MountPoint'] == str(mount) and info['BusProtocol'] == 'Disk Image'
            and info['VolumeName'] == 'NCRescue' and 0 < info['APFSContainerSize'] <= LIMIT
            and mount.stat().st_dev != mount.parent.stat().st_dev and mount.is_mount()
            and shutil.disk_usage(mount).total <= LIMIT):
        raise RuntimeError('Refusing writes outside the bounded test image')
    print(info['DeviceNode'], mount, 'APFS hard limit', info['APFSContainerSize'], flush=True)


def exhaust_blocks(mount, out):
    verify_volume(mount)
    assert os.fstat(out.fileno()).st_dev == mount.stat().st_dev
    while out.tell() < LIMIT:
        try:
            assert out.write(os.urandom(4096)) > 0
        except OSError as error:
            if error.errno != errno.ENOSPC:
                raise
            print('4 KiB append ENOSPC at', out.tell(), 'before external rollback')
            return
    raise RuntimeError('No allocation failure before rollback')


def exercise(mount, helper, test, old, new):
    root = mount / 'private home'
    root.mkdir(mode=0o700)
    app = root / 'Netcatty.app'
    base = root / 'Library/Application Support'
    state = base / '.netcatty-upgrade'
    rescue = root / '.netcatty-rescue'
    env = dict(os.environ, HOME=str(root), LC_ALL='C')
    sp.run(['ditto', old, app], check=True)
    original = app.stat().st_ino
    profiles = [base / name / 'data' for name in ('netcatty', 'netcatty-gpui')]
    for p in profiles:
        p.parent.mkdir(parents=True)
        # APFS can clone the entire old bundle without allocating its full size.
        p.write_bytes(os.urandom(64 * MIB) if p == profiles[1] else b'early')

    def check():
        sp.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
        assert app.stat().st_ino == original and not state.exists()
        for p in profiles:
            assert p.read_bytes() == payload[p]
        assert not (root / 'started').exists()
        print('verified original inode', original, 'and both profiles', [p.stat().st_size for p in profiles])

    def run(cmd, failure=False, **extra):
        result = sp.run(cmd, env={**env, **extra}, stdout=sp.PIPE, stderr=sp.STDOUT, timeout=120)
        text = result.stdout.decode(errors='replace')
        print(cmd[1], result.returncode, text[:800], flush=True)
        if cmd[1] == '--resume-protected' and result.returncode:
            assert 'No space left on device' in text and 'Free space' in text, text
            assert 'retry --resume-protected' in text and 'Keep both apps' in text, text
        if failure:
            assert result.returncode and ('No space left on device' in text or 'StorageFull' in text), text[-500:]
        return result.returncode

    def fill(headroom):
        verify_volume(mount)
        ballast = mount / 'ballast'
        with ballast.open('xb', buffering=0) as out:
            if os.fstat(out.fileno()).st_dev != mount.stat().st_dev:
                raise RuntimeError('Wrong ballast device')
            block = os.urandom(MIB)
            for _ in range(LIMIT // MIB):
                try:
                    out.write(block)
                except OSError as error:
                    if error.errno != errno.ENOSPC:
                        raise
                    print('ballast ENOSPC at', out.tell())
                    if headroom:
                        out.truncate(out.tell() - headroom)
                    break
            else:
                raise RuntimeError('Image did not enforce capacity')
            os.fsync(out.fileno())
        print('remaining bytes', shutil.disk_usage(mount).free)
        return ballast

    def pressure(cmd, **extra):
        before = set(root.iterdir()), set(base.iterdir())
        ballast = fill(12 * MIB)
        run(cmd, failure=True, **extra)
        check()
        if cmd[0] == test:
            before[0].add(root / 'Netcatty Recovery.txt')
        assert before == (set(root.iterdir()), set(base.iterdir())), list(root.iterdir())
        ballast.unlink()
        print('drafts clean; released space', shutil.disk_usage(mount).free)

    payload = {p: p.read_bytes() for p in profiles}
    protect = [helper, '--protect-before-install', app, new]
    pressure(protect)
    assert not rescue.exists() and run(protect) == 0
    for i, p in enumerate(profiles):
        payload[p] = os.urandom((1 if not i else 64) * MIB)
        p.write_bytes(payload[p])
    install = [helper, '--install-protected', app, new]
    pressure(install)
    # The signed Electron fixture may be copied but must never pass GPUI admission.
    result = sp.run(install, env=env, capture_output=True, timeout=120)
    assert result.returncode and b'Expected signed Netcatty GPUI bundle' in result.stderr, result.stderr
    print('staging retry reached GPUI identity rejection')
    check()
    next_app = root / '.tmpNext/Netcatty.app'
    sp.run(['ditto', new, next_app], check=True)
    child = [test, '--ignored', '--exact', 'macos_recovery::rescue::controlled::tests::external_rescue']
    fault = dict(NC_SWAP_FIXTURE=str(root), NC_TEST_INTERRUPT='before-monitor')
    # The visible note is intentionally retained even when snapshotting fails.
    pressure(child, **fault)
    assert run(child, **fault) == -signal.SIGKILL
    assert (state / 'prepared').is_dir() and app.stat().st_ino != original
    ballast = fill(0)
    assert run([helper, '--check-protected', app]) == 0
    assert next_app.stat().st_ino == original
    sp.run(['codesign', '--verify', '--deep', '--strict', next_app], check=True)
    for p in profiles:
        assert p.read_bytes() == (state / 'prepared' / p.relative_to(base)).read_bytes() == payload[p]
    print('published pair and latest snapshot readable at ENOSPC')
    verify_volume(mount)
    handoff = (state / 'handoff').read_bytes()
    with ballast.open('ab', buffering=0) as out:
        exhaust_blocks(mount, out)
        result = run([helper, '--resume-protected', app])
        if result == 0:
            check()
            print('rollback completed with ballast still allocated')
        else:
            assert (state / 'handoff').read_bytes() == handoff
            saved = next_app if next_app.stat().st_ino == original else app
            assert saved.stat().st_ino == original
            sp.run(['codesign', '--verify', '--deep', '--strict', saved], check=True)
            phase, = [s for s in ('prepared', 'failed') if (state / s).is_dir()]
            for p in profiles:
                assert p.read_bytes() == (state / phase / p.relative_to(base)).read_bytes() == payload[p]
            print('rollback stopped at', phase, 'original at', saved)
            assert run([helper, '--check-protected', app]) == 0
    ballast.unlink()
    for _ in range(2):
        assert run([helper, '--resume-protected', app]) == 0
        check()

    # A second exchange starts the candidate through the actual supervisor.
    inodes = {}
    for p in profiles:
        (p.parent / 'removed').write_text(p.parent.name)
        inodes[p] = p.parent.stat().st_ino

    def original_profile(p, directory):
        assert directory.stat().st_ino == inodes[p]
        assert (directory / 'data').read_bytes() == payload[p]
        assert (directory / 'removed').read_text() == p.parent.name
        assert not (directory / 'added').exists()

    def edited_profile(p, directory):
        assert (directory / 'data').read_text() == 'edited-' + p.parent.name
        assert (directory / 'added').read_text() == 'added-' + p.parent.name
        assert not (directory / 'removed').exists()

    def pending_pair(phase):
        for p in profiles:
            old_dir = phase / (p.parent.name + '.original')
            rejected = phase / (p.parent.name + '.rejected')
            original_profile(p, old_dir if old_dir.exists() else p.parent)
            edited_profile(p, rejected if rejected.exists() else p.parent)
            print(p.parent.name, 'original retained:', old_dir.exists(), 'rejected:', rejected.exists())

    def archive_failure(action, point):
        probe = [test, '--exact', '--nocapture', 'macos_recovery::rescue::controlled::tests::archive_barrier_worker']
        result = sp.run(probe, env={**env, 'NC_SWAP_FIXTURE': str(root),
                        'NC_TEST_ARCHIVE_SYNC': point, 'NC_TEST_ARCHIVE_ACTION': action},
                        capture_output=True, text=True, timeout=60)
        print(result.stdout, result.stderr)
        assert result.returncode == 0 and 'refused success' in result.stderr
        assert 'Original application verified' not in result.stdout
        check()
        for p in profiles:
            original_profile(p, p.parent)
        archived, = base.glob('.netcatty-history-*/transaction/failed/netcatty.rejected')
        pending_pair(archived.parent)

    fault['NC_TEST_INTERRUPT'] = 'before-rollback'
    with socket.socket(socket.AF_UNIX) as server:
        server.bind(str(root / 'control'))
        server.listen(1)
        server.settimeout(30)
        with sp.Popen(child, env={**env, **fault}) as monitor:
            with server.accept()[0] as writer:
                assert (state / 'pending').is_dir() and next_app.stat().st_ino == original
                pending_pair(state / 'pending')
                handoff = (state / 'handoff').read_bytes()
                ballast = fill(0)
                with ballast.open('ab', buffering=0) as out:
                    exhaust_blocks(mount, out)
                    writer.sendall(b'x')
                    assert monitor.wait(timeout=10) == -signal.SIGKILL
                    print('pending writer exited; supervisor killed before rollback')
                    if run([helper, '--resume-protected', app]):
                        assert (state / 'handoff').read_bytes() == handoff
                        phase, = [state / s for s in ('pending', 'failed') if (state / s).is_dir()]
                        pending_pair(phase)
                        saved = next_app if next_app.stat().st_ino == original else app
                        assert saved.stat().st_ino == original
                        sp.run(['codesign', '--verify', '--deep', '--strict', saved], check=True)
                        assert run([helper, '--check-protected', app]) == 0
                    else:
                        check()
    ballast.unlink()
    if state.exists():
        archive_failure('--resume-protected', 'history')
        for action in ('--check-protected', '--resume-protected'):
            for point in ('history', 'profile parent'):
                archive_failure(action, point)
    for _ in range(2):
        assert run([helper, '--resume-protected', app]) == 0
        check()
        for p in profiles:
            original_profile(p, p.parent)
    listing = sp.check_output([helper, '--list-rejected'], env=env, text=True, stderr=sp.STDOUT)
    print(listing)
    assert 'Cannot verify' not in listing
    command, = [line.split() for line in listing.splitlines() if line.startswith('--export-rejected ')]
    assert len(command) == 3 and command[2] == '1.2.4'
    assert run([helper, *command]) == 0
    dest = base / f'Netcatty Recovered {command[2]} {command[1]}'
    (dest / 'keep').write_text('untouched')
    assert run([helper, *command]) != 0 and (dest / 'keep').read_text() == 'untouched'
    for p in profiles:
        original_profile(p, p.parent)
        edited_profile(p, dest / p.parent.name)
    print('both original profiles restored; both edits exported separately without overwrite')
    untouched, = base.glob('.netcatty-history-*/transaction/failed/netcatty')
    (untouched.parent / 'netcatty.rejected').mkdir()
    warning = sp.check_output([helper, '--list-rejected'], env=env, text=True, stderr=sp.STDOUT)
    assert 'Cannot verify' in warning and ' '.join(command) in warning
    print('unexpected partial pair still warns without hiding the valid export')


def main():
    if not __debug__ or sys.platform != 'darwin' or os.getuid() == 0:
        raise RuntimeError('Requires ordinary macOS account and enabled assertions')
    helper, test, old, new = [Path(arg).resolve(strict=True) for arg in sys.argv[1:]]
    for bundle, version in [(old, '1.2.3'), (new, '1.2.4')]:
        info = plistlib.loads((bundle / 'Contents/Info.plist').read_bytes())
        assert info['CFBundleExecutable'] == 'Netcatty' and info['CFBundleShortVersionString'] == version
    if shutil.disk_usage('/private/tmp').free < 10 * LIMIT:
        raise RuntimeError('Insufficient host margin')
    folder = Path(tempfile.mkdtemp(dir='/private/tmp', prefix='nc-space-'))
    image, mount = folder / 'test.dmg', folder / 'mount'
    mount.mkdir()
    print('scratch', folder, flush=True)
    try:
        sp.run(['hdiutil', 'create', '-size', '1536m', '-fs', 'APFS', '-volname', 'NCRescue', image], check=True)
        sp.run(['hdiutil', 'attach', '-nobrowse', '-noautoopen', '-owners', 'on', '-mountpoint', mount, image], check=True)
        verify_volume(mount)
        exercise(mount, helper, test, old, new)
    finally:
        if mount.is_mount():
            sp.run(['hdiutil', 'detach', mount], check=True)
        mount.rmdir()
        image.unlink(missing_ok=True)
        folder.rmdir()
        print('detached and removed image')


if __name__ == '__main__':
    main()
