"""Exercise native Session Logs preferences, the desktop directory chooser and legacy settings."""
import json
import os
from pathlib import Path
import runpy
import subprocess

from native_x11 import native_window, run_private

HERE = Path(__file__).resolve().parent
desktop = runpy.run_path(str(HERE / "note-export-x11.py"))
gtk = runpy.run_path(str(HERE / "note-export-chooser.py"))
OPTIONS = {"txt": "Plain Text (.txt)", "raw": "Raw with ANSI (.log)", "html": "HTML (.html)"}
ENABLE = "Enable auto-save"
TIMESTAMPS = "Add timestamps"


def settings_windows(ui):
    result = subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid",
                             str(ui.process.pid), "--name", "Settings"], capture_output=True, text=True)
    return result.stdout.splitlines()


def open_settings(ui):
    ui.key("ctrl+comma")
    ui.window = ui.wait("Settings X11 window", lambda: next(iter(settings_windows(ui)), None))
    ui.xdo("windowfocus", "--sync", ui.window)
    ui.control("frame", "netcatty Settings")
    ui.click(83, 84)
    search = ui.control("entry", "Search settings…")
    ui.type_text("Enable auto-save")
    ui.wait("settings search", lambda: ui.atspi.Text.get_text(search, 0, -1) == "Enable auto-save")
    ui.key("Return")


def session_logs_clear_button(ui):
    timestamps = ui.control("toggle button", TIMESTAMPS)
    y = timestamps.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).y

    def nearest():
        buttons = []
        for node in ui.elements():
            if node.get_role_name() == "button" and node.get_name() == "Clear all logs":
                bounds = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                if bounds.y > y:
                    buttons.append((bounds.y, node))
        if buttons:
            return min(buttons, key=lambda item: item[0])[1]

    return ui.wait("Session Logs Clear all logs button", nearest)


def chooser(ui, destination=None):
    ui.click_control("button", "Browse")

    def visible():
        for app in ui.children(ui.atspi.get_desktop(0)):
            if app and app.get_process_id() != ui.process.pid:
                for node in gtk["nodes"](app):
                    if node.get_role_name() == "file chooser" and gtk["showing"](node):
                        return node

    dialog = ui.wait("stock GTK directory chooser", visible)
    xid = ui.wait("chooser X11 ID", lambda: desktop["picker_id"](dialog.get_name()))
    ui.xdo("windowfocus", "--sync", xid)
    if destination is None:
        ui.xdo("key", "Escape")
    else:
        bookmark = ui.wait("GTK fixture bookmark", lambda: gtk["find"](dialog, "label", "Log fixture folders"))
        gtk["click"](bookmark)
        folder = ui.wait("directory in GTK file list", lambda: gtk["find"](dialog, "table cell", destination.name))
        gtk["click"](folder)
        button = ui.wait("enabled GTK Select", lambda: next((n for n in gtk["nodes"](dialog)
                         if n.get_name() == "Select" and n.get_role_name() == "button"
                         and n.get_state_set().contains(ui.atspi.StateType.SENSITIVE)), None))
        gtk["activate"](button)
    ui.wait("chooser closed", lambda: not visible())
    ui.xdo("windowfocus", "--sync", ui.window)


def exercise(binary, profile):
    settings = profile / "settings.json"
    directory = profile / "chosen log folder"
    directory.mkdir()
    bookmarks = Path(os.environ["XDG_CONFIG_HOME"]) / "gtk-3.0" / "bookmarks"
    bookmarks.parent.mkdir(parents=True, exist_ok=True)
    bookmarks.write_text(profile.as_uri() + " Log fixture folders\n")
    def stored():
        return json.loads(settings.read_text())["settings"].get("systemPrefs", {})
    def checked(ui, name):
        return ui.control("toggle button", name).get_state_set().contains(ui.atspi.StateType.PRESSED)
    with desktop["desktop_portal"]():
        with native_window(binary) as ui:
            open_settings(ui)
            ui.control("combo box", OPTIONS["txt"])
            assert not checked(ui, ENABLE) and not checked(ui, TIMESTAMPS)
            assert not ui.find("button", "Open folder")
            clear = session_logs_clear_button(ui)
            assert not clear.get_state_set().contains(ui.atspi.StateType.SENSITIVE)
            clear_rect = clear.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            print("Clear all logs control size", (clear_rect.width, clear_rect.height), flush=True)
            controls = [("toggle button", ENABLE), ("button", "Browse"),
                        ("combo box", OPTIONS["txt"]), ("toggle button", TIMESTAMPS)]
            bounds = [ui.control(role, label).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                      for role, label in controls]
            print("Session Logs control sizes", [(r.width, r.height) for r in bounds], flush=True)
            for field, label in (("sessionLogsEnabled", ENABLE), ("sessionLogsTimestamps", TIMESTAMPS)):
                for state in (True, False, True):
                    ui.click_control("toggle button", label)
                    ui.wait(label + " persisted", lambda: checked(ui, label) == state and stored().get(field) is state)
            print("Both switches changed on/off/on in the window and in settings.json", flush=True)
            current = "txt"
            for wanted in ("raw", "html", "txt"):
                ui.click_control("combo box", OPTIONS[current])
                rows = [ui.control("list item", label) for label in OPTIONS.values()]
                assert [r.get_state_set().contains(ui.atspi.StateType.SELECTED) for r in rows] == [
                    key == current for key in OPTIONS]
                ui.click_control("list item", OPTIONS[wanted])
                ui.control("combo box", OPTIONS[wanted])
                ui.wait("persisted format " + wanted, lambda: stored().get("sessionLogsFormat") == wanted)
                current = wanted
            print("Three list options and selected settings.json format passed", flush=True)
            chooser(ui)
            assert not stored().get("sessionLogsDir") and not ui.find("button", "Open folder")
            chooser(ui, directory)
            ui.wait("picked directory persisted", lambda: stored().get("sessionLogsDir") == str(directory))
            ui.control("button", "Open folder")
            assert session_logs_clear_button(ui).get_state_set().contains(ui.atspi.StateType.SENSITIVE)
        with native_window(binary) as ui:
            open_settings(ui)
            ui.control("combo box", OPTIONS["txt"])
            assert checked(ui, ENABLE) and checked(ui, TIMESTAMPS)
            ui.control("button", "Open folder")
            chooser(ui)
            assert stored()["sessionLogsDir"] == str(directory)
            print("GTK cancel and select, process restart and cancel with a saved path passed", flush=True)
        data = json.loads(settings.read_text())
        data["settings"]["systemPrefs"]["sessionLogsFormat"] = "ANSI raw (.ans)"
        settings.write_text(json.dumps(data))
        with native_window(binary) as ui:
            open_settings(ui)
            ui.control("combo box", OPTIONS["raw"])
            ui.click_control("combo box", OPTIONS["raw"])
            raw = ui.control("list item", OPTIONS["raw"])
            assert raw.get_state_set().contains(ui.atspi.StateType.SELECTED)
            ui.key("Escape")
            assert stored()["sessionLogsFormat"] == "ANSI raw (.ans)"
            print("Legacy ANSI raw (.ans) reopened with Raw with ANSI (.log) selected", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
