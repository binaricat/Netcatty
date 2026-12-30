"""Check focus-sidebar commands using a real Linux window and two loopback SSH accounts."""

from contextlib import closing
import importlib.util
import json
from pathlib import Path
import subprocess
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    spec = importlib.util.spec_from_file_location(
        "ssh_fixture", Path(__file__).with_name("remote-copy-x11.py")
    )
    ssh = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ssh)
    transport = importlib.util.spec_from_file_location(
        "reconnect", Path(__file__).with_name("reconnect-menu-x11.py")
    )
    reconnect = importlib.util.module_from_spec(transport)
    transport.loader.exec_module(reconnect)
    with (
        ssh.openssh() as (container, first, upstream, password),
        closing(reconnect.Gate(upstream)) as gate,
    ):
        second = gate.port
        hosts = [
            {
                "id": user,
                "label": label,
                "hostname": "127.0.0.1",
                "username": user,
                "port": port,
                "password": password,
                "authMethod": "password",
                "singleChannelSsh": True,
                "protocol": "ssh",
                "os": "linux",
                "tags": [],
            }
            for user, label, port in [
                ("nctclone", "First host", first),
                ("nctpeer", "Second host", second),
            ]
        ]
        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {"hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0},
                }
            )
        )
        (profile / "settings.json").write_text(
            json.dumps(
                {
                    "settings": {
                        "hotkeyScheme": "pc",
                        "customKeyBindings": {"close-tab": {"pc": "F8"}, "close-session": {"pc": "F7"}},
                        "terminalSettings": {"verifyHostKeys": False},
                    }
                }
            )
        )

        def state():
            file = profile / "session-restore.json"
            return json.loads(file.read_text()) if file.is_file() else {}

        def read(path):
            return ssh.docker("exec", container, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", path)

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+shift+j")
            ui.control("dialog", "Add to workspace")
            for host in hosts:
                ui.click_control(None, host["label"])
            ui.click_control("button", "Add 2")
            ws = ui.wait(
                "new focus workspace",
                lambda: s.get("activeTabId")
                if (s := state()).get("activeTabId") in s.get("workspaces", {})
                else None,
            )

            def layout():
                return state()["workspaces"][ws]

            def rect(role, name):
                return (
                    ui.control(role, name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                )

            def menu(row, command=None):
                box = rect("button", row)
                ui.click(box.x + 40, box.y + 12, 3)
                ui.control("menu item", "Detach from workspace")
                close = ui.control("menu item", "Close")
                hints = [n.get_name() for n in ui.children(close) if n.get_role_name() == "label"]
                assert hints == (["F7"] if len(layout()["panes"]) > 1 else []), hints
                if command:
                    ui.click_control("menu item", command)

            def report(marker, user):
                path = "/tmp/focus-row-" + marker
                due = 0

                def result():
                    nonlocal due
                    if user == "nctpeer":
                        for allow, _ in gate.clients:
                            allow.set()
                    lines = read(path).splitlines()
                    if len(lines) == 3:
                        return lines
                    if time.monotonic() >= due:
                        ui.click(620, 360)
                        ui.key("ctrl+c")
                        cmd = '{ echo "$SSH_CONNECTION"; tty; id -un; } > ' + path
                        subprocess.run(
                            ["xclip", "-selection", "clipboard", "-in"],
                            input=cmd,
                            text=True,
                            stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL,
                            check=True,
                        )
                        ui.key("ctrl+shift+v")
                        ui.key("Return")
                        due = time.monotonic() + 1

                identity = ui.wait(marker, result)
                assert identity[-1] == user, identity
                assert identity[0].endswith(" " + ("22" if user == "nctclone" else "2222")), identity
                return identity

            def select_workspace():
                tabs = [n for n in ui.elements() if n.get_role_name() == "page tab"]
                title = next(t["title"] for t in state()["tabs"] if t["tabId"] == ws)
                match = next((n for n in tabs if n.get_name() == title or "+1" in n.get_name()), None)
                if not match and len(layout()["panes"]) == 1:
                    match = next((n for n in tabs if n.get_name() == "First host"), None)
                assert match, (title, [n.get_name() for n in tabs])
                box = match.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(box.x + 10, box.y + box.height // 2)
                ui.wait("source workspace selected", lambda: state()["activeTabId"] == ws)

            first_id, second_id = [
                next(k for k, v in layout()["panes"].items() if v["hostId"] == h["id"]) for h in hosts
            ]
            assert rect("button", "Second host").height == 46
            assert layout()["focusedSessionId"] == first_id
            a = report("original-first", "nctclone")
            menu("Second host")
            panel = ui.control("menu", "")
            labels = [n.get_name() for n in ui.children(panel) if n.get_role_name() == "menu item"]
            assert labels == [
                "Copy Tab",
                "Copy Tab to New Window",
                "Duplicate Session",
                "Detach from workspace",
                "Rename",
                "Reconnect",
                "Close",
            ], labels
            ui.wait(
                "right click selected the second session",
                lambda: layout()["focusedSessionId"] == second_id,
            )
            ui.wait("second endpoint held before authentication", lambda: len(gate.clients) == 1)

            def reconnect_enabled():
                return (
                    ui.control("menu item", "Reconnect")
                    .get_state_set()
                    .contains(ui.atspi.StateType.ENABLED)
                )

            assert not reconnect_enabled()
            ui.click_control("menu item", "Reconnect")
            assert len(gate.clients) == 1
            gate.clients[0][0].set()
            ui.wait("open row menu reacted to connection completion", reconnect_enabled)
            ui.key("Escape")
            ui.wait("row menu dismissed", lambda: not ui.find("menu item", "Rename"))
            assert layout()["focusedSessionId"] == second_id
            ui.key("shift+F10")
            ui.control("menu item", "Copy Tab")
            ui.key("End")
            ui.wait(
                "End focused Close",
                lambda: ui.control("menu item", "Close")
                .get_state_set()
                .contains(ui.atspi.StateType.FOCUSED),
            )
            ui.key("Escape")
            ui.wait("keyboard menu dismissed", lambda: not ui.find("menu item", "Rename"))

            def focused_row(title):
                return ui.control("button", title).get_state_set().contains(ui.atspi.StateType.FOCUSED)

            ui.key("shift+Tab")
            ui.wait("back-tab focused first row", lambda: focused_row("First host"))
            ui.key("space")
            ui.wait("Space selected first row", lambda: layout()["focusedSessionId"] == first_id)
            menu("First host")
            ui.key("Escape")
            ui.wait("first row restored after Escape", lambda: focused_row("First host"))
            ui.key("Tab")
            ui.wait("Tab focused second row", lambda: focused_row("Second host"))
            ui.key("Return")
            ui.wait("Enter selected second row", lambda: layout()["focusedSessionId"] == second_id)
            b = report("original-second", "nctpeer")
            menu("Second host", "Rename")

            def editor():
                return next(
                    (
                        n
                        for n in ui.elements()
                        if n.get_role_name() == "entry"
                        and ui.atspi.Text.get_text(n, 0, -1) == "Second host"
                    ),
                    None,
                )

            edit = ui.wait("inline row editor", editor)
            box = edit.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(box.x + 5, box.y + box.height // 2)
            ui.key("ctrl+a")
            ui.type_text("  Marked peer  ")
            ui.key("Return")
            ui.wait(
                "trimmed row name persisted",
                lambda: layout().get("sessionNames", {}).get(second_id) == "Marked peer",
            )
            ui.control("button", "Marked peer")

            def double_title():
                box = rect("button", "Marked peer")
                ui.xdo(
                    "mousemove",
                    "--window",
                    ui.window,
                    box.x + 70,
                    box.y + 12,
                    "click",
                    "--repeat",
                    2,
                    "--delay",
                    65,
                    1,
                )
                return ui.wait(
                    "double-clicked row has a focused editor",
                    lambda: next(
                        (
                            n
                            for n in ui.elements()
                            if n.get_role_name() == "entry"
                            and n.get_state_set().contains(ui.atspi.StateType.FOCUSED)
                        ),
                        None,
                    ),
                )

            double_title()
            ui.type_text("Discarded")
            ui.key("Escape")
            ui.control("button", "Marked peer")
            assert layout()["sessionNames"][second_id] == "Marked peer"
            double_title()
            ui.type_text("  Applied on blur  ")
            ui.click_control("button", "First host")
            ui.wait(
                "blur committed to edited row",
                lambda: layout()["sessionNames"][second_id] == "Applied on blur",
            )
            for label in ("Copy Tab", "Duplicate Session", "Copy Tab to New Window"):
                menu("Applied on blur", label)
                main = ui.window
                if label == "Copy Tab to New Window":

                    def popup():
                        ids = ui.xdo("search", "--onlyvisible", "--pid", ui.process.pid).split()
                        return next(
                            (
                                w
                                for w in ids
                                if w != main and ui.xdo("getwindowpid", w) == str(ui.process.pid)
                            ),
                            None,
                        )

                    ui.window = ui.wait("separate window", popup)
                    ui.xdo("windowraise", ui.window)
                    ui.xdo("windowfocus", "--sync", ui.window)
                else:
                    new_id = ui.wait(
                        label + " new standalone tab",
                        lambda: state()["activeTabId"] if state()["activeTabId"] != ws else None,
                    )
                    tab = next(t for t in state()["tabs"] if t["tabId"] == new_id)
                    assert tab["hostId"] == "nctpeer" and tab["selectedPort"] == second, tab
                copied = report(label.split()[0] + ("window" if ui.window != main else "tab"), "nctpeer")
                assert copied[1] != b[1], (label, b, copied)
                assert (copied[0] == b[0]) == (label != "Duplicate Session"), (label, b, copied)
                if ui.window != main:
                    ui.request_close()
                    ui.window = main
                    ui.xdo("windowraise", main)
                    ui.xdo("windowfocus", "--sync", main)
                else:
                    select_workspace()
            menu("Applied on blur", "Reconnect")
            reboot = report("reconnected", "nctpeer")
            assert reboot[0] != b[0], (b, reboot)
            menu("Applied on blur", "Detach from workspace")
            ui.wait(
                "detached pane activated",
                lambda: state()["activeTabId"] != ws and second_id not in layout()["panes"],
            )
            assert report("detached", "nctpeer") == reboot
            select_workspace()
            assert report("survivor", "nctclone") == a
            menu("First host", "Close")
            ui.wait(
                "last row closed leaving same empty workspace",
                lambda: not layout()["panes"] and state()["activeTabId"] == ws,
            )
            print(
                "Focus row seven actions used the clicked SSH account, port and PTY. Detach retained the PTY; final close retained the workspace.",
                flush=True,
            )


if __name__ == "__main__":
    run_private(exercise, __doc__)
