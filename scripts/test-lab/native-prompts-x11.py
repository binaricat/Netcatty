"""Exercise Settings confirmation and terminal theme alerts in Linux GPUI with an XDG GTK file chooser."""
import json
import re
import os
import subprocess
import time

from pathlib import Path

from native_x11 import native_window, run_private


def named_windows(pid, title=".*"):
    result = subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid", str(pid),
                             "--name", title], text=True, capture_output=True)
    return result.stdout.splitlines()


def quick_message(ui, settings):
    main = ui.window
    ui.key("ctrl+comma")
    ui.window = ui.wait("Settings window", lambda: next(iter(named_windows(ui.process.pid, "Settings")), None))
    ui.xdo("windowfocus", "--sync", ui.window)
    ui.control("frame", "netcatty Settings")
    ui.click(83, 84)
    search = ui.control("entry", "Search settings…")
    label = "AI Tool Access & MCP"
    ui.type_text(label)
    ui.wait("Tools search", lambda: ui.atspi.Text.get_text(search, 0, -1) == label)
    ui.key("Return")
    title = 'Delete quick message "Reminder"?'
    ui.control("button", title)
    ui.xdo("mousemove", "--window", ui.window, 600, 540, "click", "--repeat", 42, "--delay", 40, 5)

    def show():
        ui.click_control("button", title)
        ui.control("alert", title)
        ui.control("button", "Cancel")
        ui.control("button", "Delete")

    def saved():
        return json.loads(settings.read_text())["settings"]["ai"]["quickMessages"]

    for keys in [("Escape",), ("Tab", "Return")]:
        show()
        for key in keys:
            ui.key(key)
        ui.wait("cancelled confirmation", lambda: ui.find("alert", title) is None)
        assert [row["id"] for row in saved()] == ["quick-test"]
    show()
    ui.key("Return")
    ui.wait("default Delete saved", lambda: not saved())
    ui.request_close()
    ui.wait("Settings closed", lambda: not named_windows(ui.process.pid, "Settings"))
    ui.window = main
    ui.xdo("windowfocus", "--sync", main)
    print("Settings kept the saved message on Escape and keyboard Cancel, then removed it on default Enter.", flush=True)


def theme_alert(ui, profile):
    invalid = profile / "invalid.itermcolors"
    invalid.write_text("<plist><string>invalid color scheme</string></plist>")
    ui.key("ctrl+shift+t")
    ui.wait("live local PTY", lambda: len(ui.pty_masters()) == 1)
    log = ui.control("toggle button", "Start session log").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    # In the full-width local terminal, More follows Scripts. Terminal Theme is its first overflow item.
    toolbar_y = log.y + log.height // 2
    def open_theme():
        if not ui.find("button", "Custom"):
            ui.click(1260, toolbar_y)
            time.sleep(.2)
            ui.click(1170, toolbar_y + 38)
            time.sleep(.2)
        return ui.find("button", "Custom")

    ui.wait("terminal toolbar opened Theme", open_theme)
    for tab in ("Custom", "Font", "Theme", "Custom"):
        print("Opening theme panel tab", tab, flush=True)
        ui.click_control("button", tab)
        ui.wait(f"{tab} content", lambda: bool(ui.find("button", "New Theme")) == (tab == "Custom"))
    ui.click_control("button", "New Theme")
    def draft_input():
        return next((entry for entry in ui.elements() if entry.get_role_name() == "entry"
                     and ui.atspi.Text.get_text(entry, 0, -1).endswith(" (Custom)")), None)
    draft = ui.wait("new theme draft name", draft_input)
    area = draft.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(area.x + area.width // 2, area.y + area.height // 2)
    ui.key("Escape")
    ui.wait("new theme draft dismissed", lambda: not draft_input())
    title = "Failed to parse the selected file. Please ensure it is a valid .itermcolors XML file."

    def file_chooser():
        result = subprocess.run(["gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
                                 "--object-path", "/org/freedesktop/DBus", "--method",
                                 "org.freedesktop.DBus.GetConnectionUnixProcessID",
                                 "org.freedesktop.impl.portal.desktop.gtk"], capture_output=True, text=True)
        pid = re.search(r"uint32 (\d+)", result.stdout)
        if not pid:
            return None
        return next(((int(pid[1]), xid) for xid in named_windows(pid[1]) if ui.xdo("getwindowname", xid)), None)

    for key in ("Escape", "Return"):
        ui.click_control("button", "Import .itermcolors")
        pid, chooser = ui.wait("GTK portal file chooser", file_chooser)
        def gtk_nodes():
            stack = [node for node in ui.children(ui.atspi.get_desktop(0)) if node and node.get_process_id() == pid]
            while stack:
                node = stack.pop()
                yield node
                stack.extend(n for n in ui.children(node) if n)
        def location():
            return next((n for n in gtk_nodes() if n.get_role_name() in ("text", "entry")
                         and n.get_state_set().contains(ui.atspi.StateType.FOCUSED)), None)
        ui.wait("mapped GTK chooser", lambda: any(n.get_role_name() in ("file chooser", "dialog")
                and n.get_state_set().contains(ui.atspi.StateType.SHOWING) for n in gtk_nodes()))
        ui.xdo("windowfocus", "--sync", chooser, "key", "ctrl+l")
        entry = ui.wait("GTK location entry", location)
        ui.xdo("key", "ctrl+a")
        ui.xdo("type", "--clearmodifiers", "--delay", "12", "--", str(invalid))
        ui.wait("GTK accepted the file path", lambda: ui.atspi.Text.get_text(entry, 0, -1) == str(invalid))
        ui.xdo("key", "Return")
        ui.control("alert", title)
        ui.xdo("windowfocus", "--sync", ui.window)
        ui.control("button", "OK")
        ui.key(key)
        ui.wait("import alert dismissed", lambda: ui.find("alert", title) is None)
        ui.control("button", "Import .itermcolors")
    print("Selected a malformed file twice using the GTK portal and dismissed both import alerts.", flush=True)


def exercise(binary, profile):
    settings = profile / "settings.json"
    row = {"id": "quick-test", "name": "Reminder", "slug": "reminder", "content": "Follow up with the team."}
    settings.write_text(json.dumps({"settings": {"ai": {"quickMessages": [row]}, "followAppTerminalTheme": False}}))
    try:
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            quick_message(ui, settings)
            theme_alert(ui, profile)
    finally:
        # This private D-Bus session may mount its own document portal inside the test runtime.
        mount = Path(os.environ["XDG_RUNTIME_DIR"]) / "doc"
        if mount.parent == profile.parent / "runtime" and os.path.ismount(mount):
            subprocess.run(["fusermount3", "-u", str(mount)], check=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
