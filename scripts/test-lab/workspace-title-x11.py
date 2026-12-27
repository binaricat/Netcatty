"""Check merged, renamed and legacy workspace titles across normal Linux restarts."""
import json
from pathlib import Path

from native_x11 import native_window, run_private


def exercise(binary, profile):
    hosts, tabs = [], []
    for name in ("Alpha", "Beta"):
        directory = profile / name
        directory.mkdir()
        local = {"protocol": "local", "localShell": "/bin/sh", "localStartDir": str(directory)}
        hosts.append({**local, "id": name, "label": name, "hostname": "localhost",
                      "username": "", "tags": [], "os": "linux"})
        tabs.append({**local, "tabId": name, "title": name, "address": "localhost", "hostId": name})
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0}}))
    archive = profile / "session-restore.json"
    archive.write_text(json.dumps({"tabs": tabs, "activeTabId": "Alpha", "savedAtMs": 0}))

    def close(ui):
        ui.request_close()
        assert ui.process.wait(timeout=10) == 0
        saved = json.loads(archive.read_text())
        assert saved["activeTabId"] == "Alpha" and len(saved["tabs"]) == 1
        ws = saved["workspaces"]["Alpha"]
        assert ws["focusedSessionId"] == "sess-Beta" and ws["viewMode"] == "split"
        assert ws["root"]["direction"] == "horizontal" and ws["root"]["sizes"] == [.5, .5]
        assert [c["sessionId"] for c in ws["root"]["children"]] == ["sess-Alpha", "sess-Beta"]
        return ws

    with native_window(binary) as ui:
        ui.wait("two local terminals", lambda: len(ui.pty_masters()) == 2)
        ui.control("page tab", "Beta")
        ui.xdo("mousemove", "--window", ui.window, 300, 22, "mousedown", 1, "sleep", ".15",
               "mousemove", "--window", ui.window, 315, 26, "sleep", ".15",
               "mousemove", "--window", ui.window, 1110, 330, "sleep", ".15",
               "mousemove", "--window", ui.window, 1180, 335, "sleep", ".3", "mouseup", 1)
        ui.control("page tab", "Alpha/Beta")
        ui.click(1040, 330)
        original = close(ui)
        assert original.get("generatedTitle") is True and not original.get("customName"), original

    for case, title in (("merged", "Alpha/Beta"), ("named", "Workspace"), ("legacy", "Beta +1")):
        if case == "legacy":
            saved = json.loads(archive.read_text())
            del saved["workspaces"]["Alpha"]["customName"]
            archive.write_text(json.dumps(saved))
        with native_window(binary) as ui:
            ui.wait("restored terminals", lambda: len(ui.pty_masters()) == 2)
            ui.control("page tab", title)
            ui.type_text("pwd > " + case)
            ui.key("Return")
            marker = profile / "Beta" / case
            ui.wait("first command in Beta", lambda: marker.exists() and marker.read_text().strip())
            assert Path(marker.read_text().strip()) == marker.parent and not (profile / "Alpha" / case).exists()
            if case == "merged":
                ui.open_menu(160, 22, "Rename")
                # A mouse click over the left pane can change focus before we save.
                ui.activate_menu_item_with_keyboard("Rename")
                ui.control("dialog", "Rename workspace")
                ui.key("ctrl+a")
                ui.type_text("Workspace")
                ui.key("Return")
                ui.control("page tab", "Workspace")
            ws = close(ui)
            assert ws["root"] == original["root"] and "generatedTitle" not in ws
            assert ws.get("customName") == (None if case == "legacy" else "Workspace")
            print(case, title, "Beta input and split restored")


if __name__ == "__main__":
    run_private(exercise, __doc__)
