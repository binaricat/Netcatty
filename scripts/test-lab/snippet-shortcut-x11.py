"""Physically record reserved and available shortcuts in the terminal's saved-script editor."""

import json

from native_x11 import native_window, run_private


RENAME_EXTRA = "Ctrl + Shift + F9"
FREE = "Ctrl + Shift + F11"
LISTENING = "Press a key combination..."
RESERVED = [
    ("F2", "F2", "Rename File"),
    ("ctrl+4", "Ctrl + 4", "Switch to Tab [1...9]"),
    ("ctrl+alt+Right", "Ctrl + Alt + →", "Move focus between Split View panes"),
    ("ctrl+shift+F9", RENAME_EXTRA, "Rename File"),
]


def scenario(binary, profile, scheme, historic=False):
    (profile / "session-restore.json").write_text(json.dumps({
        "tabs": [{"tabId": "script-source", "title": "Script recorder terminal", "protocol": "local",
                  "address": "localhost", "localShell": "/bin/bash"}],
        "activeTabId": "script-source", "workspaces": {}, "savedAtMs": 0,
    }))
    snippet = {"id": "shortcut-proof", "label": "Shortcut proof", "command": "pwd"}
    if historic:
        snippet["shortkey"] = RENAME_EXTRA
    other = {"id": "legacy-shortcut", "label": "Z imported shortcut", "command": "pwd",
             "shortkey": "Shift + Ctrl + F10", "order": 1}
    snippet["order"] = 0
    vault = profile / "vault.json"
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": [], "keys": [], "snippets": [snippet, other]}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "hotkeyScheme": scheme, "customKeyBindings": {"sftp-rename": {"extra": [{"pc": RENAME_EXTRA}]}},
    }}))

    with native_window(binary) as ui:
        ui.wait("live local Bash terminal", lambda: bool(ui.pty_masters()))
        ui.open_menu(252, 345, "Run Script / Snippet")
        ui.click_control("menu item", "Run Script / Snippet")
        ui.click_control("button", "Library")
        library = ui.control("button", "Library").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        # The panel does not expose its saved-script rows through AT-SPI.
        ui.open_menu(library.x + 72, library.y + 76, "Edit")
        ui.click_control("menu item", "Edit")
        ui.control("dialog", "Edit Snippet")
        current = RENAME_EXTRA if historic else "Click to set shortcut"
        ui.control("button", current)

        def record(key):
            ui.click_control("button", current)
            ui.control("button", LISTENING)
            ui.key(key)

        if not historic:
            record("ctrl+shift+F11")
            current = FREE
            ui.control("button", current)
            record("ctrl+shift+F10")
            ui.control(None, "This shortcut is already used by snippet: Z imported shortcut")
            ui.control("button", LISTENING)
            ui.key("Escape")
            ui.control("button", current)
            print(scheme, "imported Shift + Ctrl + F10 rejected Ctrl + Shift + F10", flush=True)
            for key, label, action in RESERVED:
                record(key)
                if scheme == "disabled":
                    current = label
                else:
                    error = ui.control(None, "This shortcut conflicts with " + action)
                    listening = ui.control("button", LISTENING)
                    if key == "F2":
                        coords = ui.atspi.CoordType.WINDOW
                        warning = error.get_component_iface().get_extents(coords)
                        button = listening.get_component_iface().get_extents(coords)
                        assert warning.y >= button.y + button.height and warning.height > 0
                        print("Recorder and inline error heights", button.height, warning.height, flush=True)
                    ui.key("Escape")
                ui.control("button", current)
                print(scheme, key, "accepted" if scheme == "disabled" else "blocked by " + action, flush=True)

        ui.click_control("button", "Save")
        ui.wait("editor closed", lambda: not ui.find("dialog", "Edit Snippet"))
        ui.wait("exact shortcut persisted", lambda: any(
            entry["id"] == "shortcut-proof" and entry.get("shortkey") == current
            for entry in json.loads(vault.read_text())["payload"]["snippets"]))
        assert next(entry for entry in json.loads(vault.read_text())["payload"]["snippets"]
                    if entry["id"] == other["id"])["shortkey"] == other["shortkey"]
        print(scheme, "existing conflict preserved" if historic else "saved shortcut", current, flush=True)


def verify(binary, profile):
    scenario(binary, profile, "pc")
    scenario(binary, profile, "disabled")
    scenario(binary, profile, "pc", historic=True)


if __name__ == "__main__":
    run_private(verify, __doc__)
