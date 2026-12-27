"""Verify window ownership with a fresh SSH transport and an eligible source channel."""
import json
import os
from pathlib import Path
import runpy
import shlex
import subprocess
import sys
import time

from native_x11 import native_window, run_private

ssh_lab = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
docker = ssh_lab["docker"]


def exercise(binary, profile):
    os.environ.pop("NETCATTY_TEST_FULL_SESSION_PEER", None)
    with ssh_lab["openssh"]() as (container, port, _, password):
        trust_case = os.environ.get("NETCATTY_PEER_TRUST")
        assert not trust_case or trust_case in ("temporary", "removed", "rotated"), trust_case
        cases = [trust_case] if trust_case else ["newly-trusted", "stable-trust"]
        previously_accepted = []
        for case in cases:
            root = profile / case
            root.mkdir()
            os.environ["NETCATTY_UI_TEST_PROFILE"] = str(root)
            host = {"id": "window-source", "label": "Window ownership", "hostname": "127.0.0.1",
                    "protocol": "ssh", "port": port, "username": "nctclone", "authMethod": "password",
                    "password": password, "os": "linux", "tags": []}
            hosts = [host]
            if case == "rotated":
                hosts += [dict(host, id="trusted-source", label="Already trusted source"),
                          dict(host, id="rotation-witness", label="Rotated key approval")]
            (root / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
                "hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0,
                "knownHosts": previously_accepted,
            }}))
            (root / "settings.json").write_text(json.dumps({"settings": {
                "systemPrefs": {"closeToTray": False},
                "terminalSettings": {"verifyHostKeys": True},
            }}))

            with native_window(binary) as ui:
                def focus(window):
                    ui.window = window
                    ui.xdo("windowraise", window, "windowfocus", "--sync", window)

                def pty(label, directory=None):
                    marker = "/tmp/" + case + "-" + label
                    prep = ("cd " + shlex.quote(directory) + " && ") if directory else ""
                    cmd = prep + "printf '%s\\n' \"$$\" \"$(tty)\" \"$SSH_CONNECTION\" \"$PWD\" > " + shlex.quote(marker)
                    next_input = 0

                    def read():
                        nonlocal next_input
                        rows = docker("exec", container, "sh", "-c",
                                      'test ! -f "$1" || cat "$1"', "sh", marker).splitlines()
                        if len(rows) == 4:
                            return rows
                        if time.monotonic() >= next_input:
                            ui.click(430, 320)
                            ui.key("ctrl+c")
                            subprocess.run(["xclip", "-selection", "clipboard", "-in"], input=cmd, text=True,
                                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
                            ui.key("ctrl+shift+v")
                            ui.key("Return")
                            next_input = time.monotonic() + 1
                    return ui.wait(label + " remote shell identity", read)

                def alive(pid):
                    return subprocess.run(["docker", "exec", container, "test", "-d", "/proc/" + pid]).returncode == 0

                def open_host(label):
                    ui.key("ctrl+j")
                    search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                    ui.type_text(label)
                    ui.wait("stored SSH query", lambda: ui.atspi.Text.get_text(search, 0, -1) == label)
                    time.sleep(.2)
                    ui.key("Return")

                def saved_keys():
                    return json.loads((root / "vault.json").read_text())["payload"].get("knownHosts", [])

                ui.control("frame", "Vaults")
                active_label = host["label"]
                open_host(active_label)
                def accept_key(save):
                    once = ui.control("button", "Continue")
                    if save:
                        # The terminal renders the primary save action immediately after Continue.
                        bounds = once.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                        ui.click(bounds.x + bounds.width + 32, bounds.y + bounds.height // 2)
                    else:
                        ui.click_control("button", "Continue")
                if case != "stable-trust":
                    accept_key(case != "temporary")
                if case == "rotated":
                    pty("first-accepted")
                    ui.wait("source key persisted", lambda: len(saved_keys()) == 1)
                    initial_key = saved_keys()[0]["fingerprint"]
                    active_label = hosts[1]["label"]
                    open_host(active_label)
                source = pty("source", "/srv/source work")
                if case == "newly-trusted":
                    previously_accepted = ui.wait("first connection saved its actual host key", saved_keys)
                if case == "rotated":
                    # Replace only this disposable sshd's key files; existing PTYs remain open.
                    for alg in ("ed25519","rsa","ecdsa"):
                        key = "/tmp/new_host_" + alg
                        dest = "/etc/ssh/ssh_host_" + alg + "_key"
                        docker("exec",container,"ssh-keygen","-q","-N","","-t",alg,"-f",key)
                        for suffix in ("",".pub"):
                            docker("exec",container,"mv",key+suffix,dest+suffix)
                    daemon = docker("exec",container,"cat","/run/sshd.pid")
                    assert daemon.isdigit()
                    docker("exec",container,"kill","-HUP",daemon)
                    time.sleep(.5)
                    open_host(hosts[2]["label"])
                    accept_key(True)
                    pty("rotated-server")
                    ui.wait("updated server fingerprint", lambda: len(saved_keys()) == 1
                            and saved_keys()[0]["fingerprint"] != initial_key)
                    ui.click_control("page tab", active_label)
                if case == "removed":
                    ui.wait("first host key persisted", lambda: len(saved_keys()) == 1)
                    ui.click(16, 22)
                    ui.control("frame", "Vaults")
                    ui.click_control("button", "Known Hosts")
                    nav = ui.control("button","Known Hosts").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    search = ui.control("entry","Search known hosts...").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    width = int(dict(line.split("=",1) for line in ui.xdo("getwindowgeometry","--shell",ui.window).splitlines())["WIDTH"])
                    # First of three 12px-gapped cards, with a trailing trash button.
                    start = nav.x + nav.width + 10 + 16
                    card_right = start + (width - start - 16 - 24) / 3
                    ui.click(card_right - 27, search.y + search.height / 2 + 70)
                    ui.wait("key removed by Vault", lambda: not saved_keys())
                    ui.click_control("page tab", host["label"])
                main_window = ui.window
                tab = ui.control("page tab", active_label).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.open_menu(tab.x + 10, tab.y + tab.height // 2, "Copy Tab to New Window")
                ui.click_control("menu item", "Copy Tab to New Window")

                def other_window():
                    windows = ui.xdo("search", "--onlyvisible", "--all", "--pid", ui.process.pid, "--name", ".*").split()
                    return next((window for window in windows if window != main_window), None)
                peer_window = ui.wait("independent terminal window", other_window)
                focus(peer_window)
                extent = ui.xdo("getwindowgeometry", "--shell", peer_window).splitlines()
                assert "WIDTH=1400" in extent and "HEIGHT=900" in extent, extent
                if case == "removed":
                    # The original transport used a key removed from Vault. Require a new prompt.
                    accept_key(False)
                copy = pty("copy")
                assert source[0] != copy[0] and source[1] != copy[1], (case, source, copy)
                assert source[3] == "/srv/source work" and copy[3] == "/home/nctclone", (source, copy)
                assert (source[2] != copy[2]) == (case not in ("stable-trust", "temporary")), (case, source, copy)

                # Exercise opposite close orders on the same two live sessions.
                if case != "stable-trust":
                    closing, survivor = (peer_window, copy), (main_window, source)
                else:
                    closing, survivor = (main_window, source), (peer_window, copy)
                focus(closing[0])
                ui.request_close()
                ui.wait("original closed window and remote process released",
                        lambda: ui.find_window() == survivor[0] and not alive(closing[1][0]))
                focus(survivor[0])
                assert pty("after-close") == survivor[1]
                ui.request_close()
                assert ui.process.wait(timeout=15) == 0
                assert not alive(survivor[1][0])
                print(case, "source", source, "copy", copy, "survived", survivor[1][0], flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--electron":
        with ssh_lab["openssh"]() as (container, port, _, password):
            env = {**os.environ, "NETCATTY_PEER_CONTAINER": container, "NETCATTY_PEER_PORT": str(port),
                   "NETCATTY_PEER_PASSWORD": password}
            runner = Path(__file__).with_name("session-window-reference.cjs")
            subprocess.run(["xvfb-run", "-a", "-s", "-screen 0 1440x1000x24", "dbus-run-session", "--",
                            "node", runner, sys.argv[2], sys.argv[3], "--peer-ssh"], env=env, check=True)
    else:
        run_private(exercise, "peer-ssh-x11.py PATH_TO_BINARY")
