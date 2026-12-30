import errno
import mmap
import os
import pwd
import subprocess
import sys
import tempfile
from pathlib import Path

port = os.open('/dev/ttyS1', os.O_RDWR)
secret = Path('/run/password').read_bytes().strip()
cert = subprocess.check_output(['openssl', 'x509', '-in', '/etc/xrdp/cert.pem', '-noout', '-fingerprint', '-sha256']).strip()
lab = pwd.getpwnam('lab')
os.setgroups([])
os.setgid(lab.pw_gid)
os.setuid(lab.pw_uid)
base = Path(lab.pw_dir) / 'thinclient_drives'
held = {}
open_flags = []


def capture(event, args):
    if event == 'open' and isinstance(args[0], str) and args[0].endswith('/reply.txt'):
        open_flags.append(hex(args[2]))


sys.addaudithook(capture)


def direct_read(fd):
    with mmap.mmap(-1, 4096) as buf:
        count = os.preadv(fd, [buf], 0)
        return buf[:count]


def probe(action, drive):
    folder = base / drive
    if base.is_mount():
        for entry in base.iterdir():
            if entry.name.startswith(drive + ' on '):
                folder = entry
    seed = folder / 'seed.txt'
    if action == 'after':
        if drive not in held:
            return 'not-held'
        fd = held.pop(drive)
        try:
            result = f'old-read={len(direct_read(fd))}'
        except OSError as exc:
            result = f'old-read={errno.errorcode[exc.errno]}'
        finally:
            os.close(fd)
        try:
            with seed.open('rb'):
                return result + ' new-open=opened'
        except OSError as exc:
            return result + ' new-open=' + errno.errorcode[exc.errno]
    if not base.is_mount():
        return 'not-mounted'
    if action == 'hold':
        if drive in held:
            return 'already-held'
        fd = os.open(seed, os.O_RDONLY | os.O_DIRECT)
        try:
            if direct_read(fd) != {'NCRW': b'rw-seed\n', 'NCRO': b'ro-seed\n'}[drive]:
                return 'seed-mismatch'
            held[drive] = fd
            return 'held-direct'
        finally:
            if drive not in held:
                os.close(fd)
    if action in ('write', 'trace-write'):
        with (folder / 'reply.txt').open('xb') as f:
            f.write(b'guest-ok\n')
        return 'created'
    return 'unknown'


for line in os.fdopen(port, 'rb'):
    cmd = line.strip()
    if cmd == b'password':
        answer = secret
    elif cmd == b'cert':
        answer = cert
    elif cmd == b'baseline':
        open_flags.clear()
        try:
            with tempfile.TemporaryDirectory(dir=lab.pw_dir) as tmp:
                target = Path(tmp) / 'reply.txt'
                with target.open('xb') as f:
                    f.write(b'guest-ok\n')
                answer = b'guest-local verified' if target.read_bytes() == b'guest-ok\n' else b'mismatch'
                answer += b' flags=' + open_flags[0].encode()
        except OSError as exc:
            answer = errno.errorcode[exc.errno].encode()
    elif cmd in (b'status', b'drives'):
        answer = b'unmounted'
        try:
            if base.is_mount():
                names = os.listdir(base)
                visible = [d for d in ('NCRW', 'NCRO')
                           if any(n == d or n.startswith(d + ' on ') for n in names)]
                answer = b'mounted'
                if cmd == b'drives':
                    answer += b' drives=' + (','.join(visible) or 'none').encode()
        except OSError as exc:
            answer = errno.errorcode[exc.errno].encode()
    else:
        action, _, drive = cmd.decode('ascii', 'replace').partition(' ')
        open_flags.clear()
        try:
            answer = probe(action, drive).encode() if drive in ('NCRW', 'NCRO') else b'unknown'
        except OSError as exc:
            answer = errno.errorcode[exc.errno].encode()
        if action == 'trace-write':
            flags = open_flags[-1] if open_flags else 'not-attempted'
            answer = f'guest-open flags={flags} result='.encode() + answer
    os.write(port, answer + b'\n')
