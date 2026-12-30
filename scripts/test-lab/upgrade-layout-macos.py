"""Compare the legacy ShipIt preflight with production GPUI ZIP extraction, offline."""
import hashlib
import json
from pathlib import Path
import plistlib
import runpy
import shutil
import stat
import subprocess
import sys
import tempfile
import zipfile


SCRIPTS = Path(__file__).resolve().parents[1]
media = runpy.run_path(str(SCRIPTS / 'preflight-macos-upgrade.py'))
check = runpy.run_path(str(SCRIPTS / 'check-macos-handoff.py'))['check_shipit']
FRAMEWORK = Path('Contents/Frameworks/Squirrel.framework')
MAIN = Path('Contents/MacOS/Netcatty')
HELPER = Path(media['HELPER'])
CURRENT = FRAMEWORK / 'Versions/Current'
RESOURCES = FRAMEWORK / 'Resources'
ALIASES = {CURRENT: 'A', RESOURCES: 'Versions/Current/Resources'}


def references(catalog):
    for version in ('1.2.3', '1.2.4'):
        directory = catalog / version
        found, files = media['manifest'](directory, reference=True)
        assert found == version
        archive = directory / f'Netcatty-{version}-mac-arm64.zip'
        media['media'](archive, files[archive.name])
        with zipfile.ZipFile(archive) as source:
            for name, target in ALIASES.items():
                item = source.getinfo(f'Netcatty.app/{name}')
                assert stat.S_ISLNK(item.external_attr >> 16)
                assert source.read(item).decode() == target
                print(version, name, '->', target)


def inspect_layout(root, app):
    helper = app / HELPER
    arch = subprocess.check_output(['/usr/bin/lipo', '-archs', helper], text=True).split()
    assert b'___launch___' in helper.read_bytes()
    for case, links in [('none', {}), ('current', {CURRENT: 'A'}),
                        ('resources', {RESOURCES: 'Versions/A/Resources'}), ('both', ALIASES)]:
        for path, target in links.items():
            (app / path).symlink_to(target)
        try:
            check(app, arch)
        except ValueError as error:
            assert case != 'both' and 'aliases' in str(error)
            print(case, 'legacy preflight rejected aliases')
        except subprocess.CalledProcessError as error:
            assert case == 'both' and error.cmd[0] == 'codesign'
            print(case, 'legacy aliases resolve, developer signature rejected')
        else:
            raise AssertionError('expected untrusted local helper')
        if links:
            with zipfile.ZipFile(root / f'{case}.zip', 'w') as archive:
                archive.write(helper, helper.relative_to(root))
                for path, target in links.items():
                    entry = zipfile.ZipInfo(f'Netcatty.app/{path}')
                    entry.external_attr = (stat.S_IFLNK | 0o777) << 16
                    archive.writestr(entry, target)
                    (app / path).unlink()
    # Even identical bytes at all three paths do not provide alias identity.
    for path in (CURRENT / 'Resources/ShipIt', RESOURCES / 'ShipIt'):
        (app / path).parent.mkdir(parents=True)
        shutil.copy2(helper, app / path)
    try:
        check(app, arch)
    except ValueError as error:
        assert 'aliases' in str(error)
        print('ordinary copies rejected by legacy preflight')
    else:
        raise AssertionError('ordinary copies passed alias check')


def run(root, runner, app_binary, helper):
    app = root / 'Netcatty.app'
    for source, dest in [(app_binary, MAIN), (helper, HELPER)]:
        (app / dest).parent.mkdir(parents=True)
        shutil.copyfile(source, app / dest)
        (app / dest).chmod(0o755)
    info = app / 'Contents/Info.plist'
    info.write_bytes(plistlib.dumps(dict(CFBundleName='Netcatty', CFBundleIdentifier='com.netcatty.app',
                                         CFBundleExecutable=MAIN.name, CFBundlePackageType='APPL', NetcattyNativeRuntime='gpui',
                                         CFBundleShortVersionString='2.0.0', CFBundleVersion='2')))
    info.chmod(0o644)
    archive = root / 'update.zip'
    with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED, compresslevel=1) as out:
        for path in [app / MAIN, app / HELPER, info]:
            out.write(path, path.relative_to(root))
    assert archive.stat().st_size <= 512 * 1024 * 1024
    digest = hashlib.sha256()
    with archive.open('rb') as stream:
        while block := stream.read(1048576):
            digest.update(block)
    print('ZIP', archive.stat().st_size, digest.hexdigest())
    inspect_layout(root, app)
    env = dict(HOME=str(root), TMPDIR=str(root), PATH='/usr/bin:/bin', NC_LAYOUT_SHA256=digest.hexdigest())
    packaged = root / 'caller/Netcatty.app'
    (packaged / MAIN).parent.mkdir(parents=True)
    shutil.copy2(info, packaged / 'Contents/Info.plist')
    # Only the locally compiled Rust test harness is executed, never the ZIP payload.
    shutil.copy2(runner, packaged / MAIN)
    for executable in [runner, packaged / MAIN]:
        if executable != runner:
            env['NC_LAYOUT_PACKAGED'] = '1'
        output = subprocess.check_output([executable, '--exact', 'upgrade_macos::install::layout_tests::dev_archive',
                                          '--ignored', '--nocapture'], cwd=root, env=env, text=True, timeout=300)
        print(output)
        assert '1 passed' in output
        assert list(packaged.parent.iterdir()) == [packaged]


if __name__ == '__main__':
    if sys.platform != 'darwin' or not __debug__:
        sys.exit('Requires macOS and Python assertions')
    references(Path(sys.argv[1]))
    result = subprocess.run(['cargo', 'test', '--offline', '--locked', '-j1', '-p', 'netcatty-macos-recovery',
                             '--bin', 'macos_recovery', '--no-run', '--message-format=json-render-diagnostics'],
                            check=True, stdout=subprocess.PIPE)
    runner, = [Path(row['executable']) for row in map(json.loads, result.stdout.splitlines())
               if row.get('executable') and row['target']['name'] == 'macos_recovery']
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory).resolve(), runner, Path(sys.argv[2]), Path(sys.argv[3]))
