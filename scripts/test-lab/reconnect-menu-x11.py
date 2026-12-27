"""Check live reconnect availability in a GPUI tab menu over a gated, real OpenSSH connection.
Use NETCATTY_TEST_SSH_IMAGE with the OpenSSH image used by remote-copy-x11.py.
Use --desktop vnc or --desktop rdp to start a disposable desktop service.
With --desktop, pass a pinned Electron checkout and --reference for the formal comparison.
Usage: python3 scripts/test-lab/reconnect-menu-x11.py target/debug/netcatty-gpui
"""

import argparse
import contextlib
import importlib.util
import json
import os
from pathlib import Path
import runpy
import select
import socket
import subprocess
import sys
import threading
import time

from native_x11 import native_window, run_private

spec = importlib.util.spec_from_file_location(
    "ssh_fixture", Path(__file__).with_name("remote-copy-x11.py")
)
ssh_fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ssh_fixture)


class Gate:
    def __init__(self, upstream):
        self.upstream = upstream
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.listener.settimeout(0.1)
        self.port = self.listener.getsockname()[1]
        self.clients = []
        self.closed = []
        self.shutdown = threading.Event()
        self.worker = threading.Thread(target=self.accept, daemon=True)
        self.worker.start()

    def accept(self):
        while not self.shutdown.is_set():
            try:
                conn, _ = self.listener.accept()
            except TimeoutError:
                continue
            except OSError:
                return
            permit, stop = threading.Event(), threading.Event()
            self.clients.append((permit, stop))
            closed = threading.Event()
            self.closed.append(closed)

            def forward(conn, permit, stop, closed):
                with conn:
                    while not permit.wait(0.05):
                        if stop.is_set():
                            return
                    if stop.is_set():
                        return
                    try:
                        with socket.create_connection(("127.0.0.1", self.upstream)) as remote:
                            while not stop.is_set():
                                for source in select.select([conn, remote], [], [], 0.1)[0]:
                                    chunk = source.recv(65536)
                                    if not chunk:
                                        return
                                    (remote if source is conn else conn).sendall(chunk)
                    except (ConnectionError, OSError):
                        return
                    finally:
                        closed.set()

            threading.Thread(target=forward, args=(conn, permit, stop, closed), daemon=True).start()

    def close(self):
        self.shutdown.set()
        self.listener.close()
        self.worker.join(1)
        for permit, stop in self.clients:
            stop.set()
            permit.set()


def desktop(binary, profile):
    protocol = os.environ["NETCATTY_TEST_DESKTOP_RECONNECT"].lower()
    assert protocol in ("vnc", "rdp")
    prefix = "NETCATTY_" + protocol.upper() + "_TEST_"
    with contextlib.closing(Gate(int(os.environ[prefix + "PORT"]))) as gate:
        host = dict(
            id="menu-desktop",
            label="Desktop reconnect",
            protocol=protocol,
            hostname="127.0.0.1",
            tags=[],
            port=gate.port,
            password=os.environ[prefix + "PASSWORD"],
            authMethod="password",
            username=os.environ.get(prefix + "USER", ""),
        )
        host[protocol + "Config"] = dict(port=gate.port, viewOnly=False, ignoreCertErrors=True)
        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0},
                }
            )
        )
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            ui.control("button", "New Workspace")
            ui.type_text(host["label"])
            ui.key("Return")
            ui.wait("first desktop socket", lambda: len(gate.clients) == 1)
            ui.open_menu(150, 22, "Reconnect")

            def available(enabled):
                ui.wait(
                    f"desktop tab Reconnect enabled={enabled}",
                    lambda: ui.control("menu item", "Reconnect")
                    .get_state_set()
                    .contains(ui.atspi.StateType.ENABLED)
                    == enabled,
                )

            available(False)
            gate.clients[0][0].set()
            available(True)
            ui.click_control("menu item", "Reconnect")
            time.sleep(0.35)
            assert len(gate.clients) == 1 and not gate.closed[0].is_set()
            ui.click_control("button", "Reconnect")
            ui.wait(
                "desktop toolbar replacement socket",
                lambda: len(gate.clients) == 2 and gate.closed[0].is_set(),
            )
            ui.open_menu(150, 22, "Reconnect")
            available(False)
            gate.clients[1][0].set()
            available(True)
            print(
                protocol.upper(),
                "tab menu updated after handshake and kept the established socket; desktop toolbar opened one replacement.",
                flush=True,
            )


def exercise(binary, profile):
    if os.environ.get("NETCATTY_TEST_DESKTOP_RECONNECT"):
        return desktop(binary, profile)
    with ssh_fixture.openssh() as (container, port, _, password), contextlib.closing(Gate(port)) as gate:
        host = dict(
            id="state-host",
            label="Reconnect fixture",
            protocol="ssh",
            hostname="127.0.0.1",
            port=gate.port,
            username="nctclone",
            authMethod="password",
            password=password,
            os="linux",
            singleChannelSsh=True,
            tags=[],
            startupCommand="echo READY >> /tmp/reconnect-ready",
        )
        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0},
                }
            )
        )
        (profile / "settings.json").write_text(
            json.dumps(
                {
                    "settings": {
                        "terminalSettings": {
                            "verifyHostKeys": False,
                            "sshAutoReconnectEnabled": True,
                            "sshAutoReconnectInterval": 5,
                            "startupCommandDelayMs": 20,
                        }
                    }
                }
            )
        )
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            entry = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"])
            ui.wait("typed host name", lambda: ui.atspi.Text.get_text(entry, 0, -1) == host["label"])
            ui.key("Return")

            def attempts(n):
                ui.wait(f"SSH connection #{n}", lambda: len(gate.clients) == n)

            def connected(n):
                ui.wait(
                    f"SSH remote shell #{n}",
                    lambda: ssh_fixture.docker(
                        "exec",
                        container,
                        "sh",
                        "-c",
                        "if [ -f /tmp/reconnect-ready ]; then wc -l < /tmp/reconnect-ready; fi",
                    )
                    == str(n),
                )

            def open_menu():
                ui.open_menu(153, 22, "Reconnect")

            def press():
                ui.click_control("menu item", "Reconnect")
                time.sleep(0.15)

            def active(role, name):
                el = ui.control(role, name)
                return el.get_state_set().contains(ui.atspi.StateType.ENABLED)

            def grid_menu(show_reconnect):
                if not os.environ.get("NETCATTY_TEST_GRID_RECONNECT"):
                    return
                ui.click(620, 360, 3)
                ui.control("menu item", "Select All")
                assert bool(ui.find("menu item", "Reconnect")) == show_reconnect
                ui.click(1050, 700)
                ui.wait("terminal context menu closed", lambda: not ui.find("menu item", "Select All"))

            def availability(reconnect, move):
                ui.wait(
                    f"open menu Reconnect={reconnect}, Move={move}",
                    lambda: active("menu item", "Reconnect") == reconnect
                    and active("menu item", "Move Tab to New Window") == move,
                )

            attempts(1)
            open_menu()
            press()
            assert len(gate.clients) == 1 and ui.find("menu item", "Reconnect")
            before = active("menu item", "Reconnect")
            gate.clients[0][0].set()
            connected(1)
            if os.environ.get("NETCATTY_RECHECK_SNAPSHOT"):
                press()
                time.sleep(0.4)
                print(
                    "Open-menu disabled accessibility while connecting:",
                    not before,
                    "; after SSH connected clicking Reconnect produced",
                    len(gate.clients),
                    "total socket(s)",
                    "; same menu still open:",
                    bool(ui.find("menu item", "Reconnect")),
                    flush=True,
                )
                return
            assert not before
            availability(True, True)
            press()
            attempts(2)
            open_menu()
            availability(False, False)
            press()
            assert len(gate.clients) == 2
            gate.clients[1][1].set()
            availability(True, False)
            ui.key("Escape")
            assert active("button", "Reconnect")
            assert not active("button", "Disconnect")
            ui.click(600, 430)
            ui.key("Return")
            attempts(3)
            ui.key("Return")
            time.sleep(0.2)
            assert len(gate.clients) == 3
            open_menu()
            availability(False, False)
            gate.clients[2][0].set()
            connected(2)
            availability(True, True)
            gate.clients[2][1].set()
            availability(False, False)
            press()
            assert len(gate.clients) == 3
            attempts(4)
            availability(False, False)
            gate.clients[3][0].set()
            availability(True, True)
            ui.click(700, 430)
            ui.wait("tab menu closed on an outside click", lambda: not ui.find("menu item", "Reconnect"))
            ui.wait(
                "sshd opened the automatic shell",
                lambda: ssh_fixture.docker(
                    "exec",
                    container,
                    "sh",
                    "-c",
                    "grep -c 'Starting session: shell' /tmp/remote-copy-sshd.log || true",
                )
                == "3",
            )
            ui.click(620, 420)
            ui.key("ctrl+c")
            ui.type_text("touch /tmp/reconnectactive")
            ui.key("Return")
            ui.wait(
                "interactive shell after automatic retry",
                lambda: ssh_fixture.docker(
                    "exec", container, "sh", "-c", "test -f /tmp/reconnectactive && echo ok || true"
                )
                == "ok",
            )
            # Automatic retry intentionally suppresses a host-level startup command.
            connected(2)
            grid_menu(False)
            ui.click_control("button", "Disconnect")
            ui.wait("manual toolbar disconnect", lambda: not active("button", "Disconnect"))
            grid_menu(True)
            ui.click_control("button", "Reconnect")
            attempts(5)
            assert not active("button", "Reconnect")
            ui.click_control("button", "Reconnect")
            time.sleep(0.3)
            assert len(gate.clients) == 5
            gate.clients[4][0].set()
            connected(3)
            print(
                "Real SSH, live Reconnect / Move changes, disabled clicks, keyboard retry, five-second automatic retry and socket counts passed.",
                flush=True,
            )


def run_desktop_fixture():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", choices=("vnc", "rdp"), required=True)
    parser.add_argument("--reference", action="store_true")
    parser.add_argument("target", type=Path)
    options = parser.parse_args()
    lab = Path(__file__).resolve().parent
    service = runpy.run_path(str(lab / "verify-desktop-copy.py"))["desktop_service"]
    command = (["xvfb-run", "-a", "node", lab / "desktop-copy-reference.cjs",
                options.target.resolve(strict=True), "--reconnect-state"] if options.reference else
               [sys.executable, str(Path(__file__).resolve()), options.target.resolve(strict=True)])
    with service(options.desktop) as fixture:
        env = {**os.environ, **fixture, "NETCATTY_TEST_DESKTOP_RECONNECT": options.desktop}
        subprocess.run(command, env=env, check=True)


if __name__ == "__main__":
    if "--desktop" in sys.argv:
        run_desktop_fixture()
    else:
        run_private(exercise, __doc__)
