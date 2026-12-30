#!/usr/bin/env python3
"""Check configurable Quick Switch and New Workspace shortcuts in a Linux GPUI window.

Usage: python3 scripts/test-lab/workspace-create-shortcuts-x11.py target/debug/netcatty-gpui
"""
import json
import shlex

from native_x11 import native_window, run_private


SEARCH = "Search hosts, open tabs, ssh user@host:port, or commands..."


def exercise(binary, profile):
    bindings = {
        "quick-switch": {"pc": "Ctrl + Y", "extra": [{"pc": "Ctrl + G"}]},
        "new-workspace": {"pc": "Ctrl + Shift + G"},
        "add-session-to-workspace": {"pc": "Ctrl + Shift + I"},
    }

    def prefs(scheme):
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "hotkeyScheme": scheme, "customKeyBindings": bindings,
        }}))

    def raw_shell(ui, name):
        ui.key("ctrl+shift+t")
        ui.control("toggle button", "Compose Bar")
        path = profile / name
        ui.click(420, 340)
        ui.type_text("stty raw -echo && exec cat > " + shlex.quote(str(path)))
        ui.key("Return")
        ui.wait("raw terminal", path.is_file)
        return path

    prefs("pc")
    with native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.key("ctrl+shift+g")
        ui.control("dialog", "Add to workspace")
        ui.click_control("button", "Cancel")
        ui.key("ctrl+g")
        editor = ui.control("entry", SEARCH)
        ui.type_text("typing")
        ui.key("ctrl+shift+g")
        ui.wait("ordinary editing in Quick Switch", lambda:
                ui.atspi.Text.get_text(editor, 0, -1) == "typing" and not ui.find("dialog", "Add to workspace"))
        ui.key("ctrl+y")
        ui.wait("Quick Switch toggled closed from its input", lambda: ui.find("entry", SEARCH) is None)
        path = raw_shell(ui, "pc-chords")
        ui.key("ctrl+j")
        ui.key("ctrl+shift+i")
        ui.wait("standalone gets the replaced switch key and the append/Inspector collision", lambda:
                path.read_bytes() == b"\n\t")
        ui.key("ctrl+shift+g")
        ui.control("dialog", "Add to workspace")
        ui.click_control("button", "Cancel")
        assert path.read_bytes() == b"\n\t"
        print("Custom create opened from Vault and a live PTY; Quick Switch toggled from editable search.", flush=True)

    prefs("disabled")
    with native_window(binary) as ui:
        path = raw_shell(ui, "disabled-chords")
        for key in ("ctrl+j", "ctrl+y", "ctrl+shift+g"):
            ui.key(key)
        ui.wait("disabled shortcuts all reach the terminal program", lambda: path.read_bytes() == b"\n\x19\x07")
        assert not ui.find("entry", SEARCH) and not ui.find("dialog", "Add to workspace")
        print("Disabled keys sent LF, EM and BEL to the standalone PTY.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
