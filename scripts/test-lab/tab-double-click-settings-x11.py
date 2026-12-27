"""Choose all terminal tab double-click actions in GPUI Settings and reopen the window."""
import json
import subprocess
from pathlib import Path
from shlex import quote

from native_x11 import native_window, run_private


OPTIONS = (
    ("duplicate", "Duplicate session (new connection)"),
    ("copy", "Copy tab (reuse connection)"),
    ("disabled", "Do nothing"),
)


def exercise(binary, profile):
    settings_file = profile / "settings.json"
    settings_file.write_text(json.dumps({"settings": {"terminalSettings": {"startupCommandDelayMs": 37}}}))

    restore = profile / "session-restore.json"
    source = "tab-shell"
    pane_id = "sess-tab-shell"
    tab = {"tabId": source, "title": "Test shell", "protocol": "local", "address": "localhost"}
    pane = {**tab, "tabId": pane_id, "localShell": "/bin/sh", "localStartDir": str(profile)}
    workspace = {"viewMode": "split", "focusedSessionId": pane_id, "focusSessionOrder": [pane_id],
                 "panes": {pane_id: pane}, "root": {"type": "pane", "id": "node", "sessionId": pane_id}}
    restore.write_text(json.dumps({"activeTabId": source, "tabs": [tab], "workspaces": {source: workspace},
                                   "savedAtMs": 0}))

    def saved():
        return json.loads(settings_file.read_text())["settings"]["terminalSettings"]

    with native_window(binary) as ui:
        ui.control("frame", "Test shell")
        ui.wait("restored shell is connected", lambda: len(ui.pty_masters()) == 1)
        original_tty = next(iter(ui.pty_masters()))
        main = ui.window

        def settings_windows():
            result = subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid",
                                     str(ui.process.pid), "--name", "Settings"], capture_output=True, text=True)
            return result.stdout.splitlines()

        def focus(role, name):
            def focused():
                return any(node.get_role_name() == role and node.get_name() == name
                           and node.get_state_set().contains(ui.atspi.StateType.FOCUSED)
                           for node in ui.elements())
            ui.wait("keyboard focus on " + name, focused)

        def open_settings(text="Tab double-click behavior"):
            ui.control("toggle button", "Compose Bar")
            ui.click(400, 390)
            ui.key("ctrl+comma")
            ui.window = ui.wait("Settings X11 window", lambda: next(iter(settings_windows()), None))
            ui.xdo("windowfocus", "--sync", ui.window)
            ui.control("frame", "netcatty Settings")
            ui.click(83, 84)
            search = ui.control("entry", "Search settings…")
            ui.type_text(text)
            ui.wait("settings search input", lambda: ui.atspi.Text.get_text(search, 0, -1) == text)
            ui.key("Return")

        def close_settings():
            ui.request_close()
            ui.wait("Settings window closed", lambda: not settings_windows())
            ui.window = main
            ui.xdo("windowfocus", "--sync", main)

        current = OPTIONS[0]
        for desired in (OPTIONS[1], OPTIONS[2], OPTIONS[0]):
            open_settings()
            focus("combo box", current[1])
            ui.key("space")
            focus("list item", current[1])
            ui.key("End")
            focus("list item", OPTIONS[-1][1])
            ui.key("Down")
            focus("list item", OPTIONS[-1][1])
            for chord in ("Tab", "shift+Tab"):
                ui.key(chord)
                focus("list item", OPTIONS[-1][1])
            ui.key("Escape")
            focus("combo box", current[1])
            ui.wait("cancellation closed the list", lambda: not ui.find("list item", OPTIONS[-1][1]))
            assert saved().get("tabDoubleClickBehavior", "duplicate") == current[0]
            ui.click_control("combo box", current[1])
            focus("list item", current[1])
            options = [ui.control("list item", label) for _, label in OPTIONS]
            if current == OPTIONS[0]:
                controls = [ui.control("combo box", current[1]), *options]
                bounds = [node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW) for node in controls]
                trigger, *rows = bounds
                assert trigger.height == 36 and trigger.width >= 176, (trigger.width, trigger.height)
                assert all(abs(r.height - 31.25) <= 1 and r.width == trigger.width - 10 for r in rows)
                print("Double-click setting trigger and three options", [(r.width, r.height) for r in bounds], flush=True)
            assert [node.get_state_set().contains(ui.atspi.StateType.SELECTED) for node in options] == [
                item == current for item in OPTIONS]
            if desired == OPTIONS[1]:
                ui.click_control("list item", desired[1])
            else:
                ui.key("End" if desired == OPTIONS[2] else "Home")
                focus("list item", desired[1])
                ui.key("Return")
            focus("combo box", desired[1])
            ui.control("combo box", desired[1])
            ui.wait("persisted tab behavior", lambda: saved().get("tabDoubleClickBehavior") == desired[0])
            assert saved()["startupCommandDelayMs"] == 37
            close_settings()
            before = ui.pty_masters()
            ui.xdo("mousemove", "--window", main, 153, 22, "click", "--repeat", "2", "1")
            if desired[0] != "disabled":
                ui.wait("one additional live PTY", lambda: len(ui.pty_masters()) == len(before) + 1)
            probe = profile / ("tty-" + desired[0])
            ui.click(750, 390)
            ui.type_text("tty > " + quote(str(probe)))
            ui.key("Return")
            ui.wait("active terminal accepted input", lambda: probe.exists() and probe.read_text().startswith("/dev/pts/"))
            tty = int(Path(probe.read_text().strip()).name)
            if desired[0] == "disabled":
                assert tty == original_tty and ui.pty_masters() == before
            else:
                assert tty in ui.pty_masters() - before
            ui.click(153, 22)
            print(current[0], "->", desired[0], "persisted; live PTYs", sorted(ui.pty_masters()), flush=True)
            current = desired
        open_settings()
        ui.control("combo box", current[1])
        close_settings()

        for query, default, last, first, field, value in (
                ("Dynamic tab title", "Agents only", "All sessions", "Disabled", "dynamicTabTitleMode", "off"),
                ("Right-click behavior", "Show menu", "Select word", "Show menu", "rightClickBehavior", "context-menu")):
            open_settings(query)
            focus("combo box", default)
            ui.key("Return")
            focus("list item", default)
            ui.key("End")
            focus("list item", last)
            ui.key("Home")
            focus("list item", first)
            ui.key("Up")
            focus("list item", first)
            ui.key("space")
            focus("combo box", first)
            assert saved()[field] == value
            close_settings()
            print(query, first, "confirmed by keyboard", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
