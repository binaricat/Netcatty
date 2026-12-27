"""Run under an isolated, offline Xvfb session with disposable Electron or synthetic fixtures."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from types import SimpleNamespace

from native_x11 import X11Window


def _crc32c(data: bytes) -> int:
    crc = 0xFFFFFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = (crc >> 1) ^ 0x82F63B78 if (crc & 1) else (crc >> 1)
    return crc ^ 0xFFFFFFFF


def _leveldb_fragment(payload: bytes) -> bytes:
    body = b'\x01' + payload
    c = _crc32c(body)
    masked = (((c >> 15) | ((c << 17) & 0xFFFFFFFF)) + 0xA282EAD8) & 0xFFFFFFFF
    return struct.pack('<IH', masked, len(payload)) + body


def _varint(n: int) -> bytes:
    out = bytearray()
    while n >= 128:
        out.append((n & 0x7F) | 0x80)
        n >>= 7
    out.append(n)
    return bytes(out)


def _encode_ls_value(text: str) -> bytes:
    if all(ord(ch) <= 255 for ch in text):
        return b'\x01' + text.encode('latin1')
    return b'\x00' + text.encode('utf-16-le')


def _write_private(path: Path, data: bytes):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, 'wb') as f:
        f.write(data)


def _mkdir_private(path: Path):
    path.mkdir(parents=True, exist_ok=True)
    path.chmod(0o700)


def _make_synthetic_leveldb(root: Path, mixed: bool):
    _mkdir_private(root)
    _mkdir_private(root / 'Local Storage')
    ldb = root / 'Local Storage/leveldb'
    _mkdir_private(ldb)
    _write_private(ldb / 'LOCK', b'')
    _write_private(ldb / 'CURRENT', b'MANIFEST-000001\n')
    _write_private(
        ldb / 'MANIFEST-000001',
        _leveldb_fragment(b'\x01\x1aleveldb.BytewiseComparator\x02\x02'),
    )
    hosts = [
        dict(id='dev', label='开发', hostname='demo.invalid', group='Fleet/研发', username='', tags=['linux', 'dev'], os='linux', pinned=True),
        dict(id='direct', label='Direct', hostname='direct.invalid', protocol='ssh', username='ops', port=2200, savePassword=False, sshInputCompatibility=False),
        dict(id='screen', label='Display', hostname='screen.invalid', protocol='vnc', vncConfig=dict(enabled=True, port=5901, viewOnly=True)),
        dict(id='via', label='Via', hostname='target.invalid', hostChain=dict(hostIds=['direct', 'dev'])),
        dict(id='console', protocol='serial', hostname='COM10', port=115200, label='Console', username='', os='linux', tags=['serial'],
             serialConfig=dict(path='COM10', baudRate=115200, dataBits=8, parity='none', flowControl='rts/cts', stopBits=1, localEcho=True)),
    ]
    if mixed:
        hosts.append(dict(id='opaque', label='Opaque', hostname='extra.invalid', futureToken='FAKE_EXCLUDED_FIELD'))
    proxies = [dict(id='gateway', label='Gateway', createdAt=1, config=dict(type='socks5', host='proxy.invalid', port=1080))]
    groups = ['Fleet', 'Fleet/研发', 'Empty']
    group_configs = [
        dict(path='Fleet', proxyProfileId='gateway', username='dev', port=2222, charset='utf-8'),
        dict(path='Fleet/研发', order=4, fontSize=15, fontSizeOverride=True),
    ]
    forwards = [
        dict(id='socks', label='Socks', type='dynamic', bindAddress='127.0.0.1', localPort=8000, hostId='via',
             createdAt=8, status='active', autoStart=True, autoReconnect=True, order=3, lastUsedAt=9),
        dict(id='local', label='Local', type='local', bindAddress='127.0.0.1', localPort=8001,
             remoteHost='db.invalid', remotePort=5432, hostId='via', createdAt=8, error='FAKE', status='error'),
    ]
    entries = [
        ('netcatty_theme_v1', 'dark'),
        ('netcatty_term_font_size_v1', '19'),
        ('netcatty_hosts_v1', json.dumps(hosts, ensure_ascii=False)),
        ('netcatty_proxy_profiles_v1', json.dumps(proxies)),
        ('netcatty_groups_v1', json.dumps(groups, ensure_ascii=False)),
        ('netcatty_group_configs_v1', json.dumps(group_configs, ensure_ascii=False)),
        ('netcatty_port_forwarding_v1', json.dumps(forwards)),
        ('netcatty_notes_v1', json.dumps([dict(id='n', title='Title', content='笔记🐈', group='notes', createdAt=1, updatedAt=2)], ensure_ascii=False)),
        ('netcatty_note_groups_v1', '["notes"]'),
        ('netcatty_snippets_v1', json.dumps([dict(id='s', label='status', command='pwd', package='tools')])),
        ('netcatty_snippet_packages_v1', '["tools"]'),
    ]
    batch = bytearray(struct.pack('<QI', 1, len(entries) + 1))
    batch += b'\x01\x07VERSION\x011'
    for name, val in entries:
        key = f'_app://netcatty\0\x01{name}'.encode('utf-8')
        enc = _encode_ls_value(val)
        batch += b'\x01' + _varint(len(key)) + key + _varint(len(enc)) + enc
    _write_private(ldb / '000002.log', _leveldb_fragment(bytes(batch)))
    _write_private(root / 'expected.json', json.dumps(dict(synthetic=True, mixed=mixed)).encode())


def hashes(root):
    return {p.relative_to(root): hashlib.sha256(p.read_bytes()).digest()
            for p in root.rglob('*') if p.is_file()}


def launch(binary, root, name, success, bookmarks=False):
    source = root / 'config/netcatty'
    native = root / 'data/netcatty-gpui'
    before = hashes(source)
    assert before
    env = dict(os.environ, HOME=str(root), XDG_CONFIG_HOME=str(source.parent),
               XDG_DATA_HOME=str(native.parent), XDG_CACHE_HOME=str(root / 'cache'))
    app = subprocess.Popen([binary], env=env)
    try:
        deadline = time.monotonic() + 30
        while app.poll() is None and time.monotonic() < deadline:
            windows = subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(app.pid),
                                      '--name', 'Netcatty'], capture_output=True, text=True).stdout
            if windows and (native / 'vault.json').exists():
                assert success
                time.sleep(3)
                X11Window.request_close(SimpleNamespace(window=windows.splitlines()[0]))
                break
            # Dismiss errors and decline the fixture's forwarding offer.
            subprocess.run(['xdotool', 'key', 'Escape'], check=True)
            time.sleep(.3)
        status = app.wait(timeout=10)
        assert status == (0 if success else 1), (name, status)
        assert hashes(source) == before, name
        if success:
            assert not (native / '.electron-first-window').exists()
            snapshot = json.loads((native / 'vault.json').read_bytes())
            if bookmarks:
                rows = snapshot['payload']['browserBookmarks']
                assert [(r['id'], r['hostId']) for r in rows] == [('team', 'north')]
            else:
                assert (native / 'settings.json').is_file()
                doc = snapshot.get('localStorage') or {}
                hosts = doc.get('netcatty_hosts_v1') if 'netcatty_hosts_v1' in doc else snapshot['payload']['hosts']
                forwards = doc.get('netcatty_port_forwarding_v1') if 'netcatty_port_forwarding_v1' in doc else snapshot['payload']['portForwardingRules']
                assert [row['id'] for row in hosts] == ['dev', 'direct', 'screen', 'via', 'console']
                assert not any(row.get('autoStart') for row in forwards)
        else:
            assert {p.name for p in native.glob('*')} <= {'vault.lock'}
        print(name, status, len(before), 'unchanged source files')
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


def interrupt_publish(binary, root, bookmarks=False):
    source = root / 'config/netcatty'
    before = hashes(source)
    native = root / 'data/netcatty-gpui'
    env = dict(os.environ, HOME=str(root), XDG_CONFIG_HOME=str(source.parent),
               XDG_DATA_HOME=str(native.parent), XDG_CACHE_HOME=str(root / 'cache'))
    # Interrupt the last no-replace rename in the uninstrumented binary.
    step = 1 if bookmarks else 2
    stop_escape = threading.Event()
    def dismiss_prompt():
        while not stop_escape.is_set():
            subprocess.run(['xdotool', 'key', 'Escape'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            stop_escape.wait(0.3)
    dismisser = None
    if not bookmarks:
        dismisser = threading.Thread(target=dismiss_prompt, daemon=True)
        dismisser.start()
    try:
        result = subprocess.run(['strace', '-f', '-o', str(root / 'moves'),
                                 '-e', 'trace=renameat2', '-e', f'inject=renameat2:signal=SIGKILL:error=EINTR:when={step}',
                                 binary], env=env, timeout=30)
    finally:
        stop_escape.set()
        if dismisser:
            dismisser.join(timeout=2)
    assert result.returncode == -9, result.returncode
    pair = json.loads((native / '.electron-first-window').read_bytes())
    assert not (native / 'settings.json').exists()
    assert hashes(source) == before
    if bookmarks:
        token, digest = pair
        staged = native / f'.electron-{uuid.UUID(token)}'
        assert not (native / 'vault.json').exists()
        assert hashlib.sha256(staged.read_bytes()).digest() == bytes(digest)
        print('interrupted before bookmark publication, verified digest')
        return
    prefs = native / f".electron-{uuid.UUID(pair['id'])}.settings"
    for path, key in [(native / 'vault.json', 'vault'), (prefs, 'settings')]:
        assert hashlib.sha256(path.read_bytes()).digest() == bytes(pair[key])
    print('interrupted between vault and settings, verified both digests')


def _copy_private_tree(src: Path, dst: Path):
    shutil.copytree(src, dst)
    for p in [dst, *dst.rglob('*')]:
        p.chmod(0o700 if p.is_dir() else 0o600)


def main(binary, valid, mixed):
    for fixture in (valid, mixed):
        assert (fixture / 'expected.json').is_file()
        assert not any(p.is_symlink() for p in fixture.rglob('*'))
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        root.chmod(0o700)
        _mkdir_private(root / 'config')
        src = root / 'config/netcatty'
        src.symlink_to(valid.resolve())
        launch(binary, root, 'valid-symlink', False)
        src.unlink()
        _copy_private_tree(mixed, src)
        assert src.resolve() == src
        launch(binary, root, 'mixed', False)
        launch(binary, root, 'mixed-retry', False)
        # Keep the same native directory, IndexedDB and all other source files.
        (src / 'Local Storage').rename(root / 'rejected')
        _copy_private_tree(valid / 'Local Storage', src / 'Local Storage')
        interrupt_publish(binary, root)
        launch(binary, root, 'corrected', True)
        launch(binary, root, 'restart', True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        root.chmod(0o700)
        src = root / 'config/netcatty'
        _mkdir_private(root / 'config')
        _mkdir_private(src)
        _write_private(src / 'host-browser-bookmarks.json', json.dumps([
            dict(id='team', title='Docs', url='https://docs.test', hostId='north')]).encode())
        interrupt_publish(binary, root, bookmarks=True)
        for name in ('bookmarks-recovery', 'bookmarks-restart'):
            launch(binary, root, name, True, bookmarks=True)


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == '--synthetic':
        with tempfile.TemporaryDirectory() as synth:
            base = Path(synth).resolve()
            base.chmod(0o700)
            valid, mixed = base / 'valid', base / 'mixed'
            _make_synthetic_leveldb(valid, mixed=False)
            _make_synthetic_leveldb(mixed, mixed=True)
            main(Path(sys.argv[2]), valid, mixed)
    else:
        main(*map(Path, sys.argv[1:]))
