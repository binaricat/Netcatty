"""Check same-host SSH duplication, source-channel reuse, and cold restore in real GPUI windows."""
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

from native_x11 import native_window, run_private


def load_fixture(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
    fixture = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fixture)
    return fixture


def exercise(binary, profile):
    ssh = load_fixture("remote-copy-x11")
    with ssh.openssh() as (container, port, _, password):
        def read(path):
            return ssh.docker("exec", container, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", path)

        def accepted():
            return set(re.findall(r"Accepted password for nctclone from \S+ port (\d+) ssh2",
                                  read("/tmp/remote-copy-sshd.log")))

        host = {"id": "fresh-host", "label": "Restore source", "protocol": "ssh", "hostname": "127.0.0.1",
                "username": "nctclone", "port": port, "password": password, "authMethod": "password",
                "os": "linux", "tags": []}
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {"systemPrefs": {"restoreTerminalCwd": True},
            "terminalSettings": {"verifyHostKeys": False, "startupCommandDelayMs": 0}}}))
        restore = profile / "session-restore.json"

        def state():
            return json.loads(restore.read_text())

        def pane(tab_id):
            return next(iter(state()["workspaces"][tab_id]["panes"].values()))

        def report(ui, label, directory=None):
            marker = "/tmp/netcatty-" + label
            cmd = ""
            if directory:
                cmd = f"cd '{directory}' && printf '\\033]7;file://localhost{directory.replace(' ', '%%20')}\\007' && "
            cmd += '{ echo "$SSH_CONNECTION"; pwd -P; tty; id -un; } > ' + marker
            due = 0

            def result():
                nonlocal due
                rows = read(marker).splitlines()
                if len(rows) == 4:
                    return rows
                if time.monotonic() >= due:
                    ui.click(360, 360)
                    subprocess.run(["xclip", "-selection", "clipboard", "-in"], input=cmd, text=True,
                                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                    ui.key("ctrl+shift+v")
                    ui.key("Return")
                    due = time.monotonic() + 1

            rows = ui.wait(label, result)
            assert rows[0].endswith(" 22") and rows[-1] == "nctclone", rows
            assert rows[0].split()[1] in accepted(), rows
            print(label, rows, flush=True)
            return rows

        def wait_for_remote_directory(ui, path):
            # Wait without writing to the interactive terminal. Input while the shell
            # prompt is still starting can legitimately defer the queued restore cd.
            def shell_in_directory():
                paths = ssh.docker("exec", "-u", "nctclone", container, "sh", "-c",
                    """ps -u nctclone -o pid=,tty=,comm= | while read pid tty name; do
                        if [ "$tty" != '?' ] && [ "$name" = sh ]; then
                            /usr/bin/readlink "/proc/$pid/cwd"; fi; done""")
                return path in paths.splitlines()
            ui.wait("remote shell entered " + path, shell_in_directory)

        def menu(ui, x, action):
            ui.open_menu(x, 22, action)
            ui.click_control("menu item", action)

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts or tabs")
            ui.type_text(host["label"])
            ui.wait("matching host", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            time.sleep(.2)
            ui.key("Return")
            ui.control("toggle button", "Compose Bar")
            original = report(ui, "original")
            menu(ui, 153, "Duplicate Session")
            ui.wait("duplicate tab", lambda: len(state()["tabs"]) == 2)
            duplicate_id = state()["activeTabId"]
            duplicate = report(ui, "duplicate", "/srv/source work")
            assert original[0] != duplicate[0] and original[2] != duplicate[2]
            ui.wait("duplicate cwd", lambda: pane(duplicate_id).get("lastCwd") == duplicate[1])
            assert pane(duplicate_id).get("requireFreshConnection") is True
            assert next(t for t in state()["tabs"] if t["tabId"] == duplicate_id)["requireFreshConnection"] is True
            menu(ui, 300, "Copy Tab")
            ui.wait("copy child tab", lambda: len(state()["tabs"]) == 3)
            child_id = state()["activeTabId"]
            child = report(ui, "ordinary-copy")
            assert child[0:2] == duplicate[0:2] and child[2] != duplicate[2], (child, duplicate)
            assert len(accepted()) == 2, accepted()
            report(ui, "child-cwd", "/srv/other work")
            ui.wait("child cwd", lambda: pane(child_id).get("lastCwd") == "/srv/other work")
            assert "requireFreshConnection" not in pane(child_id)
            ui.request_close()
            ui.process.wait(timeout=10)

        with native_window(binary) as ui:
            ui.control("toggle button", "Compose Bar")
            assert state()["activeTabId"] == child_id
            ui.wait("all three restored SSH tabs authenticated without actions", lambda: len(accepted()) == 5)
            wait_for_remote_directory(ui, "/srv/other work")
            child_reopened = report(ui, "child-reopened")
            assert child_reopened[1] == "/srv/other work", child_reopened
            ui.click(300, 22)
            ui.wait("select original duplicate", lambda: state()["activeTabId"] == duplicate_id)
            duplicate_reopened = report(ui, "duplicate-reopened")
            assert duplicate_reopened[1] == "/home/nctclone", duplicate_reopened
            assert len({original[0], duplicate[0], child_reopened[0], duplicate_reopened[0]}) == 4
            assert len(accepted()) == 5, accepted()
            assert pane(duplicate_id)["requireFreshConnection"]
            print("Five authenticated TCP connections on one SSH server. All three restored tabs opened separate connections. The ordinary child reused its source's "
                  "authenticated transport before restart and restored its directory after restart. "
                  "The duplicate reauthenticated in its login directory.", flush=True)

            ui.request_close()
            ui.process.wait(timeout=10)

        # Older native snapshots persisted username@hostname and the effective port.
        # Keep the valid address but remove the Vault entry and every newer target object.
        saved = state()
        ordinary_pane = pane(child_id)
        for record in saved["tabs"] + [p for ws in saved["workspaces"].values() for p in ws["panes"].values()]:
            record.pop("networkTarget", None)
        assert pane(duplicate_id)["address"] == "nctclone@127.0.0.1"
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [], "keys": [], "snippets": [], "syncedAt": 0}}))
        restore.write_text(json.dumps(saved))
        with native_window(binary) as ui:
            ui.control("toggle button", "Compose Bar")
            ui.click_control(None, "Enter password")
            assert len(accepted()) == 5
            ui.type_text(password)
            ui.key("Return")
            legacy = report(ui, "legacy-deleted")
            assert legacy[1] == "/home/nctclone" and len(accepted()) == 6, legacy
            print("Legacy saved address and port reached the original account; deleting its Vault entry "
                  "required a new password before the sixth authenticated login.", flush=True)

            ui.request_close()
            ui.process.wait(timeout=10)

        # Losing the Vault record after a saved launch is different from opening an
        # explicitly temporary connection. Rewriting the archive must preserve its host id.
        assert pane(duplicate_id)["hostId"] == host["id"]
        with native_window(binary) as ui:
            ui.control("toggle button", "Compose Bar")
            ui.click_control(None, "Enter password")
            ui.type_text(password)
            ui.key("Return")
            assert report(ui, "deleted-reopened-again")[1] == "/home/nctclone"

        directory = "restore space's case"
        ssh.docker("exec", "-u", "nctclone", container, "mkdir", "-p", "/home/nctclone/" + directory)
        template = next(t for t in saved["tabs"] if t["tabId"] == child_id)
        workspace = saved["workspaces"][child_id]
        workspace["panes"][workspace["focusedSessionId"]] = ordinary_pane
        saved.update({"tabs": [template], "activeTabId": child_id, "workspaces": {child_id: workspace}})
        for label, hosts, recorded, fresh, expected in [
            ("saved-home", [host], "~/" + directory, False, "/home/nctclone/" + directory),
            ("deleted-absolute", [], "/srv/source work", False, "/srv/source work"),
            ("deleted-home", [], "~/" + directory, False, "/home/nctclone/" + directory),
            ("deleted-fresh", [], "~/" + directory, True, "/home/nctclone"),
            ("saved-network", [{**host, "deviceType": "network"}], "/srv/source work", False, "/home/nctclone"),
        ]:
            for record in [template, ordinary_pane]:
                record["lastCwd"] = recorded
                record["requireFreshConnection"] = fresh
            (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
                "hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0}}))
            restore.write_text(json.dumps(saved))
            with native_window(binary) as ui:
                ui.control("toggle button", "Compose Bar")
                if not hosts:
                    ui.click_control(None, "Enter password")
                    ui.type_text(password)
                    ui.key("Return")
                wait_for_remote_directory(ui, expected)
                assert report(ui, label)[1] == expected
                ui.request_close()
                ui.process.wait(timeout=10)

    telnet_restore(binary, profile / "telnet-restore")


def telnet_restore(binary, root):
    root.mkdir()
    os.environ["NETCATTY_UI_TEST_PROFILE"] = str(root)
    telnet = load_fixture("remote-copy-telnet-x11")
    connections = []
    with telnet.service(connections, query_cursor=True) as (port, original), telnet.service(connections, query_cursor=True) as (new_port, edited):
        host = {"id": "telnet", "label": "Cold Telnet", "protocol": "telnet", "hostname": "127.0.0.1",
                "port": port, "telnetPort": port, "username": "lab", "os": "linux", "tags": []}
        vault = root / "vault.json"
        def write_hosts(hosts):
            vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
                "hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0}}))

        def send(ui, line, stream):
            ui.control("toggle button", "Compose Bar")
            # A CPR reply to the server's cursor-position query proves the terminal
            # parsed its first prompt and its return path is live before typing.
            ui.wait("terminal replied to the server cursor query", lambda:
                    re.search(rb"\x1b\[\d+;\d+R", bytes(stream)))
            ui.click(360, 360)
            ui.type_text(line)
            ui.key("Return")
            ui.wait("first input reached the selected Telnet socket", lambda: line.encode() in stream)
            assert stream.count(line.encode()) == 1

        write_hosts([host])
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            field = ui.control("entry", "Search hosts or tabs")
            ui.type_text(host["label"])
            ui.wait("matching Telnet host", lambda: ui.atspi.Text.get_text(field, 0, -1) == host["label"])
            time.sleep(.2)
            ui.key("Return")
            ui.wait("original Telnet socket", lambda: len(original) == 1)
            send(ui, "SOURCE", original[0])
            ui.request_close()
            ui.process.wait(timeout=10)
        restore = root / "session-restore.json"
        archived = json.loads(restore.read_text())
        host["telnetPort"] = new_port
        write_hosts([host])
        with native_window(binary) as ui:
            ui.control("toggle button", "Compose Bar")
            ui.wait("edited Telnet port", lambda: len(edited) == 1)
            send(ui, "EDITED", edited[0])
            assert len(original) == 1
            ui.request_close()
            ui.process.wait(timeout=10)
        for record in archived["tabs"] + [p for ws in archived["workspaces"].values() for p in ws["panes"].values()]:
            record.pop("networkTarget", None)
        write_hosts([])
        restore.write_text(json.dumps(archived))
        with native_window(binary) as ui:
            ui.control("toggle button", "Compose Bar")
            ui.wait("legacy original Telnet port", lambda: len(original) == 2)
            send(ui, "LEGACY", original[-1])
            assert len(edited) == 1
            print("Saved Telnet restored to its edited dedicated port; deleted legacy Telnet restored "
                  "to its recorded address and port. Distinct sockets received each command.", flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--reference":
        ssh = load_fixture("remote-copy-x11")
        with ssh.openssh() as (container, port, _, password):
            ssh.docker("exec", "-u", "nctclone", container, "mkdir", "-p", "/home/nctclone/restore space's case")
            host = {"id": "saved", "label": "Restore source", "protocol": "ssh", "hostname": "127.0.0.1",
                    "username": "nctclone", "port": port, "password": password, "authMethod": "password",
                    "os": "linux", "tags": []}
            env = dict(os.environ, NETCATTY_CWD_FIXTURE=json.dumps(host), NETCATTY_CWD_SERVER=container)
            subprocess.run(["xvfb-run", "-a", "node", str(Path(__file__).with_name("restore-cwd-reference.cjs")),
                            sys.argv[2]], env=env, check=True)
    else:
        run_private(exercise, "usage: remote-copy-restore-x11.py BINARY or --reference ELECTRON_CHECKOUT")
