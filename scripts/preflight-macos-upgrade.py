"""Inspect local Electron media or a staged GPUI successor. Never launch either app."""
import argparse
import base64
import gzip
import hashlib
import json
import os
import plistlib
import re
import runpy
import stat
import subprocess
import tempfile
import sys
import zipfile
from pathlib import Path

handoff = Path(__file__).with_name('check-macos-handoff.py')
inspect = runpy.run_path(str(handoff))['inspect']
TEAM = ('anchor apple generic and certificate leaf[subject.OU] = H7WS5L2ML4 '
        'and certificate leaf[field.1.2.840.113635.100.6.1.13] exists')
HELPER = 'Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt'
APP = 'Netcatty.app'
REFERENCES = {
    '1.2.3': '3e702acf83fed9e086004498f734604c303102ef8ca9edb25e4cbcc84cb1a08e',
    '1.2.4': '5624a519aa48174d7df1ded2661d184a411f255b8b06bc236dd07e5e63879ca1',
}


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def manifest(root, reference=False):
    # Accept the stable builder profile only, not arbitrary YAML or remote URLs.
    raw = (root / 'latest-mac.yml').read_bytes()
    lines = raw.decode().splitlines()
    require(len(lines) >= 8, 'incomplete manifest')
    version = lines[0].removeprefix('version: ')
    if reference:
        require(REFERENCES.get(version) == hashlib.sha256(raw).hexdigest(), 'unknown Electron manifest')
    require(lines[0] == 'version: ' + version and re.fullmatch(r'\d+\.\d+\.\d+', version)
            and lines[1] == 'files:', 'invalid version or files')
    files = {}
    i = 2
    while i + 2 < len(lines) and lines[i].startswith('  - url: '):
        name = lines[i][9:]
        digest = lines[i+1].removeprefix('    sha512: ')
        size = lines[i+2].removeprefix('    size: ')
        pattern = (rf'Netcatty-{re.escape(version)}-mac-(arm64|x64)\.(zip|dmg)'
                   if reference else rf'Netcatty-{re.escape(version)}-migration-mac-(arm64|x64)\.zip')
        require(name not in files and re.fullmatch(pattern, name)
            and lines[i+1] == '    sha512: ' + digest and len(base64.b64decode(digest, validate=True)) == 64
            and lines[i+2] == '    size: ' + size and size.isdecimal(), 'invalid or duplicate file')
        files[name] = (int(size), digest)
        i += 3
    require(len(lines) == i + 3, 'missing legacy mapping')
    legacy = lines[i].removeprefix('path: ')
    require(legacy in files and legacy.endswith('.zip') and lines[i] == 'path: ' + legacy
            and lines[i+1] == 'sha512: ' + files[legacy][1]
            and re.fullmatch(r"releaseDate: '[0-9T:.Z-]+'", lines[-1]), 'invalid legacy ZIP mapping')
    if not reference:
        expected = [f'Netcatty-{version}-migration-mac-{arch}.zip' for arch in ('x64', 'arm64')]
        require(list(files) == expected and legacy == expected[0], 'wrong migration channel roles')
    return version, files


def media(path, expected):
    with gzip.open(str(path) + '.blockmap') as stream:
        data = json.loads(stream.read(8 << 20))
        require(not stream.read(1), 'oversized blockmap')
    entry, = data['files']
    sizes, checks = entry['sizes'], entry['checksums']
    require(data['version'] == '2' and entry['name'] == 'file' and entry['offset'] == 0
            and len(sizes) == len(checks) and sizes, 'invalid blockmap')
    digest = hashlib.sha512()
    with path.open('rb') as stream:
        for size, check in zip(sizes, checks):
            require(type(size) is int and 0 < size <= 8 << 20, 'invalid block size')
            chunk = stream.read(size)
            actual = hashlib.blake2b(chunk, digest_size=18).digest()
            require(len(chunk) == size and base64.b64encode(actual).decode() == check, 'block mismatch')
            digest.update(chunk)
        require(not stream.read(1), 'incomplete blockmap')
    require((sum(sizes), base64.b64encode(digest.digest()).decode()) == expected, 'manifest mismatch')
    print(path.name, len(sizes), 'blocks', digest.hexdigest(), flush=True)


def unpack(path, dest):
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        require(len(names) == len(set(names)) and APP + '/' + HELPER in names and
                all(n.startswith(APP + '/') and '..' not in n.split('/') and '\\' not in n for n in names)
                and sum(z.file_size for z in archive.infolist()) <= 4 << 30, 'invalid ZIP layout')
        for item in archive.infolist():
            if stat.S_ISLNK(item.external_attr >> 16):
                require(item.file_size <= 4096, 'oversized link')
                target = archive.read(item).decode()
                require(not target.startswith('/') and '..' not in target.split('/'), 'unsafe link')
    subprocess.run(['/usr/bin/ditto', '-xk', path, dest], check=True)
    return dest / APP


def bundle(app, version, arch, rollback=None, *, native=False):
    require(not app.is_symlink(), 'linked application')
    executable = 'Netcatty'
    info = plistlib.loads((app / 'Contents/Info.plist').read_bytes())
    require(info['CFBundleExecutable'] == executable, 'wrong executable')
    native = native or rollback is not None
    require((info.get('NetcattyNativeRuntime') == 'gpui') if native else ('NetcattyNativeRuntime' not in info), 'wrong runtime marker')
    paths = [app / 'Contents/MacOS' / executable, app / HELPER]
    for path in paths:
        require(path.is_file() and path.resolve() == app.resolve() / path.relative_to(app)
                and os.access(path, os.X_OK) and not path.stat().st_mode & 0o6022, 'unsafe executable')
    actual, arches = inspect(app, TEAM, native)
    require(actual == tuple(map(int, version.split('.'))) and arches == {arch}, 'version or architecture mismatch')
    subprocess.run(['codesign', '--verify', '--strict', '-R=' + TEAM, paths[1]], check=True)
    subprocess.run(['spctl', '--assess', '--type', 'execute', app], check=True)
    if rollback:
        backup = app / 'Contents/Resources/rollback.zip'
        require(backup.is_file() and backup.resolve() == app.resolve() / backup.relative_to(app), 'missing rollback')
        compare_backup(backup, rollback)
    elif native:
        backup = app / 'Contents/Resources/rollback.zip'
        require(not backup.exists() and not backup.is_symlink(), 'unexpected native rollback')
    return [hashlib.sha256(p.read_bytes()).hexdigest() for p in paths]


def compare_backup(backup, rollback):
    with backup.open('rb') as a, rollback.open('rb') as b:
        while True:
            chunk = a.read(1 << 20)
            require(chunk == b.read(1 << 20), 'rollback differs from verified Electron ZIP')
            if not chunk:
                break


def check(root, cpu, tmp, previous=None):
    version, files = manifest(root, reference=previous is None)
    arch = 'x86_64' if cpu == 'x64' else cpu
    archive, image = [root / f'Netcatty-{version}-mac-{cpu}.{ext}' for ext in ('zip', 'dmg')]
    rollback = None
    if previous:
        # Unlike Electron builder reference media, GPUI uses direct SHA512
        # entries, not differential blockmaps. The migration URLs are exclusive.
        sys.path.insert(0, str(Path(__file__).with_name('packaging')))
        import mac_package_roles
        for target in ('x64', 'arm64'):
            name = f'Netcatty-{version}-migration-mac-{target}.zip'
            path = root / name
            require(path.is_file(), f'missing release ZIP: {name}')
            with path.open('rb') as stream:
                digest = base64.b64encode(hashlib.file_digest(stream, 'sha512').digest()).decode()
            require((path.stat().st_size, digest) == files[name], 'migration manifest mismatch')
            mac_package_roles.verify(root / f'Netcatty-{version}-mac-{target}.zip', path, target)
        migration = unpack(root / f'Netcatty-{version}-migration-mac-{cpu}.zip', tmp / 'migration')
        rollback = migration / 'Contents/Resources/rollback.zip'
        with rollback.open('rb') as stream:
            require(hashlib.file_digest(stream, 'sha256').hexdigest() == mac_package_roles.ROLLBACK[cpu],
                    'extracted rollback differs from pinned Electron ZIP')
        bundle(migration, version, arch, rollback)
        subprocess.run(['python3', handoff, previous[1], migration], check=True)
    else:
        for path in (archive, image):
            media(path, files[path.name])
    app = unpack(archive, tmp / 'zip')
    binaries = bundle(app, version, arch, native=previous is not None)
    if previous:
        subprocess.run(['python3', handoff, previous[1], app], check=True)
    mount = tmp / 'mount'
    mount.mkdir()
    subprocess.run(['hdiutil', 'verify', image], check=True, stdout=subprocess.DEVNULL)
    subprocess.run(['hdiutil', 'attach', '-readonly', '-nobrowse', '-noautoopen', '-mountpoint', mount, image], check=True)
    try:
        installed = mount / APP
        require(bundle(installed, version, arch, native=previous is not None) == binaries,
                'DMG and ZIP executables differ')
        if previous:
            subprocess.run(['python3', handoff, previous[1], installed], check=True)
    finally:
        subprocess.run(['hdiutil', 'detach', mount], check=True)
    return archive, app


def inventory(app):
    result = {}
    for path in app.rglob('*'):
        mode = path.lstat().st_mode
        if stat.S_ISLNK(mode):
            value = os.readlink(path)
        elif stat.S_ISDIR(mode):
            value = None
        else:
            require(stat.S_ISREG(mode), 'unexpected source entry')
            digest = hashlib.sha256()
            with path.open('rb') as stream:
                for chunk in iter(lambda: stream.read(1 << 20), b''):
                    digest.update(chunk)
            value = digest.digest()
        result[path.relative_to(app)] = (mode, value)
    return result


def select_source(catalog, source, tmp, expected_cpu=None):
    require(source is not None and source.is_dir() and not source.is_symlink(), 'missing source app')
    actual, arches = inspect(source, TEAM, False)
    version = '.'.join(map(str, actual))
    cpu = 'arm64' if arches == {'arm64'} else 'x64' if arches == {'x86_64'} else None
    require(version in REFERENCES and cpu and expected_cpu in (None, cpu), 'unknown source or wrong CPU')
    root = catalog / version
    require(manifest(root, reference=True)[0] == version, 'wrong reference version')
    old = check(root, cpu, tmp)
    require(inventory(source) == inventory(old[1]), 'source differs from official bundle')
    print('Offline source sample matches:', old[0].name)
    return old, cpu


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('electron', type=Path, help='release directory, or catalog root with --source-app')
    parser.add_argument('candidate', type=Path, nargs='?')
    parser.add_argument('--source-app', type=Path, help='isolated copy of the pre-replacement Electron app')
    parser.add_argument('--arch', choices=['arm64', 'x64'], help='required for reference-only checks')
    args = parser.parse_args()
    if not args.source_app and (args.candidate or not args.arch):
        parser.error('candidate requires --source-app; reference-only checks require --arch')
    with tempfile.TemporaryDirectory() as work:
        if args.source_app:
            old, cpu = select_source(args.electron, args.source_app, Path(work) / 'old', args.arch)
        else:
            cpu = args.arch
            old = check(args.electron, cpu, Path(work) / 'old')
        if args.candidate:
            check(args.candidate, cpu, Path(work) / 'new', old)
        print('PASS:', 'offline successor sample' if args.candidate else 'Electron reference only', cpu)
