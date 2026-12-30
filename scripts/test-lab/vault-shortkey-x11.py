"""Record and discard Vault snippet shortcuts using real X11 keys and an isolated vault."""
import json

from native_x11 import native_window, run_private


def exercise(binary, profile):
    original = {
        "id": "shortkey-proof", "label": "A original snippet", "command": "printf original",
        "shortkey": "Ctrl + Shift + U", "kind": "snippet", "targets": ["proof-host"],
        "targetGroups": ["group"], "targetsAllHosts": False, "noAutoRun": True,
        "multiLineRunMode": "lineDelay", "order": 17, "tags": ["preserve"],
        "package": "", "description": "Retain this description", "trigger": "manual",
        "futureProperty": {"nested": [1, 2]},
    }
    peer = {"id": "shortkey-peer", "label": "Z occupied shortcut", "command": "printf peer",
            "shortkey": "Ctrl + Shift + Q"}
    other = {"id": "shortcut-import", "label": "Z imported shortcut", "command": "pwd",
             "shortkey": "Shift + Ctrl + F10"}
    rows = [original, peer, other]
    vault = profile / "vault.json"
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "snippets": rows, "hosts": [], "keys": [], "syncedAt": 0}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {"hotkeyScheme": "pc"}}))

    def from_disk():
        return json.loads(vault.read_text())["payload"]["snippets"]

    def expected(shortcut):
        item = original.copy()
        if shortcut is None:
            del item["shortkey"]
        else:
            item["shortkey"] = shortcut
        return [item, peer, other]

    def open_library(ui):
        ui.click_control("button", "Scripts")
        ui.control("entry", "Search snippets...")

    def open_editor(ui):
        # The current Vault list exposes the row as its visual card.
        ui.click(350, 208)
        ui.control("entry", "Snippet description")

    def click_button(ui, label):
        role = "button" if label in {"Save", "Clear shortcut"} else "toggle button"
        if label == "Save":
            ui.click_control(role, label)
            return
        button = ui.control(role, label)
        def visible():
            b = button.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            if b.y > 75 and b.y + b.height < 705 and b.width > 0 and b.height > 0:
                return b
            ui.xdo("mousemove", "--window", ui.window, 1135, 665, "click", "--repeat", 3,
                   5 if b.y > 665 else 4)
            return None
        rect = ui.wait("visible "+label, visible)
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)

    def closed(ui):
        ui.wait("editor closed", lambda: not ui.find("entry", "Snippet description"))

    def close_editor(ui):
        # The X button is at the right end of the aside header.
        ui.click(1248, 74)
        closed(ui)

    previous = original["shortkey"]
    recorded = "Ctrl + Alt + 9"
    waiting = "Press a key combination..."
    placeholder = "Click to set shortcut"
    with native_window(binary) as ui:
        open_library(ui)
        open_editor(ui)
        click_button(ui, previous)
        ui.control("toggle button", waiting)
        ui.key("ctrl+j")
        error = ui.control(None, "This shortcut conflicts with Quick Switch")
        coords = ui.atspi.CoordType.WINDOW
        shown = error.get_component_iface().get_extents(coords)
        listening = ui.control("toggle button", waiting).get_component_iface().get_extents(coords)
        assert listening.height == 40 and shown.height > 0
        assert shown.y >= listening.y + listening.height
        print("Vault recorder and inline error heights", listening.height, shown.height, flush=True)
        assert not ui.find("dialog", "Quick Switcher")
        ui.key("ctrl+shift+q")
        ui.control(None, "This shortcut is already used by snippet: Z occupied shortcut")
        ui.key("ctrl+shift+F10")
        ui.control(None, "This shortcut is already used by snippet: Z imported shortcut")
        assert from_disk() == rows, from_disk()
        ui.key("Escape")
        ui.control("toggle button", previous)
        ui.control("entry", "Snippet description")
        click_button(ui, previous)
        ui.control("toggle button", waiting)
        ui.click_control("entry", "Search snippets...")
        ui.control("toggle button", previous)
        assert from_disk() == rows
        click_button(ui, previous)
        ui.key("ctrl+alt+9")
        ui.control("toggle button", recorded)
        assert from_disk() == rows, from_disk()
        close_editor(ui)
        open_editor(ui)
        ui.control("toggle button", previous)
        click_button(ui, previous)
        ui.key("ctrl+alt+9")
        ui.control("toggle button", recorded)
        click_button(ui, "Save")
        closed(ui)
        ui.wait("only shortcut persisted", lambda: from_disk() == expected(recorded))
        print("Rejected system and sibling conflicts, discarded an unsaved capture, and saved only shortkey", flush=True)

    with native_window(binary) as ui:
        open_library(ui)
        open_editor(ui)
        ui.control("toggle button", recorded)
        click_button(ui, "Clear shortcut")
        ui.control("toggle button", placeholder)
        assert from_disk() == expected(recorded)
        close_editor(ui)
        open_editor(ui)
        ui.control("toggle button", recorded)
        click_button(ui, "Clear shortcut")
        click_button(ui, "Save")
        closed(ui)
        ui.wait("only shortcut removed", lambda: from_disk() == expected(None))
    with native_window(binary) as ui:
        open_library(ui)
        open_editor(ui)
        ui.control("toggle button", placeholder)
        assert from_disk() == expected(None)
        print("Clear was cancellable; saved removal and all metadata survived restart", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
