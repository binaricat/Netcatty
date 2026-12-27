"""Dedicated idle Mac only. Pass a ui-tests app and the compiled pane-drag-macos.m helper."""
import fcntl
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time


def exercise(binary, helper, root, top, bottom, ordinary):
    subprocess.run([helper], check=True)
    subprocess.run(['grep', '-aq', 'NETCATTY_UI_TEST_PROFILE', binary], check=True)
    for server in (top, bottom):
        server.bind(('127.0.0.1', 0))
        server.listen()
        server.settimeout(10)
    host = dict(id='project', label='Saved', protocol='telnet', hostname='127.0.0.1',
                port=bottom.getsockname()[1], username='', tags=[])
    tab = dict(tabId='pair', protocol='telnet', hostId='project', title='Pair', address='127.0.0.1')
    panes = {sid: dict(tab, tabId=sid, selectedPort=server.getsockname()[1])
             for sid, server in [('override', top), ('saved', bottom)]}
    leaves = [dict(type='pane', id='leaf-'+sid, sessionId=sid) for sid in panes]
    layout = dict(type='split', id='layout', direction='vertical', sizes=[.5, .5], children=leaves)
    pair = dict(root=layout, viewMode='split', explicitWorkspace=True, focusedSessionId='override', panes=panes)
    (root/'vault.json').write_text(json.dumps(dict(schemaVersion=1, payload=dict(hosts=[host], keys=[], snippets=[], syncedAt=0))))
    state = root/'session-restore.json'
    if ordinary:
        state.write_text(json.dumps(dict(tabs=list(panes.values()), savedAtMs=0, activeTabId='saved')))
    else:
        state.write_text(json.dumps(dict(tabs=[tab], savedAtMs=0, activeTabId='pair', workspaces=dict(pair=pair))))
    (root/'settings.json').write_text(json.dumps(dict(settings=dict(systemPrefs=dict(restorePreviousSession=True, showTrayIcon=False)))))
    env = dict(HOME=str(root), CFFIXED_USER_HOME=str(root), TMPDIR=str(root), PATH='/usr/bin:/bin', NETCATTY_UI_TEST_PROFILE=str(root))
    app = subprocess.Popen([binary], env=env)
    try:
        with top.accept()[0] as a, bottom.accept()[0] as b:
            for client in (a, b):
                client.setblocking(False)
                client.sendall(b'\xff\xfb\x01\xff\xfb\x03Lab ready\r\n')
            time.sleep(1.5)
            steps = [('neighbor', [b'', b'b'])]
            if not ordinary:
                steps.extend([('cancel', [b'', b'q']), ('detach', [b'z', b'']), ('back', [b'', b'v'])])
            for route in ('pid', 'hid'):
                steps.extend([(route+'-prev', [b'z', b'']), ('first', [b'z', b'']),
                              (route+'-next', [b'', b'v']), ('back', [b'', b'v'])])
            failures = []
            for action, expected in steps:
                subprocess.run([helper, str(app.pid), action], check=True)
                time.sleep(.6)
                data = []
                for client in (a, b):
                    try:
                        chunk = client.recv(4096)
                        assert chunk, 'original socket closed'
                    except BlockingIOError:
                        chunk = b''
                    data.append(bytes(c for c in chunk if c in b'bqzv'))
                snapshot = json.loads(state.read_text())
                active = snapshot['activeTabId']
                print(action, active, data, [client.getpeername()[1] for client in (a, b)], flush=True)
                first = action in ('detach', 'first') or action.endswith('-prev')
                correct = active == ('override' if first else 'saved') if ordinary else (
                    active.startswith('tab-detached-') if first else active == 'pair')
                if data != expected or not correct:
                    failures.append(action)
                assert len(snapshot['tabs']) == (1 if not ordinary and action in ('neighbor', 'cancel') else 2)
            assert not failures, failures
            for server in (top, bottom):
                server.setblocking(False)
                try:
                    server.accept()[0].close()
                    raise AssertionError('unexpected reconnect')
                except BlockingIOError:
                    pass
    finally:
        app.terminate()
        app.wait(timeout=10)


if __name__ == '__main__':
    fd = os.open('/tmp/netcatty-ui-02c61220.lock', os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, 'r+') as lock, tempfile.TemporaryDirectory() as tmp, socket.socket() as a, socket.socket() as b:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        exercise(*sys.argv[1:3], Path(tmp), a, b, sys.argv[3:] == ['--ordinary'])
