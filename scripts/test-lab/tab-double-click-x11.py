"""Check terminalSettings.tabDoubleClickBehavior in actual GPUI session and workspace tabs."""
import json
from pathlib import Path
from shlex import quote

from native_x11 import native_window, run_private


def exercise(binary, profile):
    restore = profile / "session-restore.json"
    host = {"id": "shell", "label": "Saved shell", "username": "", "hostname": "localhost",
            "protocol": "local", "localShell": "/bin/sh", "localStartDir": str(profile),
            "os": "linux", "tags": []}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))

    def snapshot():
        return json.loads(restore.read_text())

    def report(ui, filename):
        target = profile / filename
        ui.click(750, 390)
        ui.type_text("{ tty; pwd -P; } > " + quote(str(target)))
        ui.key("Return")
        ui.wait("terminal input " + filename, lambda: target.exists() and len(target.read_text().splitlines()) == 2)
        tty, path = target.read_text().splitlines()
        assert tty.startswith("/dev/pts/") and Path(path) == profile
        return int(Path(tty).name)

    for mode in ("disabled", "copy", "duplicate", None):
        settings = {} if mode is None else {"tabDoubleClickBehavior": mode}
        (profile / "settings.json").write_text(json.dumps({"settings": {"terminalSettings": settings}}))
        for workspace in (False, True):
            source = "ws-source" if workspace else "tab-source"
            sid = "source-pane" if workspace else "sess-tab-source"
            title = "Workspace" if workspace else host["label"]
            tab = {"tabId": source, "title": title, "protocol": "local", "address": "localhost", "hostId": host["id"]}
            pane = {**tab, "tabId": sid, "title": host["label"],
                    "localShell": host["localShell"], "localStartDir": str(profile)}
            ws = {"explicitWorkspace": workspace, "viewMode": "focus" if workspace else "split",
                  "focusedSessionId": sid, "focusSessionOrder": [sid], "panes": {sid: pane},
                  "root": {"type": "pane", "id": "source-node", "sessionId": sid}}
            if workspace:
                ws["customName"] = title
            restore.write_text(json.dumps({"activeTabId": source, "tabs": [tab],
                                          "workspaces": {source: ws}, "savedAtMs": 0}))
            with native_window(binary) as ui:
                ui.control("frame", title)
                ui.wait("one live source terminal", lambda: len(ui.pty_masters()) == 1)
                name = f"{mode or 'default'}-{source}"
                original = report(ui, "before-" + name)
                assert ui.pty_masters() == {original}
                ui.xdo("mousemove", "--window", ui.window, 153, 22, "click", "--repeat", "2", "1")
                if mode == "disabled":
                    assert report(ui, "after-" + name) == original
                    assert ui.pty_masters() == {original}
                    saved = snapshot()
                    assert saved["activeTabId"] == source and [item["tabId"] for item in saved["tabs"]] == [source]
                else:
                    ui.wait("one new active tab and one additional live shell", lambda:
                            snapshot()["activeTabId"] != source and len(ui.pty_masters()) == 2)
                    saved = snapshot()
                    copy = saved["activeTabId"]
                    assert [item["tabId"] for item in saved["tabs"]] == [source, copy]
                    assert bool(saved["workspaces"][copy].get("explicitWorkspace")) == workspace
                    new_tty = report(ui, "after-" + name)
                    assert ui.pty_masters() == {original, new_tty} and original != new_tty
                    ui.click(153, 22)
                    assert report(ui, "original-" + name) == original
                print(name, "tabs", len(saved["tabs"]), "live terminal count", len(ui.pty_masters()), flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
