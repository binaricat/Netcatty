"""Record a shortcut from the History panel and verify the saved command after restart."""
import json
import os
from pathlib import Path
import runpy
import time

from native_x11 import native_window, run_private


def exercise(binary, profile, remote=None):
    sid = "history-proof"
    command = "printf 'history proof'"
    peer = {"id": "peer", "label": "Occupied shortcut", "command": "pwd", "shortkey": "Ctrl + Shift + Q"}
    restore = {
        "tabs": [{"tabId": sid, "title": "History proof", "protocol": "local",
                  "address": "localhost", "localShell": "/bin/bash"}],
        "activeTabId": sid, "workspaces": {}, "savedAtMs": 0,
    }
    vault = profile / "vault.json"
    initial = {
        "schemaVersion": 1, "payload": {"hosts": [], "keys": [], "snippets": [peer]},
        "shellHistory": [{"id": "row", "hostId": sid, "hostLabel": "Proof host", "sessionId": sid,
                          "timestamp": 1800000000000, "command": command}],
    }
    settings = {"hotkeyScheme": "pc"}
    if remote is None:
        (profile / "session-restore.json").write_text(json.dumps(restore))
    else:
        container, port, password, docker = remote
        host = {"id": sid, "label": "History proof SSH", "protocol": "ssh", "hostname": "127.0.0.1",
                "username": "nctclone", "port": port, "authMethod": "password", "password": password,
                "autoOpenSftpPanel": False, "tags": [], "os": "linux"}
        initial["payload"]["hosts"].append(host)
        del initial["shellHistory"]
        settings["terminalSettings"] = {"verifyHostKeys": False}
        docker("exec", "-u", "nctclone", container, "sh", "-ec", 'printf "%s\n" "$1" > ~/.bash_history', "sh", command)
    vault.write_text(json.dumps(initial))
    (profile / "settings.json").write_text(json.dumps({"settings": settings}))

    def saved():
        return json.loads(vault.read_text())["payload"]["snippets"]

    with native_window(binary) as ui:
        if remote is None:
            ui.wait("local login shell", ui.pty_masters)
        else:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"])
            ui.wait("saved SSH host filter", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            time.sleep(.2)
            ui.key("Return")
            ui.wait("authenticated SSH shell", lambda: "Starting session: shell" in
                    docker("exec", container, "cat", "/tmp/remote-copy-sshd.log"))
        ui.click_control("button", "Open SFTP")
        ui.click_control("button", "History")
        search = ui.control("entry", "Search history...")
        r = search.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        if remote is None:
            ui.click(r.x + 83, r.y + 38)
        def save_buttons():
            return sorted((bounds.y + bounds.height // 2, bounds.x + bounds.width // 2)
                          for element in ui.elements()
                          if element.get_role_name() == "button" and element.get_name() == "Save as snippet"
                          if (bounds := element.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)).width > 0)

        def click_save_button(detail=False):
            buttons = ui.wait("named History Save as snippet action", lambda: save_buttons()
                              if not detail or len(save_buttons()) >= 2 else None)
            y, x = buttons[-1 if detail else 0]
            ui.xdo("mousemove", "--window", ui.window, x, y)
            time.sleep(.15)
            ui.click(x, y)
            return y

        row_y = click_save_button()
        dialog = ui.control("dialog", "New Snippet")
        bounds = dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        assert bounds.width == 672 and bounds.height <= 720
        print("History dialog dimensions", bounds.width, bounds.height, flush=True)
        ui.key("ctrl+Return")
        assert ui.find("dialog", "New Snippet") and saved() == [peer]
        # The saved label proves where these keys landed without clicking the input.
        ui.type_text("From History")
        ui.click_control("button", "Click to set shortcut")
        ui.key("ctrl+j")
        ui.control(None, "This shortcut conflicts with Quick Switch")
        assert not ui.find("dialog", "Quick Switcher")
        ui.key("ctrl+shift+q")
        ui.control(None, "This shortcut is already used by snippet: Occupied shortcut")
        ui.key("Escape")
        ui.control("button", "Click to set shortcut")
        assert saved() == [peer]
        ui.click_control("button", "Click to set shortcut")
        ui.key("ctrl+alt+9")
        ui.control("button", "Ctrl + Alt + 9")
        assert saved() == [peer]
        ui.click_control("button", "Save")
        rows = ui.wait("new snippet on disk", lambda: saved() if len(saved()) == 2 else None)
        assert peer in rows
        created = next(item for item in rows if item["id"] != peer["id"])
        assert (created["command"], created["label"], created["shortkey"]) == (
            command, "From History", "Ctrl + Alt + 9")
        ui.wait("editor closed", lambda: not ui.find("dialog", "New Snippet"))
        # Expand the same entry. Its detail strip has its own save icon.
        ui.click(r.x - 12, row_y)
        click_save_button(detail=True)
        ui.control("dialog", "New Snippet")
        ui.click_control("button", "Click to set shortcut")
        ui.key("ctrl+alt+9")
        ui.control(None, "This shortcut is already used by snippet: From History")
        ui.key("Escape")
        ui.control("button", "Click to set shortcut")
        ui.key("Escape")
        ui.wait("cancelled details without saving", lambda: not ui.find("dialog", "New Snippet"))
        assert saved() == rows
        click_save_button(detail=True)
        ui.control("dialog", "New Snippet")
        ui.click_control("entry", "Action description")
        ui.type_text("History keyboard save")
        ui.key("ctrl+Return")
        rows = ui.wait("saved using Ctrl+Enter", lambda: saved() if len(saved()) == 3 else None)
        assert any(item["label"] == "History keyboard save" and item["command"] == command for item in rows)
    with native_window(binary) as ui:
        ui.wait("cold-started application", ui.find_window)
        assert saved() == rows
    print("History retained the source command, rejected both conflicts, and saved only on explicit Save.", flush=True)


def verify(binary, profile):
    if os.environ.get("NETCATTY_HISTORY_SNIPPET_TEST_SSH") == "1":
        lab = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
        with lab["openssh"]() as (container, port, _, password):
            exercise(binary, profile, (container, port, password, lab["docker"]))
    else:
        exercise(binary, profile)


if __name__ == "__main__":
    run_private(verify, __doc__)
