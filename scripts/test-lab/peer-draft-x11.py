"""Reproduce simultaneous editing of separate host records through two native shell windows."""

import json
from pathlib import Path
import runpy
from native_x11 import native_window, run_private

HERE = Path(__file__).parent
lab = runpy.run_path(str(HERE / "local-reconnect-x11.py"))
network = runpy.run_path(str(HERE / "remote-copy-telnet-x11.py"))


def exercise(binary, profile):
    local = {
        "id": "local",
        "label": "Snapshot host",
        "hostname": "localhost",
        "username": "",
        "tags": [],
        "os": "linux",
        "protocol": "local",
        "localShell": "/bin/bash",
        "localShellArgs": ["--noprofile", "--norc"],
    }
    with network["service"]([]) as (port_a, _), network["service"]([]) as (port_b, _):

        def host(hid, label, port):
            return {
                "id": hid,
                "label": label,
                "protocol": "telnet",
                "hostname": "127.0.0.1",
                "port": port,
                "telnetPort": port,
                "os": "linux",
                "username": "",
                "tags": [],
            }

        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {
                        "hosts": [
                            local,
                            host("a", "Telnet A", port_a),
                            host("b", "Telnet B", port_b),
                        ],
                        "keys": [],
                        "snippets": [],
                        "syncedAt": 0,
                    },
                }
            )
        )
        with native_window(binary) as ui:
            lab["open_saved"](ui)
            lab["tab_action"](ui, "Copy Tab to New Window")
            main = lab["focus_popup"](ui)
            peer = ui.window

            def activate(xid):
                ui.window = xid
                ui.xdo("windowraise", xid)
                ui.xdo("windowfocus", "--sync", xid)

            def descendants(frame):
                pending = [frame]
                while pending:
                    n = pending.pop()
                    yield n
                    pending.extend(c for c in ui.children(n) if c)

            def frame(title):
                return ui.control("frame", title)

            def bounds(n):
                return n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def click(n, button=1):
                r = bounds(n)
                assert r.width > 0 and r.height > 0, (n.get_name(), r)
                ui.click(r.x + r.width / 2, r.y + r.height / 2, button)

            def value(n):
                return ui.atspi.Text.get_text(n, 0, -1)

            def choose(xid, label):
                activate(xid)
                ui.key("ctrl+j")
                search = ui.control(
                    "entry",
                    "Search hosts, open tabs, ssh user@host:port, or commands...",
                )
                ui.type_text(label)
                ui.wait("host query", lambda: value(search) == label)
                ui.key("Return")
                return frame(label)

            def portfield(f, port):
                return next(
                    (
                        n
                        for n in descendants(f)
                        if n.get_role_name() == "entry" and value(n) == str(port)
                    ),
                    None,
                )

            def form(f, label, port):
                # Find the tab label or close control; its left neighbour is the tab's hit target.
                hits = [
                    n
                    for n in descendants(f)
                    if bounds(n).height > 0 and 0 <= bounds(n).y < 32
                ]
                tab = next(
                    (n for n in hits if n.get_name() == label and bounds(n).x > 20),
                    None,
                )
                if tab:
                    click(tab, 3)
                else:
                    close = next(
                        (
                            n
                            for n in hits
                            if "lose" in n.get_name() and n.get_name().endswith(label)
                        ),
                        None,
                    )
                    if close:
                        r = bounds(close)
                        ui.click(r.x - 16, r.y + r.height // 2, 3)
                    else:
                        ui.click(280, 20, 3)
                edit = ui.wait(
                    "Edit host in its own window",
                    lambda: next(
                        (
                            n
                            for n in descendants(f)
                            if n.get_role_name() == "menu item"
                            and n.get_name() == "Edit host"
                        ),
                        None,
                    ),
                )
                click(edit)
                return ui.wait(
                    "initial Telnet port of " + label, lambda: portfield(f, port)
                )

            a = choose(main, "Telnet A")
            b = choose(peer, "Telnet B")
            activate(main)
            field_a = form(a, "Telnet A", port_a)
            click(field_a)
            ui.key("ctrl+a")
            ui.type_text("54321")
            ui.wait("unsaved A draft", lambda: value(field_a) == "54321")
            activate(peer)
            field_b = form(b, "Telnet B", port_b)

            def visible_ports(frame):
                return [
                    value(n)
                    for n in descendants(frame)
                    if n.get_role_name() == "entry" and value(n).isdigit()
                ]

            def values():
                observed = (
                    visible_ports(frame("Telnet A")),
                    visible_ports(frame("Telnet B")),
                )
                return observed if observed[0] and observed[1] else None

            aports, bports = ui.wait("fresh controls on both windows", values)
            print(
                "A draft originally 54321; B port",
                port_b,
                "; current A and B inputs",
                aports,
                bports,
                flush=True,
            )
            assert "54321" in aports and str(port_b) in bports and "54321" not in bports
            activate(peer)
            click(portfield(frame("Telnet B"), port_b))
            ui.key("ctrl+a")
            ui.type_text("54322")
            ui.wait(
                "B typed its own unsaved port",
                lambda: portfield(frame("Telnet B"), 54322),
            )
            assert portfield(frame("Telnet A"), 54321) is not None

            def saved():
                hosts = json.loads((profile / "vault.json").read_text())["payload"][
                    "hosts"
                ]
                return {h["id"]: h.get("telnetPort") for h in hosts}

            def save(xid, title):
                activate(xid)
                target = next(
                    (
                        n
                        for n in descendants(frame(title))
                        if n.get_role_name() == "button" and n.get_name() == "Save"
                    ),
                    None,
                )
                if target:
                    click(target)
                    return
                geometry = dict(
                    line.split("=", 1)
                    for line in ui.xdo("getwindowgeometry", "--shell", xid).splitlines()
                )
                ui.click(int(geometry["WIDTH"]) - 212, int(geometry["HEIGHT"]) - 30)

            save(main, "Telnet A")
            ui.wait(
                "only A saved its independent port",
                lambda: saved()["a"] == 54321 and saved()["b"] == port_b,
            )
            assert portfield(frame("Telnet B"), 54322) is not None
            def host_updated(xid_title):
                return any(
                    n.get_role_name() == "status bar" and "Host updated" in n.get_name()
                    for n in descendants(frame(xid_title))
                )

            ui.wait("A's save notification is presented", lambda: host_updated("Telnet A"))
            activate(peer)
            ui.wait("B's current frame is active",
                    lambda: frame("Telnet B").get_state_set().contains(ui.atspi.StateType.ACTIVE))
            ui.wait("success message leaves B's Save button", lambda: not host_updated("Telnet B"))
            save(peer, "Telnet B")
            ui.wait(
                "B saved independently without overwriting A",
                lambda: saved()["a"] == 54321 and saved()["b"] == 54322,
            )
            print(
                "A and B retained independent visible and persisted ports.", flush=True
            )


if __name__ == "__main__":
    run_private(exercise, "peer-draft-x11.py PATH_TO_BINARY")
