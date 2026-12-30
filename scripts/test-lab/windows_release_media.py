"""Read-only inventory of two pinned Electron releases. Never authorize installation."""
import argparse
import base64
import gzip
import hashlib
import json
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import zipfile


# GitHub release asset SHA-256, in order: latest.yml, blockmap, NSIS, portable, ZIP.
PINS = {
    '1.2.3': (
        '122dc5856b423c12707b2f415fa158eff4f88df7a4f6287e43a61b85d2379962',
        'd1068e81276093d895641b90a7954552f6ceae3b74bbc690dacaf101cf1a5b65',
        '7b1c1e75aa08aea22831f7e2028cfe31a2bb48d1a65f5f9feee37c95fdd9e170',
        '2e198f566321d69dd5a234bec27dd20598113d98e1c66b3f875222522cf45810',
        'cb2cf0fea8d631d1061ffba0cf6c79423d6456dc9efa045cdbca1a1fff97009d'),
    '1.2.4': (
        '32c62502e40876782d0a8618d41fef3f7a8bb6e1c7ba951b3be5888ea995ea80',
        'ab11f1b3b91d60fe6cb472f8d3037edb0c2980776a44e81ff2f467ab137f0381',
        '37b5803b8d61c49509c0cec05f8fd06e1e6998c595de33e1adc899f26868f7f9',
        '6eeae48d33223e6c09173cfe5c1b75ce4abafd112e6948e44ea28ff47f10052b',
        '23f24a85817cb9d9515c06f8bbe1bf9ee20e9da8f3031f924e5ffb80d0664c01'),
}


def verify(path, expected):
    with path.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != expected:
            raise ValueError(f'{path.name}: Release SHA-256 mismatch')


def machine(path):
    with path.open('rb') as stream:
        header = stream.read(64)
        if len(header) != 64 or header[:2] != b'MZ':
            raise ValueError('bad DOS header')
        stream.seek(struct.unpack_from('<I', header, 60)[0])
        if stream.read(4) != b'PE\0\0':
            raise ValueError('bad PE signature')
        return struct.unpack('<H', stream.read(2))[0]


def signature(path):
    # Only called on pinned historical files. No install, trust-store changes or signing.
    import os
    return subprocess.check_output([
        'powershell.exe', '-NoProfile', '-NonInteractive', '-Command',
        '$ErrorActionPreference="Stop"; (Get-AuthenticodeSignature -LiteralPath $env:NC_MEDIA).Status.ToString()'
    ], env={**os.environ, 'NC_MEDIA': str(path.resolve())}, text=True).strip()


def extract(archive, member, output):
    with output.open('wb') as stream:
        subprocess.run(['7z', 'x', '-so', '-spd', str(archive.resolve()), member],
                       stdout=stream, check=True)


def audit(root, version, arch, wrappers):
    if arch != 'x64':
        raise ValueError('no official Windows ARM64 media or feed; no x64 fallback')
    stem = f'Netcatty-{version}-win-x64'
    setup = wrappers / (stem + '.exe')
    portable = wrappers / f'Netcatty-{version}-portable-win-x64.exe'
    manifest, blocks, bundle = root / 'latest.yml', root / (setup.name + '.blockmap'), root / (stem + '.zip')
    for path, pin in zip((manifest, blocks, setup, portable, bundle), PINS[version], strict=True):
        verify(path, pin)
    with setup.open('rb') as stream:
        digest = base64.b64encode(hashlib.file_digest(stream, 'sha512').digest()).decode()
    size = setup.stat().st_size
    if manifest.read_text(encoding='utf8').splitlines()[:7] != [
        f'version: {version}', 'files:', f'  - url: {setup.name}', f'    sha512: {digest}',
        f'    size: {size}', f'path: {setup.name}', f'sha512: {digest}'
    ]:
        raise ValueError('NSIS manifest mismatch')
    with gzip.open(blocks) as stream:
        mapping = json.load(stream)
    entry, = mapping['files']
    if entry['offset'] != 0 or sum(entry['sizes']) != size or len(entry['sizes']) != len(entry['checksums']):
        raise ValueError('blockmap coverage mismatch')
    print(version, 'Release pins OK; NSIS only:', size, digest)
    with tempfile.TemporaryDirectory() as tmp:
        inner = Path(tmp) / 'Netcatty.exe'
        archive = Path(tmp) / 'app.7z'
        config = Path(tmp) / 'app-update.yml'
        with zipfile.ZipFile(bundle) as z:
            with z.open('Netcatty.exe') as src, inner.open('wb') as dst:
                shutil.copyfileobj(src, dst)
            feed = z.read('resources/app-update.yml')
        with inner.open('rb') as stream:
            payload = hashlib.file_digest(stream, 'sha256').hexdigest()
        print('ZIP inner', payload, signature(inner), 'feed:', feed.decode().splitlines())
        for path in (setup, portable):
            listing = subprocess.check_output(['7z', 'l', '-slt', str(path.resolve())])
            if (b'Uninstall Netcatty.exe' in listing) != (path == setup):
                raise ValueError('unexpected launcher layout')
            extract(path, r'$PLUGINSDIR\app-64.7z', archive)
            extract(archive, r'resources\app-update.yml', config)
            if config.read_bytes() != feed:
                raise ValueError('embedded update feed differs from ZIP')
            extract(archive, 'Netcatty.exe', inner)
            verify(inner, payload)
            if machine(inner) != 0x8664:
                raise ValueError('wrong inner PE architecture')
            print(path.name, f'stub={machine(path):#06x}', signature(path), 'inner=x64 and feed match ZIP')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('version', choices=PINS)
    parser.add_argument('root', type=Path)
    parser.add_argument('--wrappers', type=Path, help='read both EXEs from a separate cache')
    parser.add_argument('--arch', choices=['x64', 'arm64'], required=True)
    args = parser.parse_args()
    try:
        audit(args.root, args.version, args.arch, args.wrappers or args.root)
    except (OSError, ValueError, subprocess.CalledProcessError, zipfile.BadZipFile) as error:
        parser.exit(2, f'BLOCKED: {error}\n')
    parser.exit(3, 'BLOCKED: historical media only; no trusted GPUI publisher approval\n')
