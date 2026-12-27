"""Linux x86_64 storage lab. Each start returns a fresh private directory."""
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import socket
import subprocess as sp
import sys
import tempfile
import time
import zipfile

os.umask(0o077)
action = sys.argv[1] if len(sys.argv) > 1 else 'start'
if action == 'start':
    root = Path(tempfile.mkdtemp(prefix='nc-storage-', dir='/tmp'))
    (root / '.lab').touch()
    print(root, flush=True)
else:
    root = Path(sys.argv[2])
    if not (re.fullmatch(r'/tmp/nc-storage-[\w-]{8}', str(root)) and
            root.lstat().st_mode == 0o40700 and root.stat().st_uid == os.getuid()
            and (root / '.lab').is_file()):
        sys.exit('Invalid lab directory')
os.chdir(root)
env = dict(HOME=str(root), PATH='/usr/bin:/bin', TMPDIR=str(root))
config = Path('connections.json')


def owned(cwd):
    try:
        return cwd.readlink() == root
    except FileNotFoundError:
        return False


def stop():
    for record in root.glob('*.pid'):
        pid = int(record.read_text())
        cwd = Path(f'/proc/{pid}/cwd')
        if owned(cwd):
            os.kill(pid, 15)
            for _ in range(100):
                if not owned(cwd):
                    break
                time.sleep(.05)
            else:
                sys.exit('Stop timed out')
        record.unlink()


def serve(name, args, **extra):
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        addr = '127.0.0.1:' + str(sock.getsockname()[1])
    proc = sp.Popen([s.replace('ADDR', addr).replace('PORT', addr.split(':')[1]) for s in args], env=env | extra,
                    start_new_session=True, stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    Path(name + '.pid').write_text(str(proc.pid))
    for _ in range(100):
        if proc.poll() is not None:
            break
        try:
            with socket.create_connection(('127.0.0.1', int(addr.split(':')[1])), .2):
                return 'http://' + addr
        except OSError:
            time.sleep(.05)
    raise RuntimeError(name + ' failed to start')


def provision():
    sp.run(['python3', '-m', 'venv', 'venv'], env=env, check=True)
    sp.run(['venv/bin/pip', 'install', '--no-cache-dir', '-q', 'WsgiDAV==4.3.3',
            'cheroot==11.1.2'], env=env, check=True, stdout=sys.stderr)
    release = 'rclone-v1.73.2-linux-amd64'
    sp.run(['curl', '-qfsSL', 'https://downloads.rclone.org/v1.73.2/' + release + '.zip',
            '-o', 'archive'], env=env, check=True)
    archive = Path('archive')
    if hashlib.sha256(archive.read_bytes()).hexdigest() != '00a1d8cb85552b7b07bb0416559b2e78fcf9c6926662a52682d81b5f20c90535':
        sys.exit('Unexpected rclone archive')
    with zipfile.ZipFile(archive) as z:
        Path('rclone').write_bytes(z.read(release + '/rclone'))
    Path('rclone').chmod(0o700)
    archive.unlink()


def start():
    Path('dav').mkdir()
    Path('objects/netcatty').mkdir(parents=True)
    user, password = secrets.token_hex(8), secrets.token_hex(20)
    key, secret = secrets.token_hex(10), secrets.token_hex(20)
    Path('dav.json').write_text(json.dumps({
        'provider_mapping': {'/': str(root / 'dav')},
        'simple_dc': {'user_mapping': {'*': {user: {'password': password}}}},
        'http_authenticator': {'accept_basic': True, 'default_to_digest': False},
        'verbose': 0}))
    dav = serve('dav', ['venv/bin/wsgidav', '--config=dav.json', '--host=127.0.0.1',
                        '--port=PORT'])
    s3 = serve('s3', ['./rclone', 'serve', 's3', str(root / 'objects'), '--addr', 'ADDR',
                      '--config', '/dev/null'], RCLONE_AUTH_KEY=f'"{key},{secret}"')
    config.write_text(json.dumps(dict(webdav=dict(url=dav, username=user, password=password,
        path='/netcatty-vault.json'), s3=dict(endpoint=s3, bucket='netcatty', region='us-east-1',
        accessKeyId=key, secretAccessKey=secret, forcePathStyle=True, objectKey='netcatty-vault.json')), indent=2))


def check(seed):
    data = json.loads(config.read_text())
    d, s = data['webdav'], data['s3']
    for name, url, auth, flags in [
        ('dav', d['url'], d['username'] + ':' + d['password'], []),
        ('s3', s['endpoint'] + '/netcatty', s['accessKeyId'] + ':' + s['secretAccessKey'],
         ['--aws-sigv4', 'aws:amz:us-east-1:s3'])]:
        if not re.fullmatch(r'http://127\.0\.0\.1:\d+(/netcatty)?', url):
            sys.exit('Non-local endpoint')
        cmd = ['curl', '-q', '-sS', '--max-time', '5', url + '/seed.bin']
        fixture = b'Netcatty\0\xff\n'
        if seed:
            Path('seed').write_bytes(fixture)
            sp.run(cmd + flags + ['-f', '-K', '-', '-T', 'seed'], input=b'user = "' + auth.encode() + b'"',
                   env=env, check=True, stdout=sp.DEVNULL)
        status = sp.check_output(cmd + ['-o', '/dev/null', '-w', '%{http_code}'], env=env)
        if status != (b'400' if name == 's3' else b'401') or sp.check_output(cmd + flags + ['-f', '-K', '-'],
                input=b'user = "' + auth.encode() + b'"', env=env) != fixture:
            raise RuntimeError(name + ' authentication or content mismatch: anonymous ' + status.decode())
        print(name, 'anonymous', status.decode(), 'authenticated seed OK', file=sys.stderr)


if action in ('reset', 'stop', 'clean'):
    stop()
if action == 'clean':
    shutil.rmtree(root)
elif action == 'check':
    check(False)
elif action in ('start', 'reset'):
    if action == 'start':
        provision()
    else:
        for folder in ('dav', 'objects'):
            if Path(folder).exists():
                shutil.rmtree(folder)
    try:
        start()
        check(True)
    except BaseException:
        stop()
        raise
elif action != 'stop':
    sys.exit('Expected start, check, reset, stop or clean')
