#!/usr/bin/env python3
"""Check host menus in the standalone Linux application. Build with --features ui-tests.

Requires Xvfb, xvfb-run, xdotool, xclip, dbus-run-session, busctl and Python's Atspi 2 GI bindings.
Usage: python3 scripts/test-lab/host-menu-x11.py target/debug/netcatty-gpui
"""
import json
from pathlib import Path
import shlex
import subprocess

from native_x11 import native_window, run_private


def exercise(binary, profile):
    original = "Menu fixture local"
    host = {"id": "menu-local", "label": original, "hostname": "localhost",
            "username": "", "tags": [], "os": "linux", "protocol": "local"}
    vault = profile / "vault.json"
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0}}))
    with native_window(binary) as ui:
        exercise_menus(ui, profile, vault, original, host)


def exercise_menus(ui, profile, vault, original, host):
    def search_switcher(label):
        ui.click(560, 370)
        ui.key("ctrl+j")
        search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
        ui.type_text(label)
        ui.wait("search query", lambda: ui.atspi.Text.get_text(search, 0, -1) == label)
        return ui.control(None, "Quick Switcher results").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

    def switcher_action(label, item):
        # The matched host follows the Hosts heading. Open near the right edge so
        # activating the menu exercises a click beyond the switcher panel itself.
        rect = search_switcher(label)
        ui.open_menu(rect.x + rect.width - 12, rect.y + 49, "Connect")
        ui.control("menu item", "Edit host")
        panel = ui.control("dialog", "Quick Switcher").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        target = ui.control("menu item", item).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        assert target.x + target.width // 2 > panel.x + panel.width, (panel, target)
        ui.click_control("menu item", item)

    def startup_field():
        return ui.wait("local startup command editor", lambda: next((node for node in ui.elements()
                    if node.get_name() == "Command to run after shell starts (e.g. npm run dev)"), None))

    def paste_startup(command):
        editor = startup_field()
        bounds = editor.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2)
        ui.type_text("draft")
        ui.key("Return")
        ui.wait("Enter inserts a line break", lambda: ui.atspi.Text.get_text(editor, 0, -1) == "draft\n")
        ui.key("ctrl+a")
        # xclip owns the clipboard on this private X server until the display exits.
        subprocess.run(["xclip", "-selection", "clipboard", "-in"], input=command, text=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
        ui.key("ctrl+v")
        ui.wait("pasted startup text", lambda: ui.atspi.Text.get_text(editor, 0, -1) == command)

    def rename_from_editor(before, after):
        label = ui.control("entry", "e.g. Project A · CMD")
        assert ui.atspi.Text.get_text(label, 0, -1) == before
        ui.click_control("entry", "e.g. Project A · CMD")
        ui.key("ctrl+a")
        ui.type_text(after)
        ui.wait("new label in editor", lambda: ui.atspi.Text.get_text(label, 0, -1) == after)
        # The first of the fixed footer's two equal-width buttons is Save.
        ui.click(965, 770)
        ui.wait("saved Vault label", lambda: json.loads(vault.read_text())["payload"]["hosts"][0]["label"] == after)
        ui.wait("editor dismissal", lambda: ui.find("entry", "e.g. Project A · CMD") is None)

    directory = profile / "Directory with spaces"
    directory.mkdir()
    field_name = "Start directory"

    def directory_value(expected):
        field = ui.control("entry", field_name)
        return ui.atspi.Text.get_text(field, 0, -1) == expected

    def type_directory(surface):
        assert directory_value("") and not ui.find("button", "Reset")
        field = ui.control("entry", field_name)
        empty_width = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).width
        ui.click_control("label", field_name)
        ui.wait("Start directory field receives focus from its label", lambda:
                (field := ui.find("entry", field_name)) and field.get_state_set().contains(ui.atspi.StateType.FOCUSED))
        raw = "  " + str(directory) + "  "
        ui.type_text(raw)
        ui.wait("typed directory and visible Reset", lambda: directory_value(raw) and ui.find("button", "Reset"))
        nodes = [node for node in ui.elements() if node.get_name() == field_name or
                 (node.get_name() == "Reset" and node.get_role_name() == "button")]
        geometry = {}
        for node in nodes:
            rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            geometry[node.get_role_name()] = (rect.x, rect.y, rect.width, rect.height)
        _, _, text_width, _ = geometry["entry"]
        row = next(rect for role, rect in geometry.items() if role not in ("entry", "button", "label"))
        x,y,width,height = row
        assert text_width == empty_width and height == 40, geometry
        assert geometry["button"] == (x+width-30,y+9,22,22), geometry
        _, label_y, _, label_height = geometry["label"]
        assert y - label_y - label_height == 2, geometry
        print(surface, "native Start directory geometry", geometry, flush=True)

    def save_directory_editor():
        save = ui.control("button", "Save")
        rect = save.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        x, y = rect.x + rect.width // 2, rect.y + rect.height // 2
        message = "Host updated. Connection settings will apply the next time you connect."
        toast = ui.find(None, message)
        if toast:
            overlay = toast.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            print("Work-surface Save", (rect.x,rect.y,rect.width,rect.height), "previous notification",
                  (overlay.x,overlay.y,overlay.width,overlay.height), "pointer", (x,y), flush=True)
            if overlay.x <= x < overlay.x + overlay.width and overlay.y <= y < overlay.y + overlay.height:
                ui.wait("previous notification clears the Save target", lambda: not ui.find(None, message))
        ui.click_control("button", "Save")
        ui.wait("one Save click closed the editor", lambda: not ui.find("entry", field_name))

    def verify_saved_directory(keyboard=False):
        assert json.loads(vault.read_text())["payload"]["hosts"][0]["localStartDir"] == str(directory)
        assert directory_value(str(directory))
        if keyboard:
            ui.click_control("label", field_name)
            ui.key("Tab")
            ui.wait("Tab focuses Reset", lambda: ui.control("button", "Reset").get_state_set().contains(ui.atspi.StateType.FOCUSED))
            ui.key("space")
        else:
            ui.click_control("button", "Reset")
        ui.wait("directory cleared and Reset hidden", lambda: directory_value("") and not ui.find("button", "Reset"))
        save_directory_editor()
        ui.wait("cleared local directory removed from the stored host", lambda:
                "localStartDir" not in json.loads(vault.read_text())["payload"]["hosts"][0])

    def tab_menu(expected):
        ui.open_menu(153, 22, expected)
        bounds = ui.control("menu", "").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        assert (bounds.x, bounds.y) == (155, 22), (bounds.x, bounds.y)
        print(f"Tab right-click (153, 22) opened menu at ({bounds.x}, {bounds.y}).", flush=True)

    def restored_tabs():
        return json.loads((profile / "session-restore.json").read_text())["tabs"]


    ui.control("frame", "Vaults")
    ui.key("ctrl+shift+t")
    ui.control("toggle button", "Compose Bar")
    tab_menu("Reconnect")  # First work tab at the default window size.
    assert ui.find("menu item", "Edit host") is None
    ui.click_control("menu item", "Close")
    ui.control("frame", "Vaults")
    print("Temporary local session menu omits Edit host.", flush=True)

    switcher_action(original, "Edit host")
    startup_result = profile / "startup-result"
    output = shlex.quote(str(startup_result))
    command = f"  printf '%s' first > {output}\n    printf '%s' second >> {output}  \n"
    paste_startup(command)
    type_directory("Vault")
    renamed = "Renamed local fixture"
    rename_from_editor(original, renamed)
    saved = json.loads(vault.read_text())["payload"]["hosts"][0]
    assert saved["startupCommand"] == command, repr(saved["startupCommand"])
    switcher_action(renamed, "Edit host")
    assert ui.atspi.Text.get_text(startup_field(), 0, -1) == command
    verify_saved_directory()
    switcher_action(renamed, "Edit host")
    assert directory_value("") and not ui.find("button", "Reset")
    ui.click(965, 770)
    ui.wait("reopened editor dismissal", lambda: ui.find("entry", "e.g. Project A · CMD") is None)
    switcher_action(renamed, "Connect")
    ui.wait("both saved startup commands execute", lambda: startup_result.is_file()
         and startup_result.read_text() == "firstsecond")
    print("Startup command preserved newlines and surrounding spaces across Save and reopen."
          " Both lines executed in order.", flush=True)
    ui.control("frame", renamed)
    ui.control("toggle button", "Compose Bar")
    marker = profile / "pty-result"
    ui.click(560, 370)
    ui.type_text("printf '%s' connected > " + shlex.quote(str(marker)))
    ui.key("Return")
    ui.wait("command executed by saved local shell", lambda: marker.is_file() and marker.read_text() == "connected")
    restore = json.loads((profile / "session-restore.json").read_text())
    active = next(tab for tab in restore["tabs"] if tab["tabId"] == restore["activeTabId"])
    assert active["hostId"] == host["id"] and active["protocol"] == "local"
    print("Switcher Edit host persisted the label. Connect opened the saved host's PTY.", flush=True)

    tab_menu("Edit host")
    ui.click_control("menu item", "Edit host")
    type_directory("Work tab")
    rename_from_editor(renamed, "Saved from session tab")
    tab_menu("Edit host")
    ui.click_control("menu item", "Edit host")
    verify_saved_directory(keyboard=True)
    tab_menu("Edit host")
    ui.click_control("menu item", "Edit host")
    assert directory_value("") and not ui.find("button", "Reset")
    save_directory_editor()
    print("Saved local session menu edited the same Vault host.", flush=True)

    previous_tabs = {tab["tabId"] for tab in restored_tabs()}
    previous_ptys = ui.pty_masters()
    assert len(previous_tabs) == len(previous_ptys) == 1
    search_switcher("Saved from session tab")
    ui.key("Return")
    ui.control("frame", "Saved from session tab")
    second_marker = profile / "keyboard-pty"
    ui.click(560, 370)
    ui.type_text("tty > " + shlex.quote(str(second_marker)))
    ui.key("Return")
    ui.wait("keyboard-connected terminal reports its tty", lambda: second_marker.is_file() and second_marker.stat().st_size)
    actual_tty = second_marker.read_text().strip()
    assert actual_tty.startswith("/dev/pts/"), actual_tty
    after_ptys = ui.pty_masters()
    assert after_ptys == previous_ptys | {int(Path(actual_tty).name)} and len(after_ptys) == 2, after_ptys
    after = restored_tabs()
    added = [tab for tab in after if tab["tabId"] not in previous_tabs]
    assert len(after) == 2 and len(added) == 1 and added[0]["hostId"] == host["id"], after
    print("One Enter added one PTY and one saved-host restore record.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
