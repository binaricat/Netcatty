"""Read-only preflight for a staged successor to the signed Electron release."""
import argparse
import os
import plistlib
import re
import subprocess
from pathlib import Path


def check_shipit(app, arch, *, native=False):
    framework = app / 'Contents/Frameworks/Squirrel.framework'
    helper = framework / 'Versions/A/Resources/ShipIt'
    if not helper.is_file() or not os.access(helper, os.X_OK):
        raise ValueError('missing executable ShipIt launch entry')
    if (helper.resolve() != app.resolve() / helper.relative_to(app) or
            (framework / 'Resources/ShipIt').resolve() != helper.resolve() or
            (framework / 'Versions/Current/Resources/ShipIt').resolve() != helper.resolve()):
        raise ValueError('ShipIt aliases do not resolve inside the bundle')
    # In optimized Rust the short argument comparison may be split between
    # instructions. Identify the native protected adoption path by its full diagnostic.
    # The packaging job also compares the embedded pinned rescue archive.
    marker = (b'No signed compatibility rescue ZIP; keep both profiles'
              if native else b'___launch___')
    if marker not in helper.read_bytes():
        raise ValueError('missing ShipIt launch marker')
    subprocess.run(['lipo', helper, '-verify_arch', *sorted(arch)], check=True)
    subprocess.run(['codesign', '--verify', '--strict', '-R=anchor apple generic and '
                    'certificate leaf[subject.OU] = H7WS5L2ML4', helper], check=True)


def is_native(app, info):
    # Squirrel.Mac compares CFBundleExecutable with the default installed
    # basename, even when the ZIP's top-level directory is Netcatty.app.
    if info.get('CFBundleExecutable') != 'Netcatty':
        raise ValueError('Squirrel-compatible executable must be Netcatty')
    legacy = [app / 'Contents/Resources/app.asar', app / 'Contents/Resources/app.asar.unpacked',
              app / 'Contents/Frameworks/Electron Framework.framework']
    if info.get('NetcattyNativeRuntime') == 'gpui':
        if any(path.exists() or path.is_symlink() for path in legacy):
            raise ValueError('native bundle contains Electron runtime')
        return True
    if 'NetcattyNativeRuntime' in info or not legacy[0].is_file() or legacy[0].is_symlink():
        raise ValueError('missing or invalid native runtime identity')
    return False


def inspect(app, requirement, native=None):
    subprocess.run(['codesign', '--verify', '--deep', '--strict', '-R=' + requirement, app], check=True)
    with (app / 'Contents/Info.plist').open('rb') as stream:
        info = plistlib.load(stream)
    if (app.name, info['CFBundleName'], info['CFBundleIdentifier']) != (
            'Netcatty.app', 'Netcatty', 'com.netcatty.app'):
        raise ValueError('unexpected application identity')
    version = info['CFBundleShortVersionString']
    if not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', version):
        raise ValueError('expected stable version')
    kind = is_native(app, info)
    if native is not None and kind != native:
        raise ValueError('unexpected Electron/native bundle identity')
    binary = app / 'Contents/MacOS/Netcatty'
    if not binary.is_file() or binary.is_symlink() or not os.access(binary, os.X_OK):
        raise ValueError('missing canonical Netcatty executable')
    arch = subprocess.check_output(['lipo', '-archs', binary], text=True).split()
    check_shipit(app, arch, native=kind)
    return tuple(map(int, version.split('.'))), set(arch)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('release', type=Path)
    parser.add_argument('candidate', type=Path, nargs='?')
    args = parser.parse_args()
    old, arch = inspect(args.release, 'anchor apple generic and certificate leaf[subject.OU] = H7WS5L2ML4 '
                        'and certificate leaf[field.1.2.840.113635.100.6.1.13] exists', False)
    if old not in ((1, 2, 3), (1, 2, 4)):
        raise ValueError('expected v1.2.3 or v1.2.4')
    result = subprocess.run(['codesign', '-d', '-r-', args.release], check=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    requirement = next(line.split(' => ', 1)[1] for line in result.stdout.splitlines()
                       if line.startswith('designated => '))
    print(old, sorted(arch), requirement)
    if args.candidate:
        new, supported = inspect(args.candidate, requirement, True)
        if new <= old or not arch <= supported:
            raise ValueError('candidate must upgrade this version and support its architecture')
        print(new, sorted(supported))


if __name__ == '__main__':
    main()
