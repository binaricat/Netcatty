"""Measure editor widths across Vault, two work surfaces, and editor remounts."""
import json
import runpy
import time
from pathlib import Path

from native_x11 import native_window, run_private

lab = runpy.run_path(str(Path(__file__).with_name("local-reconnect-x11.py")))


def exercise(binary, profile):
    vault = profile / "vault.json"
    source = {"id":"snapshot-host", "label":"Snapshot host", "hostname":"localhost", "username":"",
              "os":"linux", "tags":["base"], "protocol":"local", "localShell":"/bin/bash",
              "localShellArgs":["--noprofile", "--norc"]}
    hosts = [source, dict(source, id="red", label="Red host", tags=["red"]),
             dict(source, id="blue", label="Blue host", tags=["blue"])]
    hosts.extend([dict(source, id="serial", label="Serial fixture", protocol="serial", hostname="/dev/ttyS0"),
                  dict(source, id="ssh", label="SSH fixture", protocol="ssh", hostname="127.0.0.1")])
    vault.write_text(json.dumps({"schemaVersion":1, "payload":{"hosts":hosts, "customGroups":["A-only"], "syncedAt":0}}))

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

        def work_tab():
            tabs = [n for n in ui.elements() if n.get_role_name() in ("page tab", "tab") and active(n)]
            print("Actual top tabs:", [n.get_name() for n in tabs], flush=True)
            tab = next(n for n in tabs if n.get_name() == "Snapshot host")
            bounds = rect(tab)
            ui.click(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2)

        for xid in (left, right):
            focus(xid)
            if nodes("button", "Expand host list"):
                click("button", "Expand host list")
            ui.wait("tree content", lambda: nodes("button", "Red host"))

        divider_name = "Resize panel width"
        def divider():
            return next((n for n in ui.elements() if n.get_name() == divider_name and active(n)), None)
        def left_edge(n):
            r = rect(n)
            assert r.width == 8, (r.x,r.width)
            return r.x + r.width // 2
        def current_edge():
            node = divider()
            return left_edge(node) if node else None
        def window_width(xid):
            return int(dict(line.split("=",1) for line in ui.xdo("getwindowgeometry","--shell",xid).splitlines())["WIDTH"])
        def edited(xid, host, width, right_margin):
            focus(xid)
            click("button", host, 3)
            click("menu item", "Edit")
            expected = window_width(xid) - right_margin - width
            measured = ui.wait("editor handle for "+host, divider)
            print("Opened",host,"window",xid,"right margin",right_margin,"expected",expected,"measured",left_edge(measured),flush=True)
            ui.wait("editor width "+str(width), lambda: current_edge()==expected)

        # A detached host editor shares an edge with its window; the inline Vault
        # editor ends at the inset, bordered surface 10px from the right edge.
        for host,width in [("Serial fixture",380),("SSH fixture",420),("Red host",380)]:
            edited(left,host,width,0)
        focus(left)
        ui.click(28,20)
        for host,width in [("A-only",420),("SSH fixture",420),("Serial fixture",380),("Red host",380)]:
            edited(left,host,width,10)
            if host == "A-only" and not nodes("button", "SSH fixture"):
                # A build predating separate edit and browse targets enters the group.
                ui.click(90,132)
                ui.wait("all top-level hosts",lambda:nodes("button","SSH fixture"))
        # Park this Vault editor before returning to the already mounted work editor.
        work_tab()
        ui.wait("parked work editor", lambda: current_edge()==window_width(left)-380)
        edited(right,"Blue host",380,0)
        def edges():
            return {bool(active(n)): left_edge(n) for n in ui.elements() if n.get_name()==divider_name}
        initial = edges()
        field = rect(ui.wait("right editor divider",divider))
        x,y=field.x+4,field.y+field.height//2
        key = "netcatty_vault_host_panel_width_v1"
        ui.xdo("mousemove","--window",right,x,y,"mousedown",1,"mousemove","--window",right,x-60,y)
        ui.wait("only active editor previews +60", lambda: edges()=={True:initial[True]-60,False:initial[False]})
        assert stored(key) is None
        ui.xdo("mouseup",1)
        ui.wait("440 saved as an integer", lambda: stored(key)==440)
        assert edges()=={True:initial[True]-60,False:initial[False]}
        print("B release stored 440, still-mounted A remained 380.",flush=True)
        focus(left)
        ui.click(28,20)
        ui.wait("parked Vault form retained 380",lambda: current_edge()==window_width(left)-10-380)
        work_tab()
        ui.wait("work form retained 380",lambda: current_edge()==window_width(left)-380)
        click("button", "Save")
        ui.wait("local editor closed",lambda: not divider())
        edited(left,"Red host",440,0)
        focus(left)
        ui.click(28,20)
        # Replacing the old local editor with a different host mounts a new form.
        edited(left,"SSH fixture",440,10)
        print("Newly mounted A work and Vault forms adopted the last saved 440.",flush=True)

        def drag_panel(delta, *, back_to_origin=False):
            field = rect(ui.wait("editor divider", divider))
            x, y = field.x + 4, field.y + field.height // 2
            ui.xdo("mousemove", "--window", left, x, y, "mousedown", 1,
                   "mousemove", "--window", left, x - delta, y)
            if back_to_origin:
                ui.xdo("mousemove", "--window", left, x, y)
            ui.xdo("mouseup", 1)

        wide = window_width(left)
        drag_panel(160)
        ui.wait("wide Vault preference stored", lambda: stored(key) == 600)
        ui.xdo("windowsize", "--sync", left, 960, 740)
        # The 208px navigation and 10px surface inset leave a 252px host column.
        ui.wait("narrow Vault preserves one padded host card", lambda: current_edge() == 208 + 252 + 1)
        assert stored(key) == 600
        drag_panel(42, back_to_origin=True)
        ui.wait("capped divider stays in place", lambda: current_edge() == 208 + 252 + 1)
        assert stored(key) == 600
        ui.xdo("windowsize", "--sync", left, wide, 740)
        ui.wait("widened window restores chosen editor width", lambda: current_edge() == wide - 10 - 600)
        print("Vault reserved 252px beside a capped editor, kept the last saved width, and restored it on resize.",flush=True)
        assert len(ui.pty_masters())==2


if __name__ == "__main__":
    run_private(exercise, "host-editor-width-x11.py BINARY")
