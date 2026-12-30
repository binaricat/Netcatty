"""Run only in the isolated Linux lab with a disposable testuser and loopback."""
import json
import os
import socket
from pathlib import Path
import subprocess
import time
from contextlib import contextmanager

from native_x11 import native_window, run_private


@contextmanager
def listener(profile, port):
    key = profile / str(port)
    if not key.exists():
        subprocess.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', key], check=True)
    server = subprocess.Popen(['/usr/sbin/sshd', '-D', '-e', '-f', '/dev/null', '-h', key,
                               '-o', f'ListenAddress=127.0.0.1:{port}', '-o', f'PidFile={key}.pid',
                               '-o', 'AllowUsers=testuser', '-o', 'AuthorizedKeysFile=none',
                               '-o', 'DisableForwarding=yes'])
    try:
        time.sleep(.2)
        assert server.poll() is None
        yield
    finally:
        server.terminate()
        server.wait(timeout=5)


def exercise(binary, profile):
    home = Path(os.environ['LAB_HOME'])
    assert socket.if_nameindex() == [(1, 'lo')]
    host = dict(id='project', label='Saved', protocol='ssh', hostname='127.0.0.1', username='testuser',
                port=22222, authMethod='password', password=os.environ['NETCATTY_SSH_TEST_PASSWORD'],
                os='linux', tags=[])
    tab = dict(tabId='pair', protocol='ssh', hostId='project', title='Pair', address='testuser@127.0.0.1')
    panes = {sid: dict(tab, tabId=sid, selectedPort=port) for sid, port in [('override', 24272), ('saved', 22222)]}
    leaves = [dict(type='pane', id='leaf-'+sid, sessionId=sid) for sid in panes]
    root = dict(type='split', id='layout', direction='vertical', sizes=[.5, .5], children=leaves)
    pair = dict(root=root, viewMode='split', explicitWorkspace=True, focusedSessionId='override', panes=panes)
    (profile/'vault.json').write_text(json.dumps(dict(schemaVersion=1, payload=dict(hosts=[host], keys=[], snippets=[], syncedAt=0))))
    (profile/'session-restore.json').write_text(json.dumps(dict(tabs=[tab], savedAtMs=0, activeTabId='pair', workspaces=dict(pair=pair))))
    (profile/'settings.json').write_text(json.dumps(dict(settings=dict(systemPrefs=dict(restorePreviousSession=True),
        terminalSettings=dict(verifyHostKeys=False, sshAutoReconnectEnabled=False)))))
    with listener(profile, 22222), native_window(binary) as ui:
        ui.control('toggle button', 'Compose Bar')
        time.sleep(2)
        bars = [n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW) for n in ui.elements()
                if n.get_name() == 'Compose Bar' and n.get_role_name() == 'toggle button']
        points = sorted((360, b.y+b.height+120) for b in bars)
        print(points, flush=True)
        assert len(points) == 2

        def report(i, name, port):
            if i is not None:
                ui.click(*points[i])
            ui.type_text(f'echo $SSH_CONNECTION $$ > ~/{name}')
            ui.key('Return')
            path = home/name
            line = ui.wait(name, lambda: path.exists() and path.read_text().strip())
            print(name, line, flush=True)
            assert line.split()[3] == str(port)
            return line

        def drag(x, y):
            ui.xdo('mousemove', '--window', ui.window, 64, 49, 'mousedown', 1,
                   'sleep', '.1', 'mousemove', '--window', ui.window, 100, 55,
                   'sleep', '.15', 'mousemove', '--window', ui.window, x, y,
                   'sleep', '.3', 'mouseup', 1)
            time.sleep(.6)

        original = report(1, 'before', 22222)
        drag(1320, 240)
        assert report(None, 'refused_cancel', 22222) == original

        def retry(label, select_pane):
            # A stray Enter would complete this read in the still-connected pane.
            received = home/label
            ui.type_text(f'read line; echo "<$line>" > ~/{label}')
            ui.key('Return')
            if select_pane:
                select_pane()
                ui.key('Return')
            else:
                ui.click_control('button', 'Start over')
            time.sleep(1)
            assert not received.exists(), received.read_text()
            ui.click(*points[1])
            ui.type_text('saved')
            ui.key('Return')
            ui.wait('saved input', lambda: received.exists() and received.read_text().strip() == '<saved>')
            print(label, received.read_text().strip(), flush=True)

        for label, select in [('button', None), ('title', lambda: ui.click(64, 49)),
                              ('backdrop', lambda: ui.click(120, 180)), ('arrow', lambda: ui.key('ctrl+alt+Up'))]:
            retry(label, select)
            ui.control('button', 'Start over')
        assert report(1, 'during', 22222) == original
        with listener(profile, 24272):
            retry('card', lambda: ui.click(620, 185))
            recovered = report(0, 'recovered', 24272)
            assert report(1, 'after', 22222) == original
            ui.type_text('exit')
            ui.key('Return')
            time.sleep(1)
            ui.key('Return')
            time.sleep(2)
            renewed = report(1, 'renewed', 22222)
            assert renewed != original
            assert report(0, 'held', 24272) == recovered
            # Arm both shells before detaching so a stray first byte cannot go unnoticed.
            ui.type_text('read line; echo "$line" > ~/top')
            ui.key('Return')

            assert report(1, 'neighbor', 22222) == renewed
            drag(1320, 240)
            assert report(None, 'cancelled', 22222) == renewed
            ui.type_text('read line; echo "$line" > ~/bottom')
            ui.key('Return')
            drag(205, 18)
            started = time.monotonic()
            ui.wait("detached tab on disk", lambda: len(json.loads((profile/"session-restore.json").read_text())["tabs"]) == 2)
            print("extra disk wait", time.monotonic() - started, flush=True)
            state = json.loads((profile/'session-restore.json').read_text())
            print('tabs', state['activeTabId'], [t['tabId'] for t in state['tabs']], flush=True)
            assert len(state['tabs']) == 2 and state['activeTabId'].startswith('tab-detached-')
            ui.key('x')
            ui.key('Return')
            ui.wait('detached first key', lambda: (home/'top').exists() and (home/'top').read_bytes() == b'x\n')
            assert not (home/'bottom').exists()
            assert report(None, 'detached', 24272) == recovered
            ui.key('ctrl+shift+Tab')
            ui.wait('source tab', lambda: json.loads((profile/'session-restore.json').read_text())['activeTabId'] == 'pair')
            ui.key('y')
            ui.key('Return')
            ui.wait('remaining first key', lambda: (home/'bottom').exists() and (home/'bottom').read_bytes() == b'y\n')
            print('first keys: detached=x remaining=y', flush=True)
            assert report(None, 'remaining', 22222) == renewed
            ui.request_close()
            assert ui.process.wait(timeout=10) == 0
            disk = json.loads((profile/'session-restore.json').read_text())
            ids = [t['tabId'] for t in disk['tabs']]
            print('cold tabs', ids, disk['activeTabId'], flush=True)
            assert ids == [t['tabId'] for t in state['tabs']] and disk['activeTabId'] == 'pair'
            print('vault still contains seed password:', host['password'] in (profile/'vault.json').read_text(), flush=True)
            with native_window(binary) as ui:
                ui.control('toggle button', 'Compose Bar')
                time.sleep(2)
                saved = report(None, 'cold_saved', 22222)
                assert saved.split()[-1] != renewed.split()[-1]
                ui.key('ctrl+Tab')
                time.sleep(.6)
                override = report(None, 'cold_override', 24272)
                assert override.split()[-1] != recovered.split()[-1]
                ui.key('ctrl+shift+Tab')
                time.sleep(.6)
                assert report(None, 'cold_held', 22222) == saved
                ui.request_close()
                assert ui.process.wait(timeout=10) == 0


if __name__ == '__main__':
    run_private(exercise, 'saved-ssh-x11.py BINARY')
