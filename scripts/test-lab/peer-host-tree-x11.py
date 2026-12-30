"""Compare two native session windows against the pinned HostTree renderer."""
import json
import runpy
import time
from pathlib import Path

from native_x11 import native_window, run_private

lab = runpy.run_path(str(Path(__file__).with_name("local-reconnect-x11.py")))


def exercise(binary, profile):
    vault_search = "Find a host or ssh user@hostname / ssh -p 2222 user@hostname..."
    vault = profile / "vault.json"
    source = {"id":"snapshot-host", "label":"Snapshot host", "hostname":"localhost", "username":"",
              "os":"linux", "tags":["base"], "protocol":"local", "localShell":"/bin/bash",
              "localShellArgs":["--noprofile", "--norc"]}
    hosts = [source, dict(source, id="red", label="Red host", tags=["red"]),
             dict(source, id="blue", label="Blue host", tags=["blue"])]
    vault.write_text(json.dumps({"schemaVersion":1, "payload":{"hosts":hosts, "syncedAt":0}}))

    def labels():
        return {h["id"]: h["label"] for h in json.loads(vault.read_text())["payload"]["hosts"]}

    def stored(key):
        path = profile / "settings.json"
        return json.loads(path.read_text()).get("localUi", {}).get(key) if path.exists() else None

    with native_window(binary) as ui:
        lab["open_saved"](ui)
        lab["tab_action"](ui, "Copy Tab to New Window")
        left = lab["focus_popup"](ui)
        right = ui.window

        def focus(xid):
            ui.window = xid
            ui.xdo("windowraise", xid, "windowfocus", "--sync", xid)
            ui.wait("X11 focus", lambda: ui.xdo("getwindowfocus") == xid)
            time.sleep(.15)

        def active(n):
            while n and n.get_role_name() != "frame":
                n = n.get_parent()
            return n and n.get_state_set().contains(ui.atspi.StateType.ACTIVE)

        def nodes(role, name, *, local=True):
            return [n for n in ui.elements() if n.get_role_name() == role and n.get_name() == name
                    and (not local or active(n))]

        def rect(n):
            return n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

        def click(role, name, button=1):
            n = ui.wait("active " + role + " " + name, lambda: next(iter(nodes(role, name)), None))
            r = rect(n)
            ui.click(r.x + r.width / 2, r.y + r.height / 2, button)
            time.sleep(.12)

        def count(role, name, number):
            ui.wait(f"{number} {role} named {name}", lambda: len(nodes(role, name, local=False)) == number)

        for xid in (left, right):
            focus(xid)
            if nodes("button", "Expand host list"):
                click("button", "Expand host list")
            ui.wait("tree content", lambda: nodes("button", "Red host"))

        focus(left)
        click("button", "Search")
        count("entry", "Search hosts...", 1)
        ui.type_text("Red")
        ui.wait("only Red in A", lambda: nodes("button", "Red host") and not nodes("button", "Blue host"))
        focus(right)
        assert nodes("button", "Blue host")
        click("button", "Search")
        count("entry", "Search hosts...", 2)

        def widths():
            widths_by_focus = {bool(active(n)): rect(n).width for n in nodes("entry", "Search hosts...", local=False)}
            return [widths_by_focus[False], widths_by_focus[True]]

        width_key = "netcatty_terminal_host_tree_width_v1"
        original, before = widths(), stored(width_key)
        ui.xdo("mousemove", "--window", right, 218, 240, "mousedown", 1, "mousemove", "--window", right, 290, 240)
        ui.wait("right preview", lambda: widths()[1] == original[1] + 72)
        assert widths()[0] == original[0] and stored(width_key) == before, (widths(), before, stored(width_key))
        ui.xdo("mouseup", 1)
        ui.wait("committed both 292", lambda: widths() == [v + 72 for v in original] and stored(width_key) == 292)
        print("HostTree drag left width unchanged until right release; both gained 72 and stored 292.", flush=True)

        click("button", "Search")
        focus(left)
        click("entry", "Search hosts...")
        ui.key("ctrl+a")
        ui.key("BackSpace")
        click("button", "Filter by tags")
        click("button", "red")
        ui.wait("red tag only", lambda: nodes("button", "Red host") and not nodes("button", "Blue host"))
        focus(right)
        assert nodes("button", "Blue host") and not nodes("button", "red")
        click("button", "Filter by tags")
        click("button", "blue")
        ui.wait("blue tag only in B", lambda: nodes("button", "Blue host") and not nodes("button", "Red host"))
        click("button", "Clear selection")
        click("button", "Filter by tags")
        focus(left)
        assert nodes("button", "Red host") and not nodes("button", "Blue host")
        click("button", "Clear selection")
        click("button", "Filter by tags")
        click("button", "Search", 3)
        count("menu item", "Reset to default", 1)
        focus(right)
        assert not nodes("menu item", "Reset to default")
        click("button", "Search", 3)
        count("menu item", "Reset to default", 2)
        ui.key("Escape")
        count("menu item", "Reset to default", 1)
        focus(left)
        assert nodes("menu item", "Reset to default")
        ui.key("Escape")
        count("menu item", "Reset to default", 0)
        print("Search, filter selections, customize menus and Escape belong to the originating windows.", flush=True)

        def context(xid, host, action):
            focus(xid)
            click("button", host, 3)
            click("menu item", action)

        def editable(label):
            for n in ui.elements():
                if n.get_role_name() == "entry" and active(n) and ui.atspi.Text.get_text(n, 0, -1) == label:
                    return n

        context(left, "Red host", "Rename")
        ui.wait("Red inline field", lambda: editable("Red host"))
        ui.type_text("Red draft")
        context(right, "Blue host", "Rename")
        ui.wait("Blue inline field", lambda: editable("Blue host"))
        ui.key("Escape")
        focus(left)
        assert labels()["red"] == "Red draft" and not editable("Red draft")
        context(left, "Red draft", "Rename")
        field = ui.wait("Red field", lambda: editable("Red draft"))
        r = rect(field)
        ui.click(r.x + r.width / 2, r.y + r.height / 2)
        ui.key("ctrl+a")
        ui.type_text("Red retained")
        ui.key("Return")
        ui.wait("only red renamed", lambda: labels() == {"snapshot-host":"Snapshot host", "red":"Red retained", "blue":"Blue host"})
        context(left, "Red retained", "Delete")
        focus(right)
        assert not nodes("button", "Cancel")
        context(right, "Blue host", "Delete")
        click("button", "Cancel")
        focus(left)
        click("button", "Delete")
        ui.wait("Blue survived, A alone committed", lambda: labels() == {"snapshot-host":"Snapshot host", "blue":"Blue host"})
        assert len(ui.pty_masters()) == 2
        print("A retained its rename and delete targets; B independently cancelled. Two real PTYs still mounted.", flush=True)

        focus(right)
        node = nodes("button", "Blue host")[0]
        button = rect(node)
        ui.xdo("mousemove", "--window", right, button.x + button.width // 2, button.y + button.height // 2,
               "click", "--repeat", 2, "--delay", 62, 1)
        ui.wait("B connected Blue shell", lambda: len(ui.pty_masters()) == 3 and ui.xdo("getwindowname", right) == "Blue host")
        assert ui.xdo("getwindowname", left) == "Snapshot host"
        print("Double-click activated Blue in B, A stayed Snapshot host, three independent PTYs.", flush=True)

        for xid in (left, right):
            focus(xid)
            ui.click(28, 20)
            ui.wait("Vault search", lambda: nodes("entry", vault_search))
        def vault_positions():
            return {bool(active(n)): rect(n).x for n in nodes("entry", vault_search, local=False)}
        nav_key = "netcatty_vault_sidebar_width_v1"
        positions, initial = vault_positions(), stored(nav_key)
        ui.xdo("mousemove", "--window", right, 208, 350, "mousedown", 1, "mousemove", "--window", right, 258, 350)
        ui.wait("right Vault divider", lambda: vault_positions()[True] == positions[True] + 50)
        assert vault_positions()[False] == positions[False] and stored(nav_key) == initial
        ui.xdo("mouseup", 1)
        ui.wait("both Vault windows got released width", lambda: all(vault_positions()[k] == v + 50 for k, v in positions.items()))
        assert abs(stored(nav_key) - 258) < .01
        print("Vault left navigation independently previews before shared release +50.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "peer-host-tree-x11.py BINARY")
