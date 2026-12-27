#!/usr/bin/env python3
"""Verify terminal menus in short main and detached Bash windows."""

import json
import os
from pathlib import Path
import shlex
import sys
import subprocess

sys.path.insert(
    0, os.environ.get("NETCATTY_NATIVE_LAB", str(Path(__file__).resolve().parent))
)
from native_x11 import native_window, run_private


def rect(ui, node):
    box = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    return box.x, box.y, box.width, box.height


def dimensions(ui):
    values = dict(
        line.split("=", 1)
        for line in ui.xdo("getwindowgeometry", "--shell", ui.window).splitlines()
    )
    return int(values["WIDTH"]), int(values["HEIGHT"])


def resize(ui, w, h):
    ui.xdo("windowsize", "--sync", ui.window, w, h)
    ui.wait(f"window dimensions {w}×{h}", lambda: dimensions(ui) == (w, h))


def shell_pid(ui, path):
    w, h = dimensions(ui)
    ui.click(w // 2, h // 2)
    ui.type_text("echo $$ > " + shlex.quote(str(path)))
    ui.key("Return")
    return int(
        ui.wait(
            "Bash writes its PID", lambda: path.exists() and path.read_text().strip()
        )
    )


def check_menu(ui, label, where, trigger, after=None):
    ui.open_menu(*where, label)
    menu = ui.wait(
        "opened menu",
        lambda: next((n for n in ui.elements() if n.get_role_name() == "menu"), None),
    )
    x, y, w, h = rect(ui, menu)
    width, height = dimensions(ui)
    print(
        f"{width}×{height} {label} anchor={where} menu={(x, y, w, h)} last={rect(ui, ui.control('menu item', label))}",
        flush=True,
    )
    assert 0 <= x < x + w <= width and 0 <= y < y + h <= height, (
        x,
        y,
        w,
        h,
        width,
        height,
    )

    def within():
        rx, ry, rw, rh = rect(ui, ui.control("menu item", label))
        return (
            y <= ry and ry + rh <= y + h and x <= rx and rx + rw <= x + w and rh == 32
        )

    ui.key("End")
    ui.wait(label + " revealed by End", within)
    ui.key("Home")
    ui.wait("Home returns to first action", lambda: not within())
    if trigger == "end":
        ui.key("End")
    else:
        ui.xdo(
            "mousemove",
            "--window",
            ui.window,
            x + w // 2,
            y + h // 2,
            "click",
            "--repeat",
            10,
            "5",
        )
    ui.wait(label + " entirely visible", within)
    print("Revealed", label, rect(ui, ui.control("menu item", label)), flush=True)
    if after:
        if trigger == "end":
            ui.key("Return")
        else:
            ui.click_control("menu item", label)
        after()
    else:
        ui.key("Escape")
    ui.wait("menu dismissed", lambda: not ui.find("menu item", label))


def exercise(binary, profile):
    host = {
        "id": "menu-bash",
        "label": "Short window Bash",
        "hostname": "localhost",
        "protocol": "local",
        "localShell": "/bin/bash",
        "localShellArgs": ["--noprofile", "--norc"],
        "username": "",
        "tags": [],
        "os": "linux",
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
    with native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.key("ctrl+j")
        search = ui.control(
            "entry", "Search hosts, open tabs, ssh user@host:port, or commands..."
        )
        ui.type_text(host["label"])
        ui.wait(
            "host filter",
            lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"],
        )
        ui.key("Return")
        ui.wait("live Bash PTY", lambda: len(ui.pty_masters()) == 1)
        main = ui.window
        original_ttys = ui.pty_masters()
        resize(ui, 800, 520)
        original_pid = shell_pid(ui, profile / "main-pid")
        # The host name / empty header belongs to the terminal surface.
        btn = ui.control("button", "More actions")
        bx, by, bw, bh = rect(ui, btn)
        header = (45, by + bh // 2)
        ui.open_menu(*header, "Save current screen")
        ui.key("Escape")
        ui.wait(
            "title menu closed", lambda: not ui.find("menu item", "Save current screen")
        )
        check_menu(
            ui,
            "Reset Toolbar Layout",
            (bx + bw // 2, by + bh // 2),
            "end",
            lambda: ui.wait(
                "reset dismisses customization",
                lambda: not ui.find("menu item", "Reset Toolbar Layout"),
            ),
        )
        # The standalone canvas menu has fewer rows than toolbar customization.
        # Leave enough overflow to move the first enabled canvas action out of view.
        resize(ui, 800, 480)
        check_menu(ui, "Toggle Line Timestamps", (780, 455), "wheel")
        ui.open_menu(153, 22, "Copy Tab to New Window")
        ui.click_control("menu item", "Copy Tab to New Window")

        def popup():
            ids = ui.xdo(
                "search",
                "--all",
                "--onlyvisible",
                "--pid",
                ui.process.pid,
                "--name",
                ".*",
            ).splitlines()
            return next((w for w in ids if w != main), None)

        ui.window = ui.wait("detached terminal", popup)
        ui.xdo("windowfocus", "--sync", ui.window)
        resize(ui, 660, 400)
        ui.wait("another real Bash", lambda: len(ui.pty_masters()) == 2)
        clone_pid = shell_pid(ui, profile / "clone-pid")
        assert clone_pid != original_pid
        check_menu(ui, "Toggle Line Timestamps", (640, 375), "end")
        # Select the output in this popup and verify the clipboard contains only this Bash's command.
        ui.open_menu(640, 375, "Select All")
        ui.click_control("menu item", "Select All")
        ui.wait("selection menu closed", lambda: not ui.find("menu item", "Select All"))
        ui.open_menu(640, 375, "Copy")
        copy = ui.control("menu item", "Copy")
        assert copy.get_state_set().contains(ui.atspi.StateType.ENABLED)
        ui.click_control("menu item", "Copy")
        copied = subprocess.check_output(
            ["xclip", "-selection", "clipboard", "-out"], text=True, timeout=4
        )
        assert "clone-pid" in copied and "main-pid" not in copied, copied
        ui.request_close()
        ui.wait(
            "clone PTY released",
            lambda: ui.pty_masters() == original_ttys
            and not Path("/proc", str(clone_pid)).exists(),
        )
        ui.window = main
        ui.xdo("windowfocus", "--sync", main)
        assert shell_pid(ui, profile / "survives") == original_pid
        print(
            "Small main and independent window verify source Bash survives", flush=True
        )


if __name__ == "__main__":
    run_private(exercise, "terminal-menu-small-x11.py /path/to/netcatty-gpui")
