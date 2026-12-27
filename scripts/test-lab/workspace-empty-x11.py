"""Exercise closing, detaching, restoring and refilling a native workspace on X11."""
import json
from pathlib import Path
from shlex import quote

from native_x11 import native_window, run_private


WORKSPACE = "ws-empty-test"
TITLE = "Keep this workspace"
ANCHOR = "chat-before-last-pane"
EMPTY_TITLE = "No terminals in this workspace"
EMPTY_HINT = "Add a local terminal or connect to a host to get started."


def seed(profile):
    # The terminal-mode disconnect notice has no close action. Exercise the configurable
    # connection dialog's Close session button, which routes to closing the actual pane.
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "terminalSettings": {"disconnectedNoticeMode": "dialog"}}}))
    directory = profile / "saved shell"
    directory.mkdir()
    host = {"id": "saved", "label": "Saved shell", "hostname": "localhost", "username": "",
            "protocol": "local", "localShell": "/bin/sh", "localStartDir": str(directory),
            "os": "linux", "tags": []}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
    tab = {"tabId": WORKSPACE, "title": TITLE, "protocol": "local", "address": "localhost"}
    sid = "original-pane"
    pane = {**tab, "tabId": sid, "title": host["label"], "hostId": host["id"],
            "localShell": host["localShell"], "localStartDir": str(directory)}
    saved = {"explicitWorkspace": True, "customName": TITLE, "anchorChatId": ANCHOR, "viewMode": "focus",
             "focusedSessionId": sid, "focusSessionOrder": [sid],
             "root": {"type": "pane", "id": "original-leaf", "sessionId": sid},
             "panes": {sid: pane}}
    restore = profile / "session-restore.json"
    restore.write_text(json.dumps({"activeTabId": WORKSPACE, "tabs": [tab],
                                  "workspaces": {WORKSPACE: saved}, "savedAtMs": 0}))
    return restore, directory


def check_add_button_keyboard(ui, center):
    for central, activation in ((False, "Return"), (True, "space"), (False, "space"), (True, "Return")):
        for _ in range(40):
            ui.key("Tab")
            buttons = [el for el in ui.elements() if el.get_role() == ui.atspi.Role.PUSH_BUTTON
                       and el.get_name() == "Add Terminal"
                       and el.get_state_set().contains(ui.atspi.StateType.FOCUSED)]
            if buttons:
                bounds = buttons[0].get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                if (bounds.x == center.x) == central:
                    break
        else:
            raise AssertionError(f"Tab did not reach {'empty state' if central else 'sidebar'} Add Terminal")
        ui.key(activation)
        search = ui.control("entry", "Search hosts, tags, or local shells...")
        ui.wait("picker search received keyboard focus", lambda:
                search.get_state_set().contains(ui.atspi.StateType.FOCUSED))
        ui.type_text("shell")
        ui.wait("picker accepted text", lambda: ui.atspi.Text.get_text(search, 0, -1) == "shell")
        ui.key("Escape")
        ui.wait("Escape dismissed the picker", lambda: not ui.find("dialog", "Add to workspace"))


def exercise(binary, profile):
    restore, directory = seed(profile)
    original_restore = restore.read_text()

    def state():
        return json.loads(restore.read_text())

    def tab_ids():
        return [tab["tabId"] for tab in state()["tabs"]]

    def empty(ws):
        return ws.get("explicitWorkspace") and ws.get("customName") == TITLE and ws.get("anchorChatId") == ANCHOR and (
            ws["root"]["type"] == "split" and not ws["root"]["children"] and not ws["panes"])

    measured_layouts = {}

    def inspect_empty(ui, expected_mode="focus"):
        ui.control(None, EMPTY_TITLE)
        ui.wait("saved empty root with original id, title and view", lambda:
                WORKSPACE in tab_ids() and empty(state()["workspaces"][WORKSPACE])
                and state()["workspaces"][WORKSPACE]["viewMode"] == expected_mode)
        # An empty focus workspace can also have an Add Terminal sidebar button.
        # Click the placeholder CTA below its title; never fall back to the sidebar.
        title = ui.control(None, EMPTY_TITLE).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        hint = ui.control(None, EMPTY_HINT).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        def cta():
            for el in ui.elements():
                if el.get_role() == ui.atspi.Role.PUSH_BUTTON and el.get_name() == "Add Terminal":
                    r = el.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    if r.y > title.y and abs((r.x + r.width / 2) - (title.x + title.width / 2)) < 2:
                        return r
        button = ui.wait("Add Terminal centered under the empty workspace title", cta)
        measured = (title.height, hint.height, button.height,
                    hint.y - title.y - title.height, button.y - hint.y - hint.height)
        # CSS may round the center to a half-pixel; native accessibility bounds are integral.
        assert all(abs(found - wanted) <= 1 for found, wanted in zip(measured, (20, 20, 40, 12, 16))), measured
        if expected_mode not in measured_layouts:
            def bounds(rect):
                return (rect.x, rect.y, rect.width, rect.height)
            measured_layouts[expected_mode] = (bounds(title), bounds(hint), bounds(button))
            print(expected_mode, "empty workspace title, hint and centered button", measured_layouts[expected_mode], flush=True)
        buttons = [el for el in ui.elements() if el.get_role() == ui.atspi.Role.PUSH_BUTTON and el.get_name() == "Add Terminal"]
        assert len(buttons) == (2 if expected_mode == "focus" else 1), (expected_mode, len(buttons))
        return button

    def saved_width():
        value = json.loads((profile / "settings.json").read_text()).get("localUi", {}).get(
            "netcatty_workspace_focus_sidebar_width")
        return float(value) if value is not None else None

    def resize_sidebar(ui, start_width, delta, expected, default_button_x):
        old = saved_width()
        handle_x = start_width + 2
        ui.xdo("mousemove", "--window", ui.window, handle_x, 300, "mousedown", 1,
               "mousemove", "--window", ui.window, handle_x + delta // 2, 300, "sleep", ".1",
               "mousemove", "--window", ui.window, handle_x + delta, 300)
        try:
            ui.wait("live drag reached width " + str(expected), lambda:
                    abs(inspect_empty(ui).x - default_button_x - (expected - 224) / 2) <= 1)
            assert saved_width() == old, (old, saved_width())
        finally:
            ui.xdo("mouseup", 1)
        ui.wait("release saved sidebar width " + str(expected), lambda: saved_width() == expected)

    def open_picker(ui, cta):
        ui.click(cta.x + cta.width / 2, cta.y + cta.height / 2)
        ui.control("dialog", "Add to workspace")

    def add_saved(ui):
        open_picker(ui, inspect_empty(ui))
        ui.click_control(None, "Saved shell")
        ui.click_control("button", "Add 1")
        ui.wait("selected shell is the only pane in the same workspace", lambda:
                state()["activeTabId"] == WORKSPACE and len(state()["workspaces"][WORKSPACE]["panes"]) == 1)
        ws = state()["workspaces"][WORKSPACE]
        sid = next(iter(ws["panes"]))
        assert ws["root"]["type"] == "pane" and ws["root"]["sessionId"] == sid, ws
        assert ws["panes"][sid]["hostId"] == "saved" and ws["focusedSessionId"] == sid, ws
        assert ws["customName"] == TITLE and ws["viewMode"] == "focus" and ws["anchorChatId"] == ANCHOR, ws
        ui.wait("populated workspace no longer displays the empty prompt", lambda: not ui.find(None, EMPTY_TITLE))
        return sid

    def shell_report(ui, name):
        target = profile / name
        ui.click(780, 390)
        ui.type_text("{ tty; pwd -P; } > " + quote(str(target)))
        ui.key("Return")
        ui.wait("shell input " + name, lambda: target.exists() and len(target.read_text().splitlines()) == 2)
        tty, cwd = target.read_text().splitlines()
        assert tty.startswith("/dev/pts/") and Path(cwd) == directory, (tty, cwd)
        assert int(Path(tty).name) in ui.pty_masters()
        return tty

    with native_window(binary) as ui:
        ui.control("frame", TITLE)
        shell_report(ui, "original")
        ui.type_text("exit 27")
        ui.key("Return")
        ui.click_control("button", "Close session")
        cta = inspect_empty(ui)
        empty_snapshot = state()
        resize_sidebar(ui, 224, 64, 288, cta.x)
        resize_sidebar(ui, 288, -64, 224, cta.x)
        assert not ui.pty_masters()
        check_add_button_keyboard(ui, cta)
        ui.key("ctrl+shift+w")
        assert tab_ids() == [WORKSPACE] and not ui.pty_masters()
        inspect_empty(ui)
        ui.open_menu(153, 22, "Copy Tab")
        ui.click_control("menu item", "Copy Tab")
        open_picker(ui, cta)
        ui.click_control("button", "Cancel")
        inspect_empty(ui)
        assert tab_ids() == [WORKSPACE] and not ui.pty_masters()
        sid = add_saved(ui)
        assert sid != "original-pane"
        tty = shell_report(ui, "refilled")
        ui.open_menu(153, 22, "Detach Saved shell")
        ui.click_control("menu item", "Detach Saved shell")
        ui.wait("detached terminal active next to retained workspace", lambda:
                len(tab_ids()) == 2 and WORKSPACE in tab_ids() and state()["activeTabId"] != WORKSPACE)
        detached = state()["workspaces"][state()["activeTabId"]]
        assert detached["root"]["sessionId"] == sid and set(detached["panes"]) == {sid}, detached
        assert not detached.get("explicitWorkspace")
        assert shell_report(ui, "detached") == tty
        ui.click(153, 22)
        inspect_empty(ui)
        assert state()["activeTabId"] == WORKSPACE and len(ui.pty_masters()) == 1
        print("Closing the disconnected pane kept its workspace; detaching the refilled pane preserved its live tty.", flush=True)

    # Contrast a real empty workspace with a nonempty saved workspace whose sole host was removed.
    before_restart = state()
    existing_tabs = tab_ids()
    stale_id, stale_sid = "ws-removed-host", "missing-ssh-pane"
    stale_tab = {"tabId": stale_id, "title": "Removed host", "address": "127.0.0.1",
                 "protocol": "ssh", "port": 1, "hostId": "deleted-host"}
    before_restart["tabs"].append(stale_tab)
    before_restart["workspaces"][stale_id] = {
        "explicitWorkspace": True, "customName": "Removed host", "viewMode": "split",
        "root": {"type": "pane", "id": "missing-leaf", "sessionId": stale_sid},
        "panes": {stale_sid: {**stale_tab, "tabId": stale_sid}}, "focusedSessionId": stale_sid,
    }
    before_restart["activeTabId"] = stale_id
    restore.write_text(json.dumps(before_restart))

    with native_window(binary) as ui:
        ui.wait("restore pruned the deleted host and kept the original empty workspace", lambda:
                tab_ids() == existing_tabs and stale_id not in state()["workspaces"] and state()["activeTabId"] != stale_id)
        ui.click(153, 22)
        ui.control("frame", TITLE)
        inspect_empty(ui)
        ui.wait("one background shell, none in the empty or pruned workspace", lambda: len(ui.pty_masters()) == 1)
        detached_ttys = ui.pty_masters()
        restored_sid = add_saved(ui)
        assert restored_sid not in (sid, "original-pane")
        tty = shell_report(ui, "after-restart")
        assert len(ui.pty_masters()) == 2 and int(Path(tty).name) not in detached_ttys
        assert len(tab_ids()) == 2
        ui.key("ctrl+n")
        ui.control("dialog", "Add to workspace")
        ui.click_control(None, "Saved shell")
        ui.click_control("button", "Add 1")
        ui.wait("two live members plus the detached terminal", lambda:
                len(state()["workspaces"][WORKSPACE]["panes"]) == 2 and len(ui.pty_masters()) == 3)
        ws = state()["workspaces"][WORKSPACE]
        survivor, = set(ws["panes"]) - {ws["focusedSessionId"]}
        ui.key("ctrl+shift+w")
        ui.wait("multi-pane shortcut closed just the focused terminal", lambda:
                set(state()["workspaces"].get(WORKSPACE, {}).get("panes", {})) == {survivor}
                and len(ui.pty_masters()) == 2)
        assert state()["activeTabId"] == WORKSPACE
        ui.key("ctrl+shift+w")
        ui.wait("one-pane shortcut closed its tab", lambda:
                WORKSPACE not in tab_ids() and state()["activeTabId"] != WORKSPACE and ui.pty_masters() == detached_ttys)
        assert len(tab_ids()) == 1
        print("Restore preserved the empty workspace and pruned the removed SSH host. Keyboard close respected zero, one and multiple panes.", flush=True)


    # Reopen the same genuine empty layout in split mode. Its full terminal area has no focus sidebar.
    empty_snapshot["workspaces"][WORKSPACE]["viewMode"] = "split"
    restore.write_text(json.dumps(empty_snapshot))
    with native_window(binary) as ui:
        ui.control("frame", TITLE)
        button = inspect_empty(ui, "split")
        focus_x, _, focus_width, _ = measured_layouts["focus"][2]
        split_center = button.x + button.width / 2
        assert abs(split_center - 640) <= 4, split_center
        assert abs(focus_x + focus_width / 2 - split_center - 224 / 2) <= 1
        assert not ui.pty_masters()
        open_picker(ui, button)
        ui.click_control("button", "Cancel")
        inspect_empty(ui, "split")
        assert not ui.pty_masters() and tab_ids() == [WORKSPACE]


    other_workspace = "ws-other-empty"
    other_title = "Other empty workspace"
    shared = empty_snapshot["workspaces"][WORKSPACE]
    shared["viewMode"] = "focus"
    empty_snapshot["tabs"].append({**empty_snapshot["tabs"][0], "tabId": other_workspace, "title": other_title})
    empty_snapshot["workspaces"][other_workspace] = {
        **shared, "customName": other_title, "anchorChatId": "other-chat",
        "root": {**shared["root"], "id": "other-empty-root"},
    }
    restore.write_text(json.dumps(empty_snapshot))
    with native_window(binary) as ui:
        ui.control("frame", TITLE)
        original_x = inspect_empty(ui).x
        assert saved_width() == 224
        resize_sidebar(ui, 224, -100, 160, original_x)
        resize_sidebar(ui, 160, 400, 480, original_x)
        resize_sidebar(ui, 480, -192, 288, original_x)
        ui.click(303, 22)
        ui.control("frame", other_title)
        ui.wait("second workspace uses shared width", lambda:
                state()["activeTabId"] == other_workspace and abs(inspect_empty(ui).x - original_x - 32) <= 1)
        assert not ui.pty_masters()

    with native_window(binary) as ui:
        ui.control("frame", other_title)
        assert abs(inspect_empty(ui).x - original_x - 32) <= 1 and saved_width() == 288
        assert not ui.pty_masters()
        print("Width clamped to 160/480 and persisted on release. The other workspace and restarted app reused 288 px.", flush=True)

    settings_file = profile / "settings.json"
    prefs = json.loads(settings_file.read_text())
    prefs["localUi"]["netcatty_workspace_focus_sidebar_width"] = "  +300.75px"
    settings_file.write_text(json.dumps(prefs))
    with native_window(binary) as ui:
        ui.control("frame", other_title)
        assert abs(inspect_empty(ui).x - original_x - (300 - 224) / 2) <= 1
        assert not ui.pty_masters()
        print("Reopening with an Electron-style string width used its integer prefix of 300 px.", flush=True)

    # Both configured bindings close this single-pane workspace. A disabled or
    # replaced binding leaves the real shell available for further typed input.
    shortcuts = {"close-session": {"pc": "Ctrl + F8", "extra": [{"pc": "Ctrl + F9"}]}}
    for scheme, chord in (("pc", "ctrl+F8"), ("pc", "ctrl+F9"), ("disabled", None)):
        restore.write_text(original_restore)
        settings_file = profile / "settings.json"
        prefs = json.loads(settings_file.read_text())
        prefs["settings"].update({"hotkeyScheme": scheme, "customKeyBindings": shortcuts})
        settings_file.write_text(json.dumps(prefs))
        with native_window(binary) as ui:
            ui.control("frame", TITLE)
            ui.wait("restored shell for close binding", lambda: len(ui.pty_masters()) == 1)
            ui.click(780, 390)
            ui.key("ctrl+shift+w")
            if chord is None:
                ui.key("ctrl+F8")
                ui.key("ctrl+F9")
            ui.key("ctrl+u")  # Discard any bytes the disabled function keys forwarded to the shell.
            shell_report(ui, "kept-by-" + (chord or scheme))
            assert tab_ids() == [WORKSPACE]
            if chord is not None:
                ui.key(chord)
                ui.wait("configured close removed only its workspace", lambda: not tab_ids() and not ui.pty_masters())
    print("Remapped and secondary pane-close shortcuts closed the workspace; disabled shortcuts kept its PTY.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
