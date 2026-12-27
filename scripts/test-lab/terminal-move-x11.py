"""Move, return, copy and restore real terminal sessions across native X11 windows."""
import json
import os
import shlex
import sys
from pathlib import Path

sys.path.insert(0, os.environ.get("NETCATTY_NATIVE_LAB", str(Path(__file__).parent)))
from native_x11 import native_window, run_private


def exercise(binary, profile):
    hosts, tabs = [], []
    for name in ("origin", "orphan"):
        script = profile / (name + ".rc")
        stem = shlex.quote(str(profile / name))
        script.write_text(f"stty -icanon min 1; tty > {stem}.$$.tty; "
                          f"printf 'fixture$ '; cat > {stem}.$$.bytes\n")
        args = ["--noprofile", "--rcfile", str(script), "-i"]
        hosts.append({"id": name, "label": name, "hostname": "localhost", "protocol": "local",
                      "localShell": "/bin/bash", "localShellArgs": args, "os": "linux", "username": "", "tags": []})
        tabs.append({"tabId": "tab-" + name, "title": name, "protocol": "local", "hostId": name,
                     "address": "localhost", "localShell": "/bin/bash", "localShellArgs": args})
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {"hotkeyScheme": "pc"}}))
    saved = profile / "session-restore.json"
    saved.write_text(json.dumps({"tabs": tabs, "activeTabId": "tab-origin", "savedAtMs": 0}))

    def running(pid):
        try:
            state = Path("/proc", str(pid), "stat").read_text().rsplit(")", 1)[1].split()[0]
            return state != "Z"
        except FileNotFoundError:
            return False

    def processes(name):
        return {int(path.name.split(".")[1]) for path in profile.glob(name + ".*.bytes")
                if running(path.name.split(".")[1])}

    with native_window(binary) as ui:
        main = ui.window
        source = ui.wait("ordinary origin Bash", lambda: next(iter(processes("origin")), None))
        moved = ui.wait("ordinary peer Bash", lambda: next(iter(processes("orphan")), None))
        original_ttys = ui.pty_masters()
        assert len(original_ttys) == 2, original_ttys
        records = {}
        received = []
        def record(pid):
            return records.setdefault(pid, next(profile.glob(f"*.{pid}.bytes")))
        def focus(window):
            ui.window = window
            ui.xdo("windowraise", window)
            ui.xdo("windowfocus", "--sync", window)
        def active_control(name):
            for node in ui.elements():
                if node.get_name() != name:
                    continue
                frame = node
                while frame and frame.get_role_name() != "frame":
                    frame = frame.get_parent()
                if frame and frame.get_state_set().contains(ui.atspi.StateType.ACTIVE):
                    return node
            return None
        def toggle_compose():
            button = ui.wait("Compose Bar in the focused window", lambda: active_control("Compose Bar"))
            box = button.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(box.x + box.width / 2, box.y + box.height / 2)
        def send(token, targets, compose=False):
            if compose:
                toggle_compose()
                field = ui.wait("Compose editor", lambda: next((n for n in ui.elements()
                    if n.get_state_set().contains(ui.atspi.StateType.EDITABLE)
                    and n.get_role_name() in ("text", "entry")), None))
                box = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(box.x + box.width / 2, box.y + box.height / 2)
            else:
                ui.click(400, 300)
            ui.type_text(token)
            if compose:
                ui.key("Return")
            alive = processes("origin") | processes("orphan")
            try:
                ui.wait("expected PTYs consumed " + token,
                        lambda: all(token.encode() in record(pid).read_bytes() for pid in targets))
            except AssertionError:
                print("Input missing at", token, "active home tab", json.loads(saved.read_text())["activeTabId"],
                      "real PTY files", {pid:record(pid).read_bytes() for pid in alive}, flush=True)
                raise
            received.append((token, alive, set(targets)))
            if compose:
                toggle_compose()
            print(token, sorted(targets), flush=True)
        def snapshot():
            return json.loads(saved.read_text())
        def tab_box(name):
            node = ui.control("page tab", name)
            return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        def select(name):
            ui.click_control("page tab", name)
            ui.wait("selected " + name, lambda: snapshot()["activeTabId"] == "tab-" + name)
        def context_action(label):
            ui.open_menu(400, 300, label)
            ui.click_control("menu item", label)
        def new_window(name, action):
            box = tab_box(name)
            ui.open_menu(box.x + box.width / 2, box.y + box.height / 2, action)
            ui.click_control("menu item", action)
            ids = lambda: ui.xdo("search", "--all", "--onlyvisible", "--pid", ui.process.pid, "--name", ".*").splitlines()
            popup = ui.wait("second visible X11 window", lambda: next((w for w in ids() if w != main), None))
            geometry = dict(line.split("=", 1) for line in ui.xdo("getwindowgeometry", "--shell", popup).splitlines())
            print(action, "X11 geometry", geometry["WIDTH"], geometry["HEIGHT"], flush=True)
            return popup
        def close_secondary(window):
            focus(window)
            ui.request_close()
            ui.wait("only main window remains", lambda: ui.find_window() == main)
            focus(main)
        group_heights = {}
        def check_switcher(has_tab):
            active = snapshot()["activeTabId"]
            ui.click(400, 300)
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text("orphan")
            ui.wait("Quick Switcher searched orphan",
                    lambda: ui.atspi.Text.get_text(search, 0, -1) == "orphan")
            results = ui.control("list box", "Quick Switcher results")
            def height():
                return results.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).height
            # Host/tab rows have no accessibility role. Measure their list box and
            # activate the actual second result when present or inspect the saved host.
            if has_tab:
                if True in group_heights:
                    ui.wait("tab section restored at its original height", lambda: height() == group_heights[True])
                ui.key("Down")
                group_heights[True] = height()
                ui.key("Return")
                ui.wait("second result selects the existing live orphan", lambda:
                        snapshot()["activeTabId"] == "tab-orphan" and not ui.find("dialog","Quick Switcher"))
                assert processes("orphan") == {moved}
                if active == "tab-origin":
                    select("origin")
            else:
                box = ui.wait("only the host section remains",lambda:
                    results.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    if height() < group_heights[True] - 34 else None)
                group_heights[False] = box.height
                ui.open_menu(box.x+box.width-12,box.y+49,"Connect")
                ui.control("menu item","Edit host")
                ui.key("Escape")
                ui.wait("saved host context menu closed",lambda:not ui.find("menu item","Edit host"))
                if ui.wait("current chooser state",lambda:(ui.find("dialog","Quick Switcher"),))[0]:
                    ui.key("Escape")
                ui.wait("Quick Switcher closed",lambda:not ui.find("dialog","Quick Switcher"))
                assert snapshot()["activeTabId"] == active
            print("Quick Switcher, host plus live tab",has_tab,"list height",group_heights[has_tab],flush=True)

        def check_hidden(name):
            focus(main)
            ui.wait("moved tab hidden from home", lambda: not ui.find("page tab", name))
            assert name in [row["title"] for row in snapshot()["tabs"]]
            assert processes("orphan") == {moved}
            assert ui.pty_masters() == original_ttys

        check_switcher(True)
        context_action("Broadcast Input")
        send("beforemove", [source, moved])
        select("orphan")
        popup = new_window("orphan", "Move Tab to New Window")
        check_hidden("orphan")
        ui.wait("moved active tab chose the previous work tab", lambda: snapshot()["activeTabId"] == "tab-origin")
        check_switcher(False)
        send("homealone", [source])
        send("composealone", [source], compose=True)
        focus(popup)
        send("sameptywindow", [moved])
        close_secondary(popup)
        ui.control("page tab", "orphan")
        assert snapshot()["activeTabId"] == "tab-origin"
        assert processes("orphan") == {moved} and ui.pty_masters() == original_ttys
        check_switcher(True)
        send("returnedoff", [source])
        select("orphan")
        send("returnedactive", [moved])
        context_action("Broadcast Input")
        send("rearmed", [source, moved])

        select("origin")
        copy = new_window("orphan", "Copy Tab to New Window")
        duplicate = ui.wait("independent copied Bash", lambda: next(iter(processes("orphan") - {moved}), None))
        focus(main)
        ui.control("page tab", "orphan")
        assert snapshot()["activeTabId"] == "tab-origin"
        ui.open_menu(400, 300, "Paste")
        ui.control("menu item", "Broadcast: All Tabs")
        ui.key("Escape")
        send("copyexcluded", [source, moved])
        focus(copy)
        send("independentcopy", [duplicate])
        close_secondary(copy)
        ui.wait("only copy PTY was released", lambda: not Path("/proc", str(duplicate)).exists()
                and ui.pty_masters() == original_ttys)
        send("copystillarmed", [source, moved])

        popup = new_window("orphan", "Move Tab to New Window")
        check_hidden("orphan")
        assert snapshot()["activeTabId"] == "tab-origin"
        for token, audience, targets in received:
            actual = {pid for pid in audience if token.encode() in record(pid).read_bytes()}
            assert actual == targets, (token, actual, targets)
            assert all(record(pid).read_bytes().count(token.encode()) == 1 for pid in targets), token
        # Capture a real persisted profile while Move is active; restart from those exact bytes.
        saved_on_move = {p.name: p.read_bytes() for p in (saved, profile / "vault.json", profile / "settings.json")}
        print("Moved shell PID/TTY", moved, record(moved).with_suffix(".tty").read_text().strip(),
              "copied PID", duplicate, "source PID", source, flush=True)

    for file, data in saved_on_move.items():
        (profile / file).write_bytes(data)
    with native_window(binary) as ui:
        main = ui.window
        ui.control("page tab", "orphan")
        ui.control("page tab", "origin")
        moved = ui.wait("fresh restored orphan PTY", lambda: next(iter(processes("orphan") - {moved}), None))
        source = ui.wait("fresh restored origin PTY", lambda: next(iter(processes("origin") - {source}), None))
        original_ttys = ui.pty_masters()
        assert ui.find_window() == main and len(original_ttys) == 2
        assert snapshot()["activeTabId"] == "tab-origin"
        print("Moved tab restored in the main window, with the prior active selection", flush=True)

        popup = new_window("orphan", "Move Tab to New Window")
        check_hidden("orphan")
        box = tab_box("origin")
        ui.open_menu(box.x + box.width / 2, box.y + box.height / 2, "Close All")
        ui.click_control("menu item", "Close All")
        prompt = ui.wait("visible sessions closed or busy job confirmation", lambda:
            ui.find("alert","Confirm close") or (not running(source)))
        if prompt is not True:
            ui.click_control("button","Close")
        ui.wait("Close All ended the visible Bash",lambda:not running(source))
        assert running(moved)
        assert not ui.find("page tab","origin")
        assert not ui.find("page tab","orphan")
        only_remaining = [row["tabId"] for row in snapshot()["tabs"]]
        assert only_remaining == ["tab-orphan"], only_remaining
        focus(popup)
        send("survivedcloseall", [moved])
        close_secondary(popup)
        ui.control("page tab","orphan")
        assert snapshot()["activeTabId"] == "vault"
        select("orphan")
        send("backfromcloseall", [moved])
        print("Close All removed only the visible tab; moved Bash accepted input before and after return", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
