"""Verify that the first command after a rapid tab and terminal click reaches the selected local PTY.

Usage: python3 scripts/test-lab/terminal-tab-focus-x11.py target/debug/netcatty-gpui
Requires the same X11 accessibility tools as workspace-add-x11.py.
"""
import json
from pathlib import Path
from shlex import quote

from native_x11 import native_window, run_private


def exercise(binary, profile):
    restore = profile / "session-restore.json"
    targets = {}
    hosts = []
    for label in ("First", "Second"):
        directory = profile / label
        directory.mkdir()
        host = {"id": label, "label": label, "protocol": "local", "hostname": "localhost", "username": "",
                "tags": [], "os": "linux", "localShell": "/bin/sh", "localStartDir": str(directory)}
        hosts.append(host)
        targets[label] = {"tabId": label, "title": label, "protocol": "local", "address": "localhost",
                          "hostId": label, "localShell": "/bin/sh", "localStartDir": str(directory)}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0}}))
    for workspace in (False, True):
        layouts = {}
        tabs = []
        for label, target in targets.items():
            sid = "pane-" + label
            explicit = workspace and label == "Second"
            tab_id = ("ws-" if explicit else "tab-") + label.lower()
            tabs.append({**target, "tabId": tab_id})
            layouts[tab_id] = {"explicitWorkspace": explicit, "customName": label if explicit else None,
                              "viewMode": "focus" if explicit else "split", "focusedSessionId": sid,
                              "root": {"type": "pane", "sessionId": sid, "id": "leaf-" + label},
                              "panes": {sid: {**target, "tabId": sid}}}
        restore.write_text(json.dumps({"activeTabId": "tab-first", "tabs": tabs, "workspaces": layouts, "savedAtMs": 0}))
        with native_window(binary) as ui:
            ui.control("frame", "First")
            ui.wait("two ready shells", lambda: len(ui.pty_masters()) == 2)
            for index in range(6):
                label, tab_x = ("First", 153) if index % 2 else ("Second", 303)
                marker = profile / f"key-{int(workspace)}-{index}"
                ui.xdo("mousemove", "--window", ui.window, tab_x, 22, "mousedown", 1, "mouseup", 1,
                       "sleep", ".02", "mousemove", "--window", ui.window, 760, 380, "mousedown", 1, "mouseup", 1)
                ui.type_text("{ tty; pwd -P; } > " + quote(str(marker)))
                ui.key("Return")
                ui.wait("selected logical tab", lambda: json.loads(restore.read_text())["activeTabId"] == tabs[0 if label == "First" else 1]["tabId"])
                ui.wait("first typed command on " + label, lambda: marker.exists() and len(marker.read_text().splitlines()) == 2)
                tty, directory = marker.read_text().splitlines()
                assert tty.startswith("/dev/pts/") and int(Path(tty).name) in ui.pty_masters()
                assert Path(directory) == profile / label, (workspace, index, label, tty, directory)
                print("workspace" if workspace else "standalone", index, label, tty, directory, flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
