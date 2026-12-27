#!/usr/bin/env python3
"""Inspect native top-tab shortcut hints using actual Linux menus and AT-SPI text.

Usage: python3 scripts/test-lab/tab-menu-shortcuts-x11.py target/debug/netcatty-gpui
Requires the same Xvfb, D-Bus, xdotool and Python GI setup as workspace-add-x11.py.
"""
import json

from native_x11 import native_window, run_private


def exercise(binary, profile):
    first = {"tabId": "workspace", "title": "Workspace", "protocol": "local",
             "address": "localhost", "localShell": "/bin/sh"}
    session = dict(first, tabId="session", title="Session")
    pane = dict(first, tabId="pane")
    workspace = {"root": {"type": "pane", "id": "leaf", "sessionId": "pane"},
                 "explicitWorkspace": True, "focusedSessionId": "pane", "customName": "Workspace",
                 "viewMode": "split", "panes": {"pane": pane}}
    restore = {"tabs": [first, session], "workspaces": {"workspace": workspace},
               "activeTabId": "workspace", "savedAtMs": 0}
    overrides = {
        "add-session-to-workspace": {"mac": "⌘ + Ctrl + Alt + Y", "pc": "Shift + Ctrl + Y"},
        "close-tab": {"mac": "Disabled", "pc": "Disabled", "extra": [
            {"mac": "⌘ + ⌥ + Z", "pc": "Ctrl + F4"}, {"mac": "F10", "pc": "F9"}]},
    }
    for scheme, custom, add, close in [
        ("pc", {}, "Ctrl+N", "Ctrl+W"),
        ("mac", {}, "⌘N", "⌘W"),
        ("pc", overrides, "Shift+Ctrl+Y", "Ctrl+F4"),
        ("mac", overrides, "⌃⌥⌘Y", "⌥⌘Z"),
        ("disabled", overrides, None, None),
    ]:
        (profile / "session-restore.json").write_text(json.dumps(restore))
        (profile / "settings.json").write_text(json.dumps({"schemaVersion": 1, "settings": {
            "hotkeyScheme": scheme, "customKeyBindings": custom,
        }}))
        with native_window(binary) as ui:
            def check(item, expected):
                row = ui.control("menu item", item)
                labels = [node.get_name() for node in ui.children(row) if node and node.get_role_name() == "label"]
                assert labels == ([expected] if expected else []), (scheme, item, labels, expected)

            def dismiss():
                ui.click(55, 672)
                ui.wait("menu dismissed", lambda: not ui.find("menu", ""))

            # Follow the active tab once before reading coordinates of the scrollable tab strip.
            ui.click(303, 22)
            ui.control("frame", "Session")
            ui.click(153, 22)
            ui.control("frame", "Workspace")
            ui.open_menu(153, 22, "Add Session to Workspace")
            check("Add Session to Workspace", add)
            check("Close", close)
            dismiss()
            ui.open_menu(303, 22, "Duplicate Session")
            check("Close", None)
            dismiss()
            ui.click(303, 22)
            ui.control("frame", "Session")
            ui.open_menu(303, 22, "Duplicate Session")
            check("Close", close)
            dismiss()
            ui.open_menu(153, 22, "Add Session to Workspace")
            check("Close", None)
            check("Add Session to Workspace", None)
            print(f"{scheme} {('custom' if custom else 'defaults')}: {add!r}, {close!r}; inactive menus had no hints.")


if __name__ == "__main__":
    run_private(exercise, __doc__)
