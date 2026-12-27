"""Private namespace only. Start with roaming-private.sh."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

from et_loopback import relay
from native_x11 import native_window


def isolated():
    if sys.flags.optimize or not os.environ.get('DBUS_SESSION_BUS_ADDRESS'):
        raise RuntimeError('Run via roaming-private.sh with assertions enabled')
    for name in ('net', 'mnt'):
        current = os.readlink(f'/proc/self/ns/{name}')
        if current == os.environ['OLD' + name.upper()] or current != os.readlink(f'/proc/1/ns/{name}'):
            raise RuntimeError('Missing namespace isolation')
    if subprocess.check_output(['ip', '-o', 'link'], text=True).count('\n') != 1:
        raise RuntimeError('Expected loopback only')


def exercise(protocol, binary, port, drop, vault):
    profile = Path('/tmp/data/netcatty-gpui')
    profile.mkdir()
    host = dict(id=protocol, label=protocol, hostname='127.0.0.1', port=24491,
                protocol='ssh', username='roamlab', authMethod='key',
                identityFilePaths=['/tmp/client'], os='linux', tags=[])
    host[protocol + 'Enabled'] = True
    if protocol == 'et':
        host['etPort'] = port
    payload = dict(hosts=[host], keys=[], snippets=[], syncedAt=0)
    (profile / 'vault.json').write_text(json.dumps(dict(schemaVersion=1, payload=payload)))
    if vault:
        ssh = Path.home() / '.ssh'
        ssh.mkdir(exist_ok=True)
        (ssh / 'known_hosts').write_text('[127.0.0.1]:24491 ' + Path('/tmp/server.pub').read_text())
        name = 'et' if drop else 'mosh-client'

        def clients():
            return [p.parent for p in Path('/proc').glob('[0-9]*/exe') if p.resolve().name == name]

        ready = Path('/tmp/lab/ready')
        with native_window(binary) as ui:
            time.sleep(2)
            assert not clients() and not (profile / 'session-restore.json').exists()
            mode = os.environ['FOCUS_CASE']
            if mode == 'late':
                server = int(Path('/tmp/sshd.pid').read_text())
                assert Path(f'/proc/{server}/exe').resolve().name == 'sshd'
                os.kill(server, signal.SIGSTOP)
            # A single click on the first Vault card starts one connection.
            ui.click(325, 235)
            if mode == 'late':
                ui.wait('pending SSH', lambda: '0100007F:5FAB 01' in Path('/proc/net/tcp').read_text())
                time.sleep(1)
                ui.click_control('button', 'Open quick switcher')
                editor = ui.control('entry', 'Search hosts or tabs')
                ui.type_text('before')
                ui.wait('switcher before connection', lambda: ui.atspi.Text.get_text(editor, 0, -1) == 'before')
                assert not ready.exists()
                os.kill(server, signal.SIGCONT)
            ui.wait('remote shell', lambda: ready.exists() and ready.read_text().strip())
            ui.wait('external client', clients)
            client, = clients()
            assert int((client / 'stat').read_text().split()[3]) == ui.process.pid
            print('app', ui.process.pid, 'client', client, (client / 'exe').resolve(), 'shell', ready.read_text().strip())
            start = time.monotonic()

            def at(seconds):
                time.sleep(max(0, start + seconds - time.monotonic()))

            if mode == 'late':
                at(2)
                ui.type_text('after')
                ui.wait('switcher retained focus', lambda: ui.atspi.Text.get_text(editor, 0, -1) == 'beforeafter')
                assert client.exists()
                ui.request_close()
                assert ui.process.wait(timeout=10) == 0
                print('late connection retained local focus')
                return
            at(1)
            if mode.startswith('click'):
                ui.click(600, 400)
            at(1.5)
            combo = mode.endswith('combo')
            ui.type_text('echo $$ > /tmp/lab/receipt' + ('; exit' if combo else ''))
            ui.key('Return')
            at(3)
            if not combo:
                ui.type_text('exit')
                ui.key('Return')
            receipt = Path('/tmp/lab/receipt')
            ended = Path('/tmp/lab/ended')
            at(5.5)
            print(mode, 'receipt', receipt.exists(), 'shell exited', ended.exists(), 'reaped', not client.exists())
            ui.wait('receipt', receipt.exists)
            assert receipt.stat().st_uid == 48891 and receipt.read_text() == ready.read_text()
            ui.wait('remote shell exit', ended.exists)
            assert ended.read_text() == ready.read_text()
            ui.wait('client reaped', lambda: not client.exists())
            ui.request_close()
            assert ui.process.wait(timeout=10) == 0 and not clients()
            print('client reaped before app exit 0')
        return
    prefs = dict(systemPrefs=dict(restorePreviousSession=True), showSftpTab=False,
                 terminalSettings=dict(verifyHostKeys=False))
    (profile / 'settings.json').write_text(json.dumps(dict(settings=prefs)))
    archive = profile / 'session-restore.json'
    tab = dict(tabId=protocol, title=protocol, protocol=protocol, hostId=protocol,
               address='roamlab@127.0.0.1', selectedPort=port)
    archive.write_text(json.dumps(dict(tabs=[tab], activeTabId=protocol, savedAtMs=0)))
    ready = Path('/tmp/lab/ready')
    record = Path('/tmp/lab/order')
    routes = Path('/tmp/routes')
    expected = []
    shells = set()

    def send(tag):
        ui.type_text(f'echo {tag} $$ >> /tmp/lab/order')
        ui.key('Return')
        expected.append(f'{tag} {pid}')

    def verify():
        ui.wait('remote command receipts', lambda: record.exists() and
                len(record.read_text().splitlines()) >= len(expected))
        assert record.stat().st_uid == 48891 and record.read_text().splitlines() == expected, record.read_text()
        print(expected)

    for first in ['first', 'cold']:
        ready.unlink(missing_ok=True)
        with native_window(binary) as ui:
            ui.wait('interactive shell', lambda: ready.exists() and ready.read_text().strip())
            pid = int(ready.read_text())
            assert pid not in shells and ready.stat().st_uid == 48891
            shells.add(pid)
            send(first)
            verify()
            client_name = 'et' if drop else 'mosh-client'
            clients = [path for path in Path('/proc').glob('[0-9]*/exe')
                       if path.exists() and path.resolve().name == client_name]
            client, = clients
            print('client', client.parent.name, client.resolve())
            if first == 'first':
                if drop:
                    before = int(routes.read_text())
                isolated()
                subprocess.run(['ip', 'link', 'set', 'lo', 'down'], check=True)
                if drop:
                    drop()
                time.sleep(6)
                send('queuedA')
                send('queuedB')
                time.sleep(1)
                assert record.read_text().splitlines() == expected[:1]
                subprocess.run(['ip', 'link', 'set', 'lo', 'up'], check=True)
                verify()
                if drop:
                    print('ET routes', before, int(routes.read_text()))
                    assert int(routes.read_text()) > before
                send('resumed')
                verify()
                assert client.exists() and client.resolve().name == client_name
            ui.request_close()
            assert ui.process.wait(timeout=10) == 0
        assert json.loads(archive.read_text())['activeTabId'] == protocol
        print('normal close', protocol)


if __name__ == '__main__':
    isolated()
    protocol, binary = sys.argv[1:]
    vault = protocol.startswith('vault-')
    protocol = protocol.removeprefix('vault-')
    with ExitStack() as stack:
        port, drop = 24491, None
        if protocol == 'et':
            port, drop = stack.enter_context(relay(24492, Path('/tmp/routes')))
        exercise(protocol, binary, port, drop, vault)
