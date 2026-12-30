"""Reject new loader requirements in Linux payloads, including bundled libraries."""
from pathlib import Path
import os
import re
import subprocess
import sys

root = Path(sys.argv[1])
for required in ('netcatty', 'netcatty-legacy-relauncher'):
    with (root / required).open('rb') as stream:
        if stream.read(4) != b'\x7fELF':
            sys.exit(f'{required}: expected native ELF')

errors = []
for path in sorted(root.rglob('*')):
    if not path.is_file():
        continue
    with path.open('rb') as stream:
        if stream.read(4) != b'\x7fELF':
            continue
    versions = subprocess.check_output(['readelf', '-WV', path], text=True,
                                       env=dict(os.environ, LC_ALL='C'))
    needs = versions.partition('Version needs section')[2]
    for name, flags in re.findall(r'Name: GLIBC_(\S+)\s+Flags: (\S+)', needs):
        # The loader permits a missing weak version node, not merely a WEAK symbol.
        if flags == 'WEAK' or (re.fullmatch(r'\d+(?:\.\d+)+', name)
                               and tuple(map(int, name.split('.'))) <= (2, 28)):
            continue
        # MoshCatty 0.1.8 is a separately distributed, optional process.
        if path.relative_to(root).as_posix() == 'resources/mosh/linux-arm64/mosh-client' and name == '2.30':
            print('Optional arm64 Mosh requires glibc 2.30')
            continue
        errors.append(f'{path}: GLIBC_{name} exceeds glibc 2.28')
if errors:
    sys.exit('\n'.join(errors))
