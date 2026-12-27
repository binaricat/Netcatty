#!/usr/bin/env python3
"""Offline inspection only. Never invoke the package, its runtime or its hooks."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile

import yaml


def require(condition, message):
    if not condition:
        raise ValueError(message)


def output(*args):
    return sp.check_output(args, text=True)


def verify(path, assets):
    asset = assets[path.name]
    with path.open('rb') as stream:
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
    require(asset['size'] == path.stat().st_size and asset['digest'] == 'sha256:' + digest,
            'GitHub asset mismatch: ' + path.name)


def check_manifest(release, manifest, package):
    data = json.loads(release.read_text())
    assets = {item['name']: item for item in data['assets']}
    verify(manifest, assets)
    verify(package, assets)
    spec = yaml.safe_load(manifest.read_bytes())
    version = spec['version']
    require(data['tag_name'] == 'v' + version, 'tag mismatch')
    arm = manifest.name == 'latest-linux-arm64.yml'
    require(arm or manifest.name == 'latest-linux.yml', 'unexpected manifest')
    suffixes = (['arm64.AppImage', 'arm64.deb', 'aarch64.rpm', 'aarch64.pacman'] if arm else
                ['x86_64.AppImage', 'amd64.deb', 'x86_64.rpm', 'x64.pacman'])
    expected = ['Netcatty-' + version + '-linux-' + suffix for suffix in suffixes]
    files = {item['url']: item for item in spec['files']}
    require(len(spec['files']) == 4 and set(files) == set(expected) <= assets.keys(), 'manifest coverage')
    require(spec['path'] == expected[0] and spec['sha512'] == files[expected[0]]['sha512'], 'default path')
    entry = files[package.name]
    with package.open('rb') as stream:
        digest = hashlib.file_digest(stream, 'sha512').digest()
    require(entry['size'] == package.stat().st_size and base64.b64encode(digest).decode() == entry['sha512'],
            'updater digest mismatch')
    return version, arm, [name for name in assets if name.startswith(package.name + '.')]


def appimage(path, report):
    with path.open('rb') as stream:
        header = stream.read(2 ** 20)
        require(header[8:11] == b'AI\x02', 'not a type 2 AppImage')
        offsets = [m.start() for m in re.finditer(b'hsqs', header) if header[m.start()+28:m.start()+32] == b'\x04\0\0\0']
        require(len(offsets) == 1, 'ambiguous squashfs offset')
        for name, offset, size in re.findall(r'\s(\.sha256_sig|\.sig_key|\.upd_info)\s+PROGBITS\s+\w+\s+(\w+)\s+(\w+)', output('readelf', '-SW', path)):
            stream.seek(int(offset, 16))
            report[name] = any(stream.read(int(size, 16)))
    cmd = ['unsquashfs', '-processors', '1', '-o', str(offsets[0])]
    listing = output(*cmd, '-lln', path)
    launcher = output(*cmd, '-cat', path, 'AppRun')
    report['launcher'] = [line.strip() for line in launcher.splitlines() if line.startswith(('BIN=', 'if [ $HAVE_NO_SANDBOX', '  NO_SANDBOX='))]
    report['download_mode'] = oct(path.stat().st_mode & 0o777)
    return listing, output(*cmd, '-cat', path, 'netcatty.desktop'), [*cmd, '-cat', path, 'netcatty']


def distribution(path, report):
    binary = 'opt/Netcatty/netcatty'
    desktop = 'usr/share/applications/netcatty.desktop'
    if path.suffix == '.deb':
        report['metadata'] = output('dpkg-deb', '-f', path, 'Package', 'Version', 'Architecture', 'Depends')
        report['ar_members'] = output('ar', 't', path).splitlines()
        hooks = output('dpkg-deb', '--info', path, 'postinst')
        listing = output('dpkg-deb', '-c', path)
        cat = ['dpkg-deb', '--fsys-tarfile', path]
        with sp.Popen(cat, stdout=sp.PIPE) as proc:
            text = sp.check_output(['tar', '-xOf', '-', './'+desktop], stdin=proc.stdout, text=True)
            require(proc.wait() == 0, 'deb payload failed')
        binary_cmd = ['dpkg-deb', '--fsys-tarfile', path]
    else:
        listing = output('bsdtar', '--numeric-owner', '-tvf', path)
        ownership = {}
        for line in listing.splitlines():
            mode, _, uid, gid, _, _, _, _, name = line.split(maxsplit=8)
            name = name.removeprefix('./').rstrip('/')
            require(name not in ownership and not name.startswith('/') and '..' not in name.split('/'),
                    'duplicate or unsafe package path')
            ownership[name] = [mode, uid, gid]
        report['ownership'] = ownership
        report['desktop_file'] = 'usr/share/applications/netcatty.desktop'
        def member(name):
            matches = [line.split()[-1] for line in listing.splitlines() if line.split()[-1] in (name, './'+name)]
            require(len(matches) == 1, 'missing or duplicate: '+name)
            return matches[0]
        text = output('bsdtar', '-xOf', path, member(desktop))
        binary_cmd = ['bsdtar', '-xOf', path, member(binary)]
        if path.suffix == '.rpm':
            report['metadata'] = output('rpm', '-qp', '--qf', '%{NAME} %{VERSION}-%{RELEASE} %{ARCH}', path)
            report['requires'] = output('rpm', '-qpR', path).splitlines()
            report['rpm_checks'] = output('rpmkeys', '-Kv', path).splitlines()[1:]
            hooks = output('rpm', '-qp', '--scripts', path)
            report['triggers'] = output('rpm', '-qp', '--triggers', path)
            report['file_triggers'] = output('rpm', '-qp', '--filetriggers', path)
            report['rpm_owners'] = sorted(output('rpm', '-qp', '--qf',
                '[%{FILENAMES} %{FILEUSERNAME}:%{FILEGROUPNAME} %{FILEFLAGS:fflags}\\n]', path).splitlines())
        else:
            info = output('bsdtar', '-xOf', path, member('.PKGINFO'))
            report['metadata'] = '\n'.join(line for line in info.splitlines() if line.startswith(('pkgname ', 'pkgver ', 'arch ', 'depend ')))
            hooks = output('bsdtar', '-xOf', path, member('.INSTALL')) if '.INSTALL' in listing else ''
            report['package_info'] = [line for line in info.splitlines() if line.startswith(
                ('depend ', 'optdepend ', 'provides ', 'conflict ', 'replaces ', 'backup '))]
        report['scripts'] = hooks
        report['desktop_content'] = text
    report['hook_lines'] = [line.strip() for line in hooks.splitlines() if 'chmod 4755' in line or 'ln -sf' in line]
    return listing, text, binary_cmd


def inspect(package, release, manifest):
    version, arm, sidecars = check_manifest(release, manifest, package)
    report = {'package': package.name, 'sidecars': sidecars}
    listing, text, cmd = (appimage if package.suffix == '.AppImage' else distribution)(package, report)
    report['entries'] = [line for line in listing.splitlines() if re.search(r'/(AppRun|netcatty|chrome-sandbox|netcatty.desktop)$', line)]
    report['desktop'] = [line for line in text.splitlines() if line.startswith(('Name=', 'Exec=', 'MimeType=', 'X-AppImage-Version='))]
    require(version in report.get('metadata', text) and 'Exec=' in text, 'version or launcher missing')
    with tempfile.NamedTemporaryFile() as binary:
        if package.suffix == '.deb':
            with sp.Popen(cmd, stdout=sp.PIPE) as proc:
                sp.run(['tar', '-xOf', '-', './opt/Netcatty/netcatty'], stdin=proc.stdout, stdout=binary, check=True)
                require(proc.wait() == 0, 'deb binary failed')
        else:
            sp.run(cmd, stdout=binary, check=True)
        binary.seek(0)
        header = binary.read(20)
        require(header[:6] == b'\x7fELF\x02\x01' and int.from_bytes(header[18:20], 'little') == (183 if arm else 62), 'ELF machine mismatch')
        report['needed'] = re.findall(r'NEEDED.*?\[(.*?)\]', output('readelf', '-d', binary.name))
    print(json.dumps(report, ensure_ascii=False))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('package', 'release', 'manifest'):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    require(os.geteuid() != 0, 'run as an unprivileged test user')
    with tempfile.TemporaryDirectory() as home:
        os.environ.update(HOME=home, LC_ALL='C', XDG_CONFIG_HOME=home, XDG_CACHE_HOME=home)
        inspect(args.package, args.release, args.manifest)
