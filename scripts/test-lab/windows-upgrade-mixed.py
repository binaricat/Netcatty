"""Windows interactive desktop, Python + pywin32, Node 22. Use unpacked releases:
python windows-upgrade-mixed.py ELECTRON_EXE NATIVE_EXE NEW_DIRECTORY [--baseline]
Run separately for 1.2.3 and 1.2.4. Never point at a real profile.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import time

import win32gui
import win32process


def fixture(mode, port, marker):
    def host(name, **fields):
        return dict(id=name, label=name, hostname='127.0.0.1', username='fixture',
                    port=port, protocol='ssh', tags=['qa'], os='linux', createdAt=123, **fields)

    def rule(name, target, local, auto=False):
        return dict(id=name, label=name, type='local', hostId=target, localPort=local,
                    bindAddress='127.0.0.1', remoteHost='127.0.0.1', remotePort=8090, createdAt=123,
                    autoStart=auto, autoReconnect=auto)

    proxy = dict(type='socks5', host='127.0.0.1', port=port)
    rows = dict(hosts=[host('plain', group='Good'), host('saved', proxyProfileId='gw')],
                groups=['Good'], group_configs=[dict(path='Good', username='ops', port=2222, order=1000)],
                proxy_profiles=[dict(id='gw', label='Gateway', createdAt=123, config=proxy)],
                port_forwarding=[rule('good', 'plain', 18351)])
    if mode == 'single':
        rows['hosts'].append(host('inline', proxyConfig={'type': 'unknown'}))
    if mode in ('clean', 'single'):
        return rows
    command = dict(type='command', host='', port=0,
                   command=f'cmd.exe /c echo %h > "{marker}"')
    rows['hosts'] += [host('command', proxyConfig=command), host('highlight', keywordHighlightEnabled=False)]
    if mode == '5063':
        return rows
    rows['hosts'] += [host('future', futureColor='blue'), host('typed', keywordHighlightEnabled='no'),
                      dict(host('broken', futureColor='amber'), port={'bad': 1}), host('inline', proxyConfig={'type': 'unknown'}),
                      host('via', proxyProfileId='bad'), host('child', group='Bad/Sub'),
                      host('jump', hostChain={'hostIds': ['inline']})]
    rows['groups'] += ['Bad', 'Bad/Sub']
    rows['group_configs'].append(dict(path='Bad', proxyProfileId='bad', order=2000))
    rows['proxy_profiles'].append(dict(id='bad', label='Bad', createdAt=123, config=dict(proxy, port='oops')))
    rows['port_forwarding'] += [rule('unsafe', 'via', 18352, True), rule('invalid', 'plain', 'oops'),
                                rule('inherited', 'child', 18353), rule('chained', 'jump', 18354)]
    if mode == 'repaired':
        # Independent positive control. Never replace the mixed profile's source.
        hosts = {h['id']: h for h in rows['hosts']}
        hosts['typed']['keywordHighlightEnabled'] = True
        hosts['broken']['port'] = port
        hosts['inline']['proxyConfig'] = proxy
        rows['proxy_profiles'][1]['config'] = proxy
        rows['port_forwarding'][1] = rule('unsafe', 'via', 18352)
        rows['port_forwarding'][2]['localPort'] = 18355
    return rows


def seed(exe, root, mode, rows):
    data = root / 'data'
    data.mkdir(parents=True)
    (data / 'auto-update-pref.json').write_text('{"enabled":false}')
    with (root / 'electron.log').open('wb') as log:
        proc = subprocess.Popen([exe, '--remote-debugging-address=127.0.0.1', '--remote-debugging-port=0'],
                                cwd=exe.parent, env=dict(os.environ, PORTABLE_EXECUTABLE_DIR=str(root)),
                                stdout=log, stderr=log)
        try:
            active = data / 'DevToolsActivePort'
            deadline = time.monotonic() + 60
            while not active.exists() and proc.poll() is None and time.monotonic() < deadline:
                time.sleep(.2)
            port = active.read_text().splitlines()[0]
            subprocess.run(['node', Path(__file__).with_name('windows-upgrade-source.mjs').resolve(), port, mode],
                           cwd=root, input=json.dumps(rows).encode(), check=True, timeout=90)
            code = proc.wait(timeout=60)
            assert code == 0, code
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait()
    rows.update(json.loads((root / 'expected.json').read_bytes()))
    assert (data / 'Local Storage/leveldb/CURRENT').is_file()
    if mode == 'locked':
        assert json.loads((data / 'app-lock-settings.json').read_bytes())['enabled']


def hashes(data):
    return {str(p.relative_to(data)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in data.rglob('*') if p.is_file() and 'netcatty-gpui' not in p.relative_to(data).parts}


def windows(proc):
    found = {}

    def visit(hwnd, _):
        if win32process.GetWindowThreadProcessId(hwnd)[1] == proc.pid and win32gui.IsWindowVisible(hwnd):
            title = win32gui.GetWindowText(hwnd)
            if title:
                found[hwnd] = title

    win32gui.EnumWindows(visit, None)
    assert proc.poll() is None, proc.returncode
    return found


def verify(dest, rows, partial):
    raw_vault = (dest / 'vault.json').read_bytes()
    assert all(f'synthetic-{name}-only'.encode() not in raw_vault for name in ('plain', 'via', 'broken'))
    vault = json.loads(raw_vault)
    store = vault['localStorage']
    expected_ids = {row['id'] for row in rows['hosts']}
    unsafe = {'broken', 'inline', 'via', 'child', 'jump'} & expected_ids if partial else set()
    assert sorted(vault.get('manualRecoveryIds', [])) == sorted(unsafe)
    manual = vault.get('manualForwardIds', [])
    # Keep the original hostId and flags in the payload. Only the unsafe
    # auto-start rule needs a separate local execution restriction.
    assert manual == (['unsafe'] if 'via' in unsafe else []), manual
    assert (dest / 'settings.json').is_file()
    result = {'manualForwardIds': manual}
    for key, expected in rows.items():
        raw = store[f'netcatty_{key}_v1']
        actual = json.loads(raw) if isinstance(raw, str) else raw
        if key == 'groups':
            assert sorted(actual) == sorted(expected)
            result[key] = actual
            continue
        field = 'path' if key == 'group_configs' else 'id'
        by_id = {item[field]: item for item in actual}
        assert len(by_id) == len(actual) == len(expected), key
        if key == 'hosts':
            print('persisted IDs:', sorted(by_id), 'manual forwards:', manual, flush=True)
        for item in expected:
            name = item[field]
            saved = by_id[name]
            for k, value in item.items():
                if k == 'password':
                    assert saved[k].startswith('enc:gpui:v1:')
                else:
                    assert type(saved[k]) is type(value) and saved[k] == value, (key, name, k)
        result[key] = actual
    return result


def submit(hwnd, text):
    for ch in text:
        win32gui.PostMessage(hwnd, 0x102, ord(ch), 1)
    win32gui.PostMessage(hwnd, 0x100, 13, 0x001c0001)
    win32gui.PostMessage(hwnd, 0x101, 13, 0xc01c0001)


def launch(exe, root, mode, rows, baseline):
    data = root / 'data'
    dest = data / 'netcatty-gpui'
    assert (exe.parent / 'resources/netcatty-package').is_file()
    assert (data / 'Local Storage/leveldb/CURRENT').is_file()
    before = hashes(data)
    proc = subprocess.Popen([exe], cwd=exe.parent, env=dict(os.environ, PORTABLE_EXECUTABLE_DIR=str(root)))
    try:
        deadline = time.monotonic() + 45
        while not windows(proc) and time.monotonic() < deadline:
            time.sleep(.2)
        time.sleep(3)
        visible = windows(proc)
        print(mode, proc.pid, visible, len(before), flush=True)
        assert len(visible) == 1, visible
        title = next(iter(visible.values()))
        partial = mode in ('single', 'mixed', 'locked')
        if baseline and (partial or mode == '5063'):
            assert title == 'Netcatty' and {p.name for p in dest.iterdir()} <= {'vault.lock'}
            return
        if mode == 'locked':
            assert title == 'Netcatty' and not (dest / 'vault.json').exists()
            hwnd = next(iter(visible))
            submit(hwnd, 'incorrect')
            time.sleep(4)
            assert windows(proc) == visible and not (dest / 'vault.json').exists()
            assert not (dest / 'settings.json').exists()
            submit(hwnd, 'fixtureonly')
            deadline = time.monotonic() + 45
            while 'Vaults' not in windows(proc).values() and time.monotonic() < deadline:
                time.sleep(.25)
            assert list(windows(proc).values()) == ['Vaults']
            settings = json.loads((dest / 'settings.json').read_bytes())
            lock = json.loads((data / 'app-lock-settings.json').read_bytes())
            assert settings['settings']['appLockEnabled'] and settings['appLockVerifier'] == lock['passwordVerifier']
        else:
            assert title == 'Vaults', title
        assert not (dest / '.electron-first-window').exists()
        return verify(dest, rows, partial)
    finally:
        if proc.poll() is None:
            for handle in windows(proc):
                win32gui.PostMessage(handle, 16, 0, 0)
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.terminate()
                proc.wait()
        assert hashes(data) == before, 'Electron source changed'


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('electron', type=Path)
    parser.add_argument('native', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--baseline', action='store_true', help='expect main before partial import support')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir()
    marker = output / 'executed.txt'
    with socket.socket() as trap:
        trap.bind(('127.0.0.1', 0))
        trap.listen()
        trap.settimeout(.25)
        modes = ['clean', '5063', 'single', 'mixed']
        if not args.baseline:
            modes += ['repaired', 'locked']
        for mode in modes:
            root = output / mode
            rows = fixture(mode, trap.getsockname()[1], marker)
            seed(args.electron.resolve(), root, mode, rows)
            first = launch(args.native.resolve(), root, mode, rows, args.baseline)
            if first and mode != 'locked':
                assert first == launch(args.native.resolve(), root, mode, rows, False)
            assert not marker.exists(), 'ProxyCommand ran'
            try:
                trap.accept()
            except TimeoutError:
                continue
            raise AssertionError('Unexpected loopback connection')
