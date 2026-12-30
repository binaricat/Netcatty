"""Exercise simultaneous group confirmations, selection and moves in two private Vault windows."""
import json
from pathlib import Path
import runpy
import time

from native_x11 import native_window, run_private

lab = runpy.run_path(str(Path(__file__).with_name("local-reconnect-x11.py")))


def exercise(binary, profile):
    vault = profile / "vault.json"
    source = {"id": "snapshot-host", "label": "Snapshot host", "hostname":"localhost",
              "username":"", "tags":[], "os":"linux", "protocol":"local", "localShell":"/bin/bash",
              "localShellArgs":["--noprofile","--norc"]}
    groups = ["A-only", "B-only", "Folder A", "Folder B"]
    hosts = [source, dict(source, id="alpha", label="Alpha move"),
             dict(source, id="beta", label="Beta move"),
             dict(source, id="kept", label="Existing member", group="B-only")]
    payload = {"hosts": hosts, "keys": [], "snippets": [], "customGroups": groups, "syncedAt": 0}
    vault.write_text(json.dumps({"schemaVersion":1, "payload":payload}))
    def saved():
        return json.loads(vault.read_text())["payload"]
    def locations():
        return {h["id"]: h.get("group") for h in saved()["hosts"]}
    with native_window(binary) as ui:
        lab["open_saved"](ui)
        lab["tab_action"](ui, "Copy Tab to New Window")
        main = lab["focus_popup"](ui)
        peer = ui.window

        def focus(xid):
            ui.window = xid
            ui.xdo("windowraise", xid, "windowfocus", "--sync", xid)
            ui.wait("active X11 window", lambda: ui.xdo("getwindowfocus") == xid)
            time.sleep(.1)

        def ancestry(node):
            panel = False
            while node:
                if node.get_role_name() == "dialog":
                    panel = True
                if node.get_role_name() == "frame":
                    return panel, node.get_state_set().contains(ui.atspi.StateType.ACTIVE)
                node = node.get_parent()
            return panel, False

        def find(name, role, in_dialog=None):
            for n in ui.elements():
                if n.get_name() == name and n.get_role_name() == role:
                    panel, active = ancestry(n)
                    if active and (in_dialog is None or panel == in_dialog):
                        return n

        def click_node(node, button=1):
            rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            assert rect.width > 0 and rect.height > 0, (node.get_name(), rect)
            ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2, button)
            time.sleep(.12)

        def target(name, role="button", *, button=1, inside=None):
            node = ui.wait(f"active {role} {name} in dialog {inside}",
                           lambda: find(name, role, inside))
            click_node(node, button)

        def dialogs(name):
            return [n for n in ui.elements() if n.get_role_name() == "dialog" and n.get_name() == name]

        def count(name, number):
            ui.wait(f"{number} dialogs named {name}", lambda: len(dialogs(name)) == number)

        for xid in (peer, main):
            focus(xid)
            def show_vault():
                if ui.xdo("getwindowname", xid) == "Vaults":
                    return True
                ui.click(16, 22)
                return False
            ui.wait(f"Vault tab active in window {xid}", show_vault)
        ui.wait("two Vault window titles", lambda: sum(n.get_role_name() == "frame" and n.get_name()=="Vaults" for n in ui.elements())==2)

        def deletion(xid, group):
            focus(xid)
            target(group, button=3, inside=False)
            target("Delete", "menu item")
            assert find("Delete Group", "dialog") is not None

        deletion(main, "A-only")
        count("Delete Group",1)
        focus(peer)
        assert not find("Delete Group","dialog")
        deletion(peer, "B-only")
        count("Delete Group",2)
        target("Cancel", inside=True)
        count("Delete Group",1)
        assert saved()["customGroups"] == groups
        focus(main)
        target("Delete", inside=True)
        count("Delete Group",0)
        ui.wait("only main's A group removed", lambda: sorted(saved()["customGroups"]) == sorted(groups[1:]))
        assert locations()["kept"] == "B-only"
        print("B cancelled its own B-only delete while A kept its pending A-only dialog; only A-only was removed",flush=True)

        move = "Move to group (1)"
        def choose_move(xid, label, destination, start=True):
            focus(xid)
            if start:
                target("Multi-select")
                target(label, "check box")
            target(move, inside=False)
            target(destination, inside=True)
        choose_move(main,"Alpha move","Folder A")
        count(move,1)
        focus(peer)
        assert not find(move,"dialog")
        choose_move(peer,"Beta move","Folder B")
        count(move,2)
        target("Cancel",inside=True)
        count(move,1)
        assert locations()["alpha"] is None and locations()["beta"] is None
        choose_move(peer,"Beta move","Folder B",start=False)
        count(move,2)
        target(move,inside=True)
        count(move,1)
        ui.wait("peer committed only its host and target",lambda: locations()["beta"]=="Folder B")
        assert locations()["alpha"] is None
        focus(main)
        target(move,inside=True)
        count(move,0)
        ui.wait("primary kept original selection and destination",lambda: locations()["alpha"]=="Folder A")
        assert locations()["beta"]=="Folder B" and locations()["kept"]=="B-only"
        print("Independent pending moves survived a peer cancel, reopen, B-then-A commit; all three saved host groups verified.",flush=True)

        def enter_rename(xid, group, draft):
            focus(xid)
            target(group, button=3, inside=False)
            target("Rename", "menu item")
            click_node(ui.wait("rename group input", rename_input))
            ui.key("ctrl+a")
            ui.type_text(draft)
            ui.wait("typed rename for " + group, lambda: rename_value() == draft)

        def rename_input():
            return next((n for n in ui.elements() if n.get_role_name() == "entry"
                         and ancestry(n) == (True, True)), None)

        def rename_value():
            node = rename_input()
            return ui.atspi.Text.get_text(node, 0, -1) if node else None

        enter_rename(main, "Folder A", "Folder Alpha")
        count("Rename Group", 1)
        enter_rename(peer, "Folder B", "Folder Beta")
        count("Rename Group", 2)
        ui.key("Escape")
        count("Rename Group", 1)
        assert locations()["alpha"] == "Folder A" and locations()["beta"] == "Folder B"
        focus(main)
        assert rename_value() == "Folder Alpha"
        click_node(ui.wait("main window retained its rename input", rename_input))
        ui.key("Return")
        count("Rename Group", 0)
        ui.wait("rename updated only the main window's group", lambda: locations()["alpha"] == "Folder Alpha")
        assert locations()["beta"] == "Folder B" and locations()["kept"] == "B-only"
        print("Peer Escape discarded Folder Beta while the main window's draft was retained and submitted with Enter.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "peer-vault-targets-x11.py PATH_TO_BINARY")
