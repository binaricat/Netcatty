#!/usr/bin/env python3
"""Check conditional workspace shortcuts and the focus sidebar in a Linux GPUI window.

Usage: python3 scripts/test-lab/workspace-append-shortcut-x11.py target/debug/netcatty-gpui
"""
import json
import shlex

from native_x11 import native_window, run_private


def exercise(binary, profile):
    tab = {"tabId": "focus-workspace", "title": "Focus workspace", "protocol": "local",
           "address": "localhost", "localShell": "/bin/sh"}
    pane = {**tab, "tabId": "saved-pane"}
    standalone = {**tab, "tabId": "standalone", "title": "Standalone"}
    restore = {"tabs": [tab, standalone], "activeTabId": tab["tabId"], "savedAtMs": 0, "workspaces": {
        tab["tabId"]: {"root": {"type": "pane", "id": "pane", "sessionId": pane["tabId"]},
                       "explicitWorkspace": True, "customName": tab["title"], "viewMode": "focus",
                       "focusedSessionId": pane["tabId"], "panes": {pane["tabId"]: pane}}}}
    (profile / "session-restore.json").write_text(json.dumps(restore))
    settings = profile / "settings.json"
    settings.write_text(json.dumps({"settings": {
        "hotkeyScheme": "pc", "terminalFontSize": 18,
        "customKeyBindings": {
            "increase-terminal-font-size": {"extra": [{"pc": "Ctrl + Shift + I"}]},
            "add-session-to-workspace": {"extra": [{"pc": "Ctrl + Shift + Y"}]},
        },
    }}))
    with native_window(binary) as ui:
        def close_picker():
            ui.control("dialog", "Add to workspace")
            ui.click_control(None, "Cancel")
            ui.wait("picker dismissal", lambda: ui.find("dialog", "Add to workspace") is None)

        ui.control("frame", tab["title"])
        ui.click_control(None, "Add Terminal")
        close_picker()
        ui.click(303, 22)
        ui.wait("standalone tab selected", lambda:
                json.loads((profile / "session-restore.json").read_text())["activeTabId"] == standalone["tabId"])
        ui.control("toggle button", "Compose Bar")

        def record(path, x):
            ui.click(x, 350)
            ui.type_text("stty raw -echo && exec cat > " + shlex.quote(str(path)))
            ui.key("Return")
            ui.wait("raw local PTY is recording", path.is_file)

        first = profile / "standalone-input"
        record(first, 410)
        ui.key("ctrl+shift+i")
        ui.wait("custom zoom shortcut persisted 19pt", lambda:
                json.loads(settings.read_text())["settings"]["terminalFontSize"] == 19)
        ui.key("ctrl+n")
        ui.wait("Ctrl+N raw byte", lambda: first.read_bytes() == b"\x0e")
        assert ui.find("dialog", "Add to workspace") is None
        masters = ui.pty_masters()
        ui.key("ctrl+shift+e")
        ui.wait("explicit split created another PTY", lambda: len(ui.pty_masters() - masters) == 1)
        second = profile / "split-input"
        record(second, 930)
        for chord in ("ctrl+n", "ctrl+shift+y"):
            ui.click(930, 350)
            ui.key(chord)
            close_picker()
        # A subsequent byte establishes that the program drained all prior input.
        ui.click(930, 350)
        ui.type_text("x")
        ui.wait("post-picker terminal input", lambda: second.read_bytes().endswith(b"x"))
        assert second.read_bytes() == b"x" and first.read_bytes() == b"\x0e"

        def check_input(marker, left, right):
            ui.type_text(marker)
            ui.wait("marker delivered to a PTY", lambda: marker.encode() in first.read_bytes() + second.read_bytes())
            assert (first.read_bytes(), second.read_bytes()) == (left, right), (first.read_bytes(), second.read_bytes())

        ui.key("alt+m")
        ui.control(None, "Restore Pane Layout")
        ui.key("ctrl+alt+Left")
        check_input("y", b"\x0e", b"xy")
        # The leftmost 12px show the covered shell through the backdrop.
        ui.click(6, 350)
        check_input("z", b"\x0e", b"xyz")
        ui.key("alt+m")
        ui.key("ctrl+alt+Left")
        check_input("a", b"\x0ea", b"xyz")
        # Enlarge the unfocused pane without first clicking its terminal.
        def right_zoom():
            for node in ui.elements():
                if node.get_name() == "Magnify Current Pane":
                    rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    if rect.x > 640:
                        return rect
        button = ui.wait("right magnify button", right_zoom)
        ui.click(button.x + button.width / 2, button.y + button.height / 2)
        ui.control(None, "Restore Pane Layout")
        check_input("b", b"\x0ea", b"xyzb")

        before = ui.pty_masters()
        ui.key("ctrl+n")
        ui.control("dialog", "Add to workspace")
        ui.key("Up")
        ui.key("space")
        ui.click_control(None, "Add 1")
        ui.wait("appended shell visible alongside both original panes", lambda:
                len(ui.pty_masters() - before) == 1 and
                sum(n.get_name() == "Magnify Current Pane" for n in ui.elements()) == 3)
        output = profile / "appended-tty"
        ui.type_text("tty > " + shlex.quote(str(output)))
        ui.key("Return")
        ui.wait("appended shell receives input", lambda: output.exists() and output.read_text().strip())
        assert ui.pty_masters() - before == {int(output.read_text().strip().split("/")[-1])}
        assert (first.read_bytes(), second.read_bytes()) == (b"\x0ea", b"xyzb")
        print("Focus sidebar + opened the picker and custom zoom saved 19pt. "
              "Standalone Ctrl+N sent 0x0e; both workspace shortcuts sent zero bytes. "
              "Zoom kept input on the visible shell and append revealed and focused the new PTY.")


if __name__ == "__main__":
    run_private(exercise, __doc__)
