"""Change shortcuts in a real Settings window without replacing the running terminal."""

import json
import subprocess
from shlex import quote

from native_x11 import native_window, run_private


def exercise(binary, profile):
    tab = {"tabId": "live", "title": "Live shortcuts", "protocol": "local",
           "address": "localhost", "localShell": "/bin/bash"}
    (profile / "session-restore.json").write_text(json.dumps(
        {"tabs": [tab], "activeTabId": "live", "workspaces": {}, "savedAtMs": 0}))
    settings = profile / "settings.json"
    settings.write_text(json.dumps({"schemaVersion": 1, "settings": {"hotkeyScheme": "pc"}}))

    with native_window(binary) as ui:
        main = ui.window
        ui.wait("original Bash PTY", lambda: len(ui.pty_masters()) == 1)

        def shell_pid(name):
            receipt = profile / name
            ui.click(480, 290)
            ui.type_text("echo $$ > " + quote(str(receipt)))
            ui.key("Return")
            return ui.wait("Bash wrote its actual PID", lambda: (
                receipt.read_text().strip() if receipt.exists() else None
            ))

        def hint(expected):
            ui.open_menu(480, 290, "Copy")
            row = ui.control("menu item", "Copy")
            labels = [n.get_name() for n in ui.children(row) if n and n.get_role_name() == "label"]
            assert labels == expected, labels
            ui.key("Escape")
            ui.wait("terminal menu dismissed", lambda: not ui.find("menu item", "Copy"))

        def new_scheme(current, display, persisted, key):
            ui.click_control("button", "Open Settings")
            ui.window = ui.wait("Settings window", lambda: next(iter(subprocess.run(
                ["xdotool", "search", "--all", "--onlyvisible", "--pid", str(ui.process.pid), "--name", "Settings"],
                capture_output=True, text=True).stdout.splitlines()), None))
            ui.xdo("windowfocus", "--sync", ui.window)
            ui.click(83, 84)
            search = ui.control("entry", "Search settings…")
            ui.type_text("Keyboard shortcuts scheme")
            ui.wait("Settings search query", lambda: ui.atspi.Text.get_text(search, 0, -1) == "Keyboard shortcuts scheme")
            ui.key("Return")
            trigger = ui.control("combo box", current)
            box = trigger.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            print("Scheme switch", current, trigger.get_role_name(), (box.x, box.y, box.width, box.height), "to", display, flush=True)
            ui.click(box.x + box.width // 2, box.y + box.height // 2)
            ui.key(key)
            ui.key("Return")
            ui.wait("new shortcut scheme persisted", lambda: json.loads(settings.read_text())["settings"]["hotkeyScheme"] == persisted)
            if persisted == "disabled":
                ui.wait("Disabled hides custom shortcut controls", lambda: not ui.find("button", "Reset All"))
            else:
                ui.control("button", "Reset All")
            ui.request_close()
            ui.wait("Settings closed", lambda: not ui.find("frame", "netcatty Settings"))
            ui.window = main
            ui.xdo("windowfocus", "--sync", ui.window)

        pid = shell_pid("before")
        hint(["Ctrl+Shift+C"])
        new_scheme("PC (Ctrl)", "Disabled", "disabled", "End")
        hint([])
        new_scheme("Disabled", "Mac (Cmd)", "mac", "Home")
        hint(["⌘C"])
        assert shell_pid("after") == pid
        print("Settings updated bindings in the running Bash window", pid, flush=True)


if __name__ == "__main__":
    run_private(exercise, "Usage: terminal-shortcut-scheme-x11.py BINARY")
