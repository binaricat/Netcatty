"""Exercise menu placement and keyboard ownership against independent Linux Bash PTYs."""

import json
import os
import shlex
import sys
from pathlib import Path

lab = Path(os.environ.get("NETCATTY_NATIVE_LAB", Path(__file__).resolve().parent))
sys.path.insert(0, str(lab))
from native_x11 import native_window, run_private


def exercise(binary, profile):
    host = {
        "id": "menu-local",
        "label": "Menu Bash",
        "hostname": "localhost",
        "username": "",
        "tags": [],
        "os": "linux",
        "protocol": "local",
        "localShell": "/bin/bash",
        "localShellArgs": ["--noprofile", "--norc"],
    }
    (profile / "vault.json").write_text(
        json.dumps(
            {
                "schemaVersion": 1,
                "payload": {
                    "hosts": [host],
                    "keys": [],
                    "notes": [],
                    "snippets": [],
                    "syncedAt": 0,
                },
            }
        )
    )
    strict = os.environ.get("NETCATTY_MENU_BASELINE") != "1"
    with native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.key("ctrl+j")
        search = ui.control(
            "entry", "Search hosts, open tabs, ssh user@host:port, or commands..."
        )
        ui.type_text(host["label"])
        ui.wait(
            "filtered host",
            lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"],
        )
        ui.key("Return")
        ui.control("frame", host["label"])
        ui.wait("Bash PTY", ui.pty_masters)

        def rect(e):
            r = e.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            return (r.x, r.y, r.width, r.height)

        def pid(tag, where=None):
            if where:
                ui.click(*where)
            result = profile / (tag + ".pid")
            ui.type_text("echo $$ > " + shlex.quote(str(result)))
            ui.key("Return")
            ui.wait(
                "real Bash " + tag,
                lambda: result.exists() and result.read_text().strip().isdigit(),
            )
            return int(result.read_text())

        def menu(label, at=None):
            if at:
                ui.open_menu(*at, label)
            else:
                ui.control("menu item", label)
            node = ui.wait(
                "one terminal menu",
                lambda: next(
                    (
                        n
                        for n in ui.elements()
                        if n.get_role_name() == "menu" and rect(n)[2] > 0
                    ),
                    None,
                ),
            )
            bounds = rect(node)
            row = rect(ui.control("menu item", label))
            print("Menu", label, at, bounds, "target", row, flush=True)
            if strict:
                assert (
                    bounds[0] >= 0
                    and bounds[1] >= 0
                    and bounds[0] + bounds[2] <= 1280
                    and bounds[1] + bounds[3] <= 800
                ), bounds
                assert row[3] == 32 and row[1] + row[3] <= 800, row
            return bounds

        def dismiss(label):
            ui.key("Escape")
            ui.wait("menu closes", lambda: not ui.find("menu item", label))

        def more_buttons():
            return sorted(
                (
                    rect(n)
                    for n in ui.elements()
                    if n.get_role_name() == "button" and n.get_name() == "More actions"
                ),
                key=lambda r: r[0],
            )

        first = pid("start", (410, 330))
        ui.key("shift+F10")
        menu("Save current screen")
        dismiss("Save current screen")
        assert pid("focus-after-menu") == first
        menu("Clear Buffer", (1263, 777))
        assert not ui.find("menu item", "Disconnect")
        assert not ui.find("menu item", "Close terminal")
        dismiss("Clear Buffer")
        ui.click_control("button", "Disconnect")
        ui.wait(
            "the selected Bash exited", lambda: not Path("/proc", str(first)).exists()
        )
        ui.click_control("button", "Reconnect")
        ui.wait("reconnected real Bash", lambda: len(ui.pty_masters()) == 1)
        second = pid("reconnected", (410, 300))
        assert second != first
        button = more_buttons()[0]
        more = (button[0] + button[2] // 2, button[1] + button[3] // 2)
        menu("Reset Toolbar Layout", more)
        dismiss("Reset Toolbar Layout")
        ui.click(*more)
        clickable = ui.wait(
            "More left-click actions",
            lambda: next(
                (n for n in ui.elements() if n.get_role_name() == "menu item"), None
            ),
        )
        assert rect(clickable)[3] == 26, rect(clickable)
        print("More left-click", clickable.get_name(), rect(clickable), flush=True)
        ui.click(*more)
        menu("Split Right", (360, 260))
        ui.click_control("menu item", "Split Right")
        ui.wait(
            "two live PTYs and two headers",
            lambda: len(ui.pty_masters()) == 2 and len(more_buttons()) == 2,
        )
        buttons = more_buttons()
        boundary = buttons[0][0] + buttons[0][2] + 10
        left = pid("left", (boundary // 2, 340))
        right = pid("right", ((boundary + 1280) // 2, 340))
        assert left != right and second in (left, right), (second, left, right)
        def change_dir(where, process, directory):
            directory.mkdir()
            ui.click(*where)
            ui.type_text("cd " + shlex.quote(str(directory)))
            ui.key("Return")
            ui.wait("Bash entered "+str(directory),lambda:Path("/proc",str(process),"cwd").resolve()==directory)

        left_x, right_x = boundary // 2, (boundary + 1280) // 2
        left_dir, right_dir = profile / "left-dir", profile / "right-dir"
        change_dir((left_x, 320), left, left_dir)
        change_dir((right_x, 320), right, right_dir)
        # The canvas and the host-info part of the header route to the terminal
        # under the pointer, even when the other pane owns the workspace focus.
        for point in [(left_x, 280), (46, buttons[0][1]+10)]:
            ui.click(right_x, 320)
            menu("Split Down", point)
            ui.click_control("menu item", "Split Down")
            ui.wait("three panes",lambda: len(ui.pty_masters())==3 and len(more_buttons())==3)
            new_pid = pid("split-"+str(point[1]), (left_x, 650))
            assert new_pid not in (left, right) and Path("/proc",str(new_pid),"cwd").resolve()==left_dir,(point,new_pid,left,right)
            assert pid("source-"+str(point[1]),(left_x, 220))==left
            assert pid("peer-"+str(point[1]),(right_x, 650))==right
            ui.open_menu(left_x, 650, "Close terminal")
            ui.key("End")
            ui.key("Return")
            ui.wait("new pane alone was closed",lambda:not Path("/proc",str(new_pid)).exists() and len(ui.pty_masters())==2)
        anchor = (buttons[0][0] - 10, 680)
        b = menu("Close terminal", anchor)
        if strict:
            assert b[0] >= anchor[0] and b[0] + b[2] > boundary, (b, anchor, boundary)
        if not strict and b[1] + b[3] > 800:
            dismiss("Close terminal")
            menu("Close terminal", (boundary // 2, 160))
        ui.click_control("menu item", "Close terminal")
        ui.wait("left shell exited", lambda: not Path("/proc", str(left)).exists())
        assert pid("remaining", (760, 340)) == right
        # Single-pane workspaces retain a menu close action with no shortcut.
        ui.open_menu(630, 580, "Close terminal")
        last = ui.control("menu item", "Close terminal")
        assert not any(n.get_role_name()=="label" for n in ui.children(last) if n)
        assert not ui.find("menu item", "Disconnect")
        ui.key("Home")
        assert Path("/proc",str(right)).exists()
        ui.key("End")
        ui.key("Return")
        ui.wait("last Bash released",lambda: not ui.pty_masters() and not Path("/proc",str(right)).exists())
        def persisted_empty():
            try:
                state=json.loads((profile/"session-restore.json").read_text())
            except (OSError, ValueError):
                return False
            for key, ws in state.get("workspaces",{}).items():
                if key==state.get("activeTabId") and ws.get("explicitWorkspace") and not ws.get("panes") and not ws["root"].get("children"):
                    return key
        print("Retained empty workspace",ui.wait("same active explicit workspace persisted empty",persisted_empty),flush=True)
        print(
            "Original bottom action, keyboard focus, topbar, More, split targeting and surviving Bash verified",
            flush=True,
        )


if __name__ == "__main__":
    run_private(exercise, "terminal-menu-geometry-x11.py /path/to/netcatty-gpui")
