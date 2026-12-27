"""Verify Vault or System Manager forwarding uses an already authenticated SSH transport."""
import json
import os
from pathlib import Path
import runpy
import socket
import sys
import time

lab = Path(__file__).resolve().parent
sys.path.insert(0, str(lab))
from native_x11 import native_window, run_private

fixture = runpy.run_path(str(lab / 'remote-copy-x11.py'))
docker, openssh = fixture['docker'], fixture['openssh']


def exercise(binary, profile):
    with openssh() as (server, port, _, password):
        with socket.socket() as reserver:
            reserver.bind(('127.0.0.1', 0))
            local_port = reserver.getsockname()[1]
        host = {
            'id': 'ttl-forward-peer', 'label': 'TTL forward peer', 'protocol': 'ssh',
            'hostname': '127.0.0.1', 'port': port, 'username': 'nctclone',
            'authMethod': 'password', 'password': password, 'os': 'linux', 'tags': [],
            'startupCommand': 'echo READY >> /tmp/ttl-forward-shell',
        }
        rule = {
            'id': 'ttl-forward-rule', 'hostId': host['id'], 'label': 'TTL reuse TCP',
            'type': 'local', 'bindAddress': '127.0.0.1', 'localPort': local_port,
            'remoteHost': '127.0.0.1', 'remotePort': 2222, 'autoStart': False, 'createdAt': 1,
        }
        (profile / 'vault.json').write_text(json.dumps({
            'schemaVersion': 1,
            'payload': {'hosts': [host], 'portForwardingRules': [rule], 'keys': [], 'snippets': []},
        }))
        (profile / 'settings.json').write_text(json.dumps({'settings': {
            'terminalSettings': {'verifyHostKeys': False, 'startupCommandDelayMs': 0},
            'sftpExtras': {'idleTtl': 'Never'},
        }}))
        def auth_count():
            log = docker('exec', server, 'cat', '/tmp/remote-copy-sshd.log')
            return log.count('Accepted password for nctclone ')
        def shell_started():
            text = docker('exec', server, 'sh', '-c', 'cat /tmp/ttl-forward-shell 2>/dev/null || true')
            return text.strip() == 'READY'
        quick = os.environ.get('NETCATTY_SSH_IDLE_FORWARD') == 'quick'
        if quick:
            docker('exec', server, '/usr/sbin/sshd', '-p', str(local_port))

        def delivered():
            try:
                with socket.create_connection(('127.0.0.1', local_port), .5) as connected:
                    return connected.recv(512).startswith(b'SSH-2.0-OpenSSH_')
            except OSError:
                return False

        def banner_or_challenge(ui):
            if delivered():
                return "banner"
            if ui.find("dialog", "Confirm this host key"):
                return "challenge"
            return None

        with native_window(binary) as ui:
            ui.control('frame', 'Vaults')
            ui.key('ctrl+j')
            search = ui.control('entry', 'Search hosts, open tabs, ssh user@host:port, or commands...')
            ui.type_text(host['label'])
            ui.wait('filtered host', lambda: ui.atspi.Text.get_text(search, 0, -1) == host['label'])
            time.sleep(.18)
            ui.key('Return')
            ui.wait('real SSH terminal ran a command', shell_started)
            assert auth_count() == 1
            if quick:
                ui.click_control("button", "System Manager")
                ui.click_control("page tab", "Ports")
                forward = f"Forward to local port: *:{local_port}"
                stop = f"Stop port forwarding: *:{local_port}"
                ui.click_control("button", forward)
                ui.wait("quick forward returned the actual OpenSSH banner", delivered)
                assert auth_count() == 1
                ui.click_control("button", stop)
                ui.wait("quick forward actually stopped", lambda: not delivered())
                ui.control("button", forward)
                assert auth_count() == 1
                print("System Manager started and stopped the remote listener forward with one SSH authentication.")
                return
            ui.open_menu(150, 22, 'Close')
            ui.click_control('menu item', 'Close')
            ui.wait('terminal closed', lambda: not ui.find('toggle button', 'Compose Bar'))
            ui.click_control('button', 'Port Forwarding')
            ui.click_control('button', 'Start all')
            observed = ui.wait('OpenSSH banner or unexpected host verification', lambda: banner_or_challenge(ui))
            assert observed == 'banner', 'the forward asked to verify the host despite the shared settings'
            assert auth_count() == 1
            ui.click_control('button', 'Stop all')
            ui.wait('actual forward released the port', lambda: not delivered())
            ui.click_control('button', 'Start all')
            ui.wait('actual forward reacquired the port', delivered)
            assert auth_count() == 1
            print('Closed the actual SSH PTY, then started, stopped and restarted the Vault forward. Received the server banner with one authentication.')


if __name__ == "__main__":
    run_private(exercise, __doc__)
