"""Check which credentials the real Mosh split and copy entry points use after deleting a saved host."""
import importlib.util
import json
import os
from pathlib import Path
import sys

from native_x11 import native_window, run_private

spec = importlib.util.spec_from_file_location("cold_mosh", Path(__file__).with_name("cold-mosh-x11.py"))
mosh = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mosh)


def wait_connected(ui, panes):
    # A connecting terminal disables Reconnect. A disconnected one disables Disconnect.
    # Wait for the view to handle Connected as well as the remote shell to handle login.
    def ready():
        controls = [node for node in ui.elements() if node.get_role_name() == "button"
                    and node.get_name() in ("Reconnect", "Disconnect")]
        return len(controls) >= panes * 2 and all(
            node.get_state_set().contains(ui.atspi.StateType.ENABLED) for node in controls
        )
    ui.wait("connected terminal toolbar for each visible pane", ready)


def exercise(binary, profile):
    client = mosh.official_client()
    os.environ["PATH"] = str(client.parent) + os.pathsep + os.environ["PATH"]
    actions = ["Copy Tab", "Duplicate Session", "Copy Tab to New Window", "Split", "Copy Workspace"]
    for index, action in enumerate(actions):
        with mosh.mosh_service() as (cid, host):
            def log():
                return mosh.docker("exec", cid, "cat", "/tmp/mosh-ssh.log")

            def read(path):
                return mosh.docker("exec", cid, "sh", "-c", 'test ! -f "$1" || cat "$1"', "marker", path)

            tab = {"tabId": "mosh", "title": "Mosh loopback", "protocol": "mosh", "hostId":"mosh",
                   "address":"moshlab@127.0.0.1", "selectedPort":host["port"]}
            archive = {"tabs":[tab], "activeTabId":"mosh", "savedAtMs":0}
            # Even a single-pane explicit workspace uses the workspace Copy Tab handler.
            if action == "Copy Workspace":
                sid = "mosh-workspace-pane"
                archive["workspaces"] = {"mosh":{"root":{"type":"pane", "id":"leaf", "sessionId":sid},
                    "focusedSessionId":sid, "viewMode":"split", "explicitWorkspace":True,
                    "panes":{sid:{**tab,"tabId":sid}}}}
            (profile/"session-restore.json").write_text(json.dumps(archive))
            vault = profile/"vault.json"
            vault.write_text(json.dumps({"schemaVersion":1, "payload":{
                "hosts":[host], "keys":[], "snippets":[], "syncedAt":0}}))
            (profile/"settings.json").write_text(json.dumps({"settings":{"showSftpTab":False,"hotkeyScheme":"pc",
                "systemPrefs":{"restorePreviousSession":True},"terminalSettings":{"verifyHostKeys":False}}}))
            with native_window(binary) as ui:
                ui.control("toggle button","Compose Bar")
                ui.wait("source Mosh interactive shell", lambda: read("/tmp/netcatty-mosh-ready") == "shell-ready")
                assert log().count("Accepted password for moshlab") == 1
                wait_connected(ui, 1)
                ui.click(870,390)
                ui.type_text("tty >/tmp/netcatty-mosh-source-tty")
                ui.key("Return")
                source_tty = ui.wait("source shell reported its own PTY", lambda:read("/tmp/netcatty-mosh-source-tty"))
                assert source_tty.startswith("/dev/pts/"), source_tty
                ui.click(16,22)
                ui.control("frame","Vaults")
                ui.open_menu(440,220,"Delete")
                ui.click_control("menu item","Delete")
                dialog = ui.wait("delete confirmation", lambda: next((n for n in ui.elements()
                    if n.get_role_name() == "dialog" and "Delete Host" in n.get_name()), None))
                bounds = dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(bounds.x+bounds.width-42,bounds.y+bounds.height-35)
                ui.wait("persisted host deletion",lambda:not json.loads(vault.read_text())["payload"]["hosts"])
                tab_node = ui.control("page tab", "Mosh loopback")
                box = tab_node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                tx, ty = box.x+box.width/2, box.y+box.height/2
                ui.click(tx,ty)
                ui.control("toggle button","Compose Bar")
                mosh.docker("exec",cid,"rm","-f","/tmp/netcatty-mosh-ready")
                main = ui.window
                if action == "Split":
                    ui.click(870,390)
                    ui.key("ctrl+shift+d")
                else:
                    label = "Copy Tab" if action == "Copy Workspace" else action
                    ui.open_menu(tx,ty,label)
                    ui.click_control("menu item",label)
                if action == "Copy Tab to New Window":
                    def popup():
                        windows = ui.xdo("search","--all","--onlyvisible","--pid",ui.process.pid,"--name",".*").split()
                        return next((w for w in windows if w != main), None)
                    ui.window = ui.wait("dedicated Mosh window",popup)
                    ui.xdo("windowfocus","--sync",ui.window)
                ui.control(None,"Enter password")
                assert log().count("Accepted password for moshlab") == 1
                ui.click_control(None,"Enter password")
                ui.type_text(host["password"])
                ui.key("Return")
                ui.wait("fresh clone authentication",lambda:log().count("Accepted password for moshlab") == 2)
                ui.wait("new Mosh login shell",lambda:read("/tmp/netcatty-mosh-ready") == "shell-ready")
                ui.wait("completed credential prompt",lambda:ui.find(None,"Enter password") is None)
                wait_connected(ui, 2 if action == "Split" else 1)
                output = "/tmp/netcatty-mosh-copy-" + str(index)
                if action == "Copy Tab to New Window":
                    geometry = dict(line.split("=",1) for line in ui.xdo("getwindowgeometry","--shell",ui.window).splitlines())
                    ui.click(int(geometry["WIDTH"])/2,int(geometry["HEIGHT"])/2)
                else:
                    ui.click(930 if action == "Split" else 870,390)
                ui.type_text("{ id -un; tty; echo copy; } >>" + output)
                ui.key("Return")
                proof = ui.wait("cloned UDP shell input", lambda:read(output))
                user, tty, result = proof.splitlines()
                assert user == "moshlab" and tty.startswith("/dev/pts/") and result == "copy", proof
                assert tty != source_tty, (action, source_tty, tty)
                print(action, "required fresh authentication for", user, "and opened", tty, "from", source_tty, flush=True)
                if ui.window != main:
                    ui.request_close()
                    ui.window = main
                    ui.xdo("windowfocus","--sync",main)
                ui.request_close()
                ui.process.wait(timeout=10)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1]=="--reference":
        mosh.reference(Path(sys.argv[2]).resolve(strict=True), False, copy=True)
    else:
        run_private(exercise,"mosh-copy-x11.py BINARY or --reference ELECTRON_CHECKOUT")
