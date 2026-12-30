"""Exercise a restorable workspace containing both temporary SSH terminals and local shells."""
import importlib.util
import json
import os
import subprocess
import sys
from pathlib import Path
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    spec = importlib.util.spec_from_file_location("ssh_fixture", Path(__file__).with_name("remote-copy-x11.py"))
    ssh = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ssh)
    local = {"id": "permanent-local", "label": "Saved Local", "protocol": "local", "hostname": "localhost",
             "username": "", "os": "linux", "tags": [], "localShell": "/bin/sh"}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [local], "keys": [], "snippets": [], "syncedAt": 0}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {"terminalSettings": {"verifyHostKeys": False, "disconnectedNoticeMode": "dialog"}}}))
    archive = profile / "session-restore.json"

    def state():
        return json.loads(archive.read_text())

    def bars(ui, count):
        nodes = [n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                 for n in ui.elements() if n.get_role_name() == "toggle button" and n.get_name() == "Compose Bar"]
        if len(nodes) == count:
            return [(b.x+6, b.y+b.height+40) for b in sorted(nodes, key=lambda b: (b.x, b.y))]

    with ssh.openssh() as (container, port, _, password):
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            direct = f"ssh -p {port} nctclone@127.0.0.1"
            ui.type_text(direct)
            ui.wait("quick SSH target", lambda: ui.atspi.Text.get_text(search, 0, -1) == direct)
            time.sleep(.2)
            ui.key("Return")
            field = ui.wait("SSH protocol port", lambda: next((n for n in ui.elements()
                if n.get_role_name() == "entry" and n.get_text_iface() and ui.atspi.Text.get_text(n, 0, -1) == str(port)), None))
            bounds = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(bounds.x + 4, bounds.y + bounds.height // 2)
            ui.key("Return")
            ui.click_control("entry", "root")
            ui.key("Return")
            ui.click_control(None, "Password (optional)")
            ui.type_text(password)
            ui.key("Return")
            ui.control("toggle button", "Compose Bar")
            ui.wait("authenticated temporary connection", lambda: "Accepted password for nctclone" in
                    ssh.docker("exec", container, "cat", "/tmp/remote-copy-sshd.log"))
            ui.click(360, 360)
            ui.key("ctrl+shift+d")
            ui.wait("two real temporary panes", lambda: bars(ui, 2))
            assert not state()["tabs"] and not state().get("workspaces")
            ui.open_menu(160, 22, "Add Session to Workspace")
            ui.click_control("menu item", "Add Session to Workspace")
            ui.control("entry", "Search hosts, tags, or local shells...")
            ui.key("space")
            ui.click_control(None, "Saved Local")
            ui.control("button", "Add 2")
            ui.key("ctrl+Return")
            live = ui.wait("four visible panes", lambda: bars(ui, 4))
            ui.wait("two real local PTYs", lambda: len(ui.pty_masters()) == 2)
            ui.wait("restorable workspace", lambda: len(state()["tabs"]) == 1)
            workspace_id = state()["activeTabId"]

            def layout():
                return state()["workspaces"][workspace_id]

            ws = layout()
            assert ws["explicitWorkspace"]
            assert ws["root"]["type"] == "split" and ws["root"]["sizes"] == [.5, .5], ws["root"]
            ids = [node["sessionId"] for node in ws["root"]["children"]]
            assert len(ids) == len(ws["panes"]) == 2
            assert [ws["panes"][sid].get("hostId") for sid in ids] == [None, local["id"]]
            assert all(pane["protocol"] == "local" and not pane.get("networkTarget")
                       and not pane.get("selectedPort") for pane in [*ws["panes"].values(), *state()["tabs"]])
            for token in ("nctclone", "127.0.0.1", password):
                assert token not in archive.read_text(), token if token != password else "persisted password"
            # Clicking an excluded pane leaves the first surviving pane as the persisted focus.
            ui.click(*live[0])
            ui.wait("first surviving pane gets focus fallback", lambda: layout()["focusedSessionId"] == ids[0])
            ui.click(*live[-1])
            ui.wait("saved local focus preserved", lambda: layout()["focusedSessionId"] == ids[-1])
            assert all(sid in ids for sid in layout().get("focusSessionOrder", []))
            ui.request_close()
            ui.process.wait(timeout=10)
        with native_window(binary) as ui:
            restored = ui.wait("restored two local panes", lambda: bars(ui, 2))
            ui.wait("reopened both local PTYs", lambda: len(ui.pty_masters()) == 2)
            assert state()["activeTabId"] == workspace_id
            assert layout()["focusedSessionId"] == ids[-1]
            for i, (x, y) in enumerate(restored):
                marker = profile / f"local-{i}"
                ui.click(x, y)
                ui.type_text(f"echo $$ > {marker}")
                ui.key("Return")
                ui.wait("write from restored local shell", marker.is_file)
            assert (profile / "local-0").read_text() != (profile / "local-1").read_text()
            for n in (2, 1):
                x, y = ui.wait("remaining local panes", lambda: bars(ui, n))[-1]
                ui.click(x, y)
                ui.type_text("exit")
                ui.key("Return")
                ui.click_control("button", "Close session")
                ui.wait("removed exited pane", lambda: len(layout()["panes"]) == n-1)
            ui.control(None, "No terminals in this workspace")
            assert not layout()["root"]["children"] and not layout().get("focusedSessionId")
            ui.request_close()
            ui.process.wait(timeout=10)
        with native_window(binary) as ui:
            ui.control(None, "No terminals in this workspace")
            assert state()["activeTabId"] == workspace_id and not layout()["panes"] and not ui.pty_masters()
        print("Dropped two temporary SSH panes and all their target data, preserved both local PTYs, normalized "
              "split order and focus, and reopened the explicitly emptied workspace with its original id.", flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--reference":
        entry = Path(__file__).with_name("remote-copy-restore-x11.py")
        subprocess.run([sys.executable, str(entry), "--reference", sys.argv[2]],
                       env=dict(os.environ, NETCATTY_MIXED_RESTORE="1"), check=True)
    else:
        run_private(exercise, "usage: workspace-mixed-restore-x11.py BINARY or --reference ELECTRON_CHECKOUT")
