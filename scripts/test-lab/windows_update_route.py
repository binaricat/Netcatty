"""Offline Electron routing replay. Pass the two Release directories in version order."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile
import zipfile
import zlib

from windows_release_media import PINS, extract, verify


def inspect(version, root, wrappers, tmp):
    stem = f'Netcatty-{version}-win-x64'
    bundle = root / (stem + '.zip')
    verify(bundle, PINS[version][4])
    asar = tmp / version
    config = tmp / 'app-update.yml'
    with zipfile.ZipFile(bundle) as z:
        asar.write_bytes(z.read('resources/app.asar'))
        feed = z.read('resources/app-update.yml')
    if config.exists() and config.read_bytes() != feed:
        raise ValueError('release feeds differ')
    config.write_bytes(feed)
    with asar.open('rb') as stream:
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
    for portable, name in enumerate([stem + '.exe', f'Netcatty-{version}-portable-win-x64.exe']):
        wrapper = wrappers / name
        verify(wrapper, PINS[version][2 + portable])
        # These pinned non-solid NSIS 3 stubs have a raw Deflate Unicode header.
        with wrapper.open('rb') as stream:
            prefix = stream.read(256 * 1024)
        offset = prefix.index(b'\xef\xbe\xad\xdeNullsoftInst') + 28
        decoder = zlib.decompressobj(-15)
        header = decoder.decompress(prefix[offset:], 256 * 1024).decode('utf-16le', 'replace')
        markers = ['PORTABLE_EXECUTABLE_' + suffix for suffix in ('DIR', 'FILE', 'APP_FILENAME')]
        if not decoder.eof or any((key in header) != bool(portable) for key in markers):
            raise ValueError(f'{name}: unexpected launcher markers')
        archive = tmp / 'app.7z'
        extract(wrapper, r'$PLUGINSDIR\app-64.7z', archive)
        extract(archive, r'resources\app.asar', tmp / 'wrapper.asar')
        verify(tmp / 'wrapper.asar', digest)
        extract(archive, r'resources\app-update.yml', tmp / 'wrapper.yml')
        if (tmp / 'wrapper.yml').read_bytes() != feed:
            raise ValueError(f'{name}: feed differs from ZIP')
    print(version, 'launcher markers OK; three identical ASARs:', digest, flush=True)
    return asar


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('v123', type=Path)
    parser.add_argument('v124', type=Path)
    parser.add_argument('--v124-wrappers', type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory)
        first = inspect('1.2.3', args.v123, args.v123, tmp)
        second = inspect('1.2.4', args.v124, args.v124_wrappers or args.v124, tmp)
        subprocess.run(['node', Path(__file__).with_name('windows-update-route.cjs'), first, second,
                        args.v124 / 'latest.yml', tmp / 'app-update.yml'], check=True)
