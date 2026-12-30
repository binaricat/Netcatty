"""Hide and reveal a live Telnet tab, then exercise EOF and failed reconnect."""
import json
from pathlib import Path
import runpy
import select
import socket
import subprocess
import time

from native_x11 import native_window, run_private

focus_popup = runpy.run_path(str(Path(__file__).with_name('local-reconnect-x11.py')))['focus_popup']


def listener(port=0):
    server = socket.socket()
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(('127.0.0.1', port))
    server.listen()
    server.settimeout(6)
    return server


def exercise(binary, profile):
    with listener() as server, native_session(binary, profile, server.getsockname()[1]) as ui:
        port = server.getsockname()[1]

        def history(*markers):
            def copied():
                ui.key('ctrl+shift+a')
                ui.key('ctrl+shift+c')
                time.sleep(.2)
                text = subprocess.run(['xclip', '-selection', 'clipboard', '-out'],
                                      capture_output=True, text=True, timeout=3).stdout
                return text if markers[-1] in text else None

            text = ui.wait(markers[-1], copied)
            print(text.strip(), flush=True)
            offsets = [text.index(marker) for marker in markers]
            assert offsets == sorted(offsets) and all(text.count(m) == 1 for m in markers), text

        def reveal(peer, data, closing=False):
            ui.click(26, 20)
            ui.control('button', 'Attach Loop')
            time.sleep(6.2)  # Beyond the reference renderer's five-second hibernate delay.
            peer.sendall(data)
            if closing:
                peer.shutdown(socket.SHUT_WR)
            time.sleep(.6)
            ui.click_control('page tab', 'Attach Loop')
            ui.control('toggle button', 'Compose Bar')
            assert not select.select([server], [], [], .5)[0], 'Reveal opened another connection'

        def send_once(peer, token):
            ui.type_text(token)
            peer.settimeout(3)
            received = b''
            while len(received) < len(token):
                part = peer.recv(4096)
                assert part, 'Unexpected EOF during input'
                received += part
            assert received == token.encode(), received
            assert not select.select([peer], [], [], .3)[0], 'Duplicated terminal input'

        ui.click_control('button', 'Attach Loop')
        markers = ['BEFORE-A', 'PENDING-B', 'AFTER-C']
        with server.accept()[0] as peer:
            peer.sendall(b'BEFORE-A\r\n')
            ui.control('toggle button', 'Compose Bar')
            time.sleep(.5)
            reveal(peer, b'PENDING-B\r\n')
            peer.sendall(b'AFTER-C\r\n')
            send_once(peer, 'xyz')
            history(*markers)
            action = 'Move Tab to New Window'
            ui.open_menu(152, 20, action)
            ui.click_control('menu item', action)
            main = focus_popup(ui)
            peer.sendall(b'POPUP\r\n')
            send_once(peer, 'pop')
            markers.append('POPUP')
            history(*markers)
            ui.click(835, 17)  # Dock to Main Window
            ui.wait('popup removed', lambda: ui.find_window() == main)
            ui.window = main
            ui.xdo('windowraise', main, 'windowfocus', '--sync', main)
            peer.sendall(b'DOCKED\r\n')
            send_once(peer, 'dock')
            markers.append('DOCKED')
            history(*markers)
            reveal(peer, b'TAIL-D\r\n', closing=True)
            markers.extend(['TAIL-D', 'session closed'])
            history(*markers)

        server.close()
        ui.click(400, 300)
        ui.key('Return')
        markers.append('Failed to start Telnet')
        history(*markers)
        with listener(port) as retry:
            ui.click(400, 300)
            ui.key('Return')
            with retry.accept()[0] as peer:
                peer.sendall(b'RECOVERED-E\r\n')
                time.sleep(.5)
                send_once(peer, 'zzz')
                history(*markers, 'RECOVERED-E')


def native_session(binary, profile, port):
    host = dict(id='loop', label='Attach Loop', hostname='127.0.0.1', protocol='telnet',
                port=port, telnetPort=port, tags=[], username='')
    (profile / 'vault.json').write_text(json.dumps({'schemaVersion': 1, 'payload': {'hosts': [host]}}))
    (profile / 'settings.json').write_text(json.dumps({'settings': {'hotkeyScheme': 'pc'}}))
    return native_window(binary)


run_private(exercise, 'terminal-reattach-x11.py BINARY')
