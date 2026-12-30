#!/usr/bin/env python3
"""Check workspace selection and connections in the native Linux application with --features ui-tests.

Requires Xvfb, xvfb-run, xdotool, dbus-run-session, busctl and Python's Atspi 2 GI bindings.
Usage: python3 scripts/test-lab/workspace-add-x11.py target/debug/netcatty-gpui
"""
import json
import os
from pathlib import Path
import shlex

from native_x11 import native_window, run_private


def seed(profile):
    (profile / "settings.json").write_text(json.dumps({"settings": {"terminalSettings": {
        "localShell": "/bin/bash", "localShellArgs": ["--noprofile", "--norc"], "localStartDir": str(profile)}}}))
    hosts = []
    for name in ("Zulu", "Alpha", *(f"Saved shell {i}" for i in range(24)), "测试终端"):
        host = {"id": name.lower(), "label": name, "hostname": "localhost", "username": "",
                "tags": [], "os": "linux", "protocol": "local"}
        if name in ("Zulu", "Alpha"):
            host["startupCommand"] = f"printf %s {name} >> {shlex.quote(str(profile / name))}"
        hosts.append(host)
    hosts[-1].update({"username": "test-account", "group": "Workgroup", "tags": ["last-tag"]})
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": hosts, "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0}}))
    tabs, workspaces = [], {}
    for title in ("Target", "Other"):
        tab_id = "ws-" + title.lower()
        sid = "seed-" + tab_id
        tab = {"tabId": tab_id, "title": title, "protocol": "local", "address": "localhost", "localShell": "/bin/sh"}
        tabs.append(tab)
        workspaces[tab_id] = {
            "root": {"type": "pane", "id": "pane-" + tab_id, "sessionId": sid}, "explicitWorkspace": True,
            "customName": title, "focusedSessionId": sid, "viewMode": "split", "panes": {sid: {**tab, "tabId": sid}},
        }
    restore = profile / "session-restore.json"
    restore.write_text(json.dumps({"tabs": tabs, "workspaces": workspaces, "activeTabId": "ws-other", "savedAtMs": 0}))
    return restore


def pane_ids(node):
    if node["type"] == "pane":
        return [node["sessionId"]]
    return [sid for child in node["children"] for sid in pane_ids(child)]


def check_window(ui, profile, restore):
    def picker():
        ui.open_menu(153, 22, "Add Session to Workspace")
        ui.click_control("menu item", "Add Session to Workspace")
        ui.control("dialog", "Add to workspace")
        ui.control("frame", "Other")
        return ui.control("entry", "Search hosts, tags, or local shells...")

    def bounds(name):
        return ui.control(None, name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

    def checked(name):
        return ui.control(None, name).get_state_set().contains(ui.atspi.StateType.SELECTED)

    def snapshot():
        state = json.loads(restore.read_text())
        return state["activeTabId"], [tab["tabId"] for tab in state["tabs"]], state["workspaces"]

    def closed():
        ui.wait("workspace picker to close", lambda: ui.find("dialog", "Add to workspace") is None)

    def rounded_box(name):
        r = bounds(name)
        return (r.x, r.y, r.width, r.height)

    for width,height in [(1280,800),(840,520)]:
        ui.xdo("windowsize", "--sync", ui.window, width, height)
        ui.key("ctrl+j")
        ui.wait("resize reaches Quick Switcher layout", lambda: rounded_box("Quick Switcher")[:3] == ((width-672)//2,56,672))
        switcher = rounded_box("Quick Switcher")
        results = rounded_box("Quick Switcher results")
        new_button = rounded_box("New Workspace")
        assert results[3] == min(360,height-224), (results,height)
        assert abs(new_button[1] - 122) <= 1, new_button
        assert abs(results[1] - 153.5) <= 1, results
        assert abs(switcher[3] - (98.5 + results[3])) <= 1, switcher
        ui.click(new_button[0]+new_button[2]//2, new_button[1]+new_button[3]//2)
        ui.control("dialog", "Add to workspace")
        add = rounded_box("Add to workspace")
        assert add[:3] == switcher[:3] and abs(add[3] - (112 + results[3])) <= 1, add
        # A single click outside must both dismiss and activate the tab underneath.
        ui.click(153,22)
        closed()
        ui.control("frame", "Target")
        ui.key("ctrl+j")
        ui.control("dialog","Quick Switcher")
        ui.click(303,22)
        ui.wait("quick switcher dismissed by top tab",lambda: not ui.find("dialog","Quick Switcher"))
        ui.control("frame", "Other")
        print("Native selector bounds",width,height,switcher,results,new_button,add,flush=True)
    ui.xdo("windowsize", "--sync", ui.window, 1280, 800)
    ui.control("frame", "Other")
    ui.click(153, 22)
    ui.control("frame", "Target")
    ui.click(303, 22)
    ui.control("frame", "Other")
    before = snapshot()
    ui.wait("both restored local shells connected", lambda: len(ui.pty_masters()) == 2)
    restored_ttys = ui.pty_masters()
    workspace_search = "Search hosts, tags, or local shells..."
    quick_search = "Search hosts, open tabs, ssh user@host:port, or commands..."

    def entry_state(name, value, focused):
        entry = ui.find("entry", name)
        return (entry and ui.atspi.Text.get_text(entry, 0, -1) == value and
                entry.get_state_set().contains(ui.atspi.StateType.FOCUSED) == focused)

    def open_stacked(append):
        if append:
            picker()
        else:
            ui.key("ctrl+shift+j")
            ui.control("entry", workspace_search)
        ui.click_control(None, "Zulu")
        ui.control("button", "Add 1")
        ui.type_text("retain")
        ui.wait("workspace query and selection", lambda: entry_state(workspace_search, "retain", True))
        ui.key("ctrl+j")
        ui.wait("Quick Switch focused above workspace search", lambda:
                entry_state(quick_search, "", True) and entry_state(workspace_search, "retain", False))

    open_stacked(False)
    ui.key("Escape")
    ui.wait("Escape removed only Quick Switch and left focus on the shell", lambda:
            not ui.find("entry", quick_search) and entry_state(workspace_search, "retain", False))
    ui.type_text("ignored")
    assert entry_state(workspace_search, "retain", False)
    ui.click_control("entry", workspace_search)
    ui.type_text("more")
    ui.wait("original lower editor still accepts text", lambda: entry_state(workspace_search, "retainmore", True))
    ui.key("ctrl+j")
    ui.control("entry", quick_search)
    ui.click_control("entry", quick_search)
    ui.type_text("overlap")
    ui.wait("upper editor received the click and lower picker dismissed", lambda:
            entry_state(quick_search, "overlap", True) and not ui.find("entry", workspace_search))
    ui.key("Escape")
    ui.wait("both selectors closed", lambda: not ui.find("entry", quick_search))

    for append in (False, True):
        open_stacked(append)
        ui.click_control("button", "New Workspace")
        ui.wait("New Workspace replaced the lower picker with fresh, focused search", lambda:
                not ui.find("entry", quick_search) and entry_state(workspace_search, "", True)
                and ui.find("button", "Add") and not ui.find("button", "Add 1"))
        ui.type_text("fresh")
        ui.wait("replacement search accepts text", lambda: entry_state(workspace_search, "fresh", True))
        ui.click_control("button", "Cancel")
        closed()
        assert snapshot() == before and ui.pty_masters() == restored_ttys
    print("Stacked pickers matched Escape focus, overlapping pointer input, and fresh Create over both modes.", flush=True)

    editor = picker()
    box = bounds("Add to workspace")
    assert (box.x, box.y, box.width) == (304, 56, 672), (box.x, box.y, box.width)
    ui.key("Up")
    ui.key("space")
    ui.control("button", "Add 1")
    assert checked("Local Terminal")
    ui.key("space")
    ui.control("button", "Add")
    for _ in range(32):
        ui.key("Down")
    last = "测试终端"
    row, viewport = bounds(last), bounds("Session targets")
    assert viewport.y <= row.y and row.y + row.height <= viewport.y + viewport.height
    ui.key("Return")
    ui.control("button", "Add 1")
    assert checked(last)
    for term in ("last-tag", "test-account", "Workgroup", "ceshizhongduan", "cszd"):
        ui.key("ctrl+a")
        ui.type_text(term)
        ui.wait(f"filtered target for {term}", lambda: ui.atspi.Text.get_text(editor, 0, -1) == term
                and ui.find(None, last) and not ui.find(None, "Zulu"))
    ui.key("space")
    ui.wait("space inside query", lambda: ui.atspi.Text.get_text(editor, 0, -1) == "cszd ")
    ui.control("button", "Add 1")
    ui.key("Escape")
    closed()
    assert snapshot() == before and ui.pty_masters() == restored_ttys
    print("Long-list scroll, keyboard boundaries, Space and five host search fields passed.", flush=True)

    picker()
    ui.click_control(None, "Alpha")
    ui.control("button", "Add 1")
    ui.click_control("button", "Cancel")
    closed()
    assert snapshot() == before and ui.pty_masters() == restored_ttys
    editor = picker()
    ui.control("button", "Add")
    ui.click_control(None, "Alpha")
    ui.click_control(None, "Zulu")
    ui.control("button", "Add 2")
    ui.type_text("local terminal")
    ui.wait("filter preserves selection", lambda: ui.atspi.Text.get_text(editor, 0, -1) == "local terminal"
            and not ui.find(None, "Alpha") and not ui.find(None, "Zulu") and ui.find("button", "Add 2"))
    ui.key("Return")
    ui.control("button", "Add 3")
    assert snapshot() == before and ui.pty_masters() == restored_ttys
    ui.key("ctrl+Return")
    closed()
    ui.control("frame", "Target")
    ui.wait("three new PTYs", lambda: len(ui.pty_masters() - restored_ttys) == 3)
    ui.wait("four persisted target panes", lambda: len(snapshot()[2]["ws-target"]["panes"]) == 4)
    active, tabs, workspaces = snapshot()
    assert active == "ws-target" and tabs == before[1]
    assert workspaces["ws-other"] == before[2]["ws-other"]
    workspace = workspaces["ws-target"]
    order = pane_ids(workspace["root"])
    assert len(set(order)) == 4 and order[0] == "seed-ws-target", order
    assert [workspace["panes"][sid].get("hostId") for sid in order] == [None, None, "zulu", "alpha"]
    ui.wait("startup commands run in both saved shells", lambda: all((profile / name).is_file()
            and (profile / name).read_text() == name for name in ("Zulu", "Alpha")))
    print("Cancel preserved both workspaces. Ctrl+Enter appended three live PTYs in Vault order.", flush=True)


    def shell_report(marker, shell, cwd):
        target = shlex.quote(str(marker))
        ui.type_text("{ tty; pwd -P; readlink /proc/$$/exe; ps -o args= -p $$; } > " + target)
        ui.key("Return")
        ui.wait("shell recorded tty, working directory, executable and arguments",
                lambda: marker.is_file() and len(marker.read_text().splitlines()) == 4)
        tty, actual_cwd, executable, args = marker.read_text().splitlines()
        assert tty.startswith("/dev/pts/"), tty
        assert Path(executable).resolve() == Path(shell).resolve(), (executable, shell)
        assert Path(actual_cwd).resolve() == cwd.resolve(), (actual_cwd, cwd)
        assert ("--noprofile --norc" in args) == (shell == "/bin/bash"), args
        return int(Path(tty).name)

    def visible_toolbars(count):
        controls = [node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    for node in ui.elements() if node.get_name() == "Compose Bar"]
        return sorted(controls, key=lambda box: box.x) if len(controls) == count else None

    append_bars = ui.wait("four visible workspace toolbars", lambda: visible_toolbars(4))
    for i, toolbar in enumerate(append_bars[1:]):
        ui.click(toolbar.x, 380)
        shell_report(profile / ("append-pane-" + str(i)), "/bin/sh" if i == 0 else "/bin/bash", profile)

    def open_create():
        ui.key("ctrl+j")
        ui.control("button", "New Workspace")
        ui.type_text("nomatchinghost999")
        ui.click_control("button", "New Workspace")
        ui.control("entry", "Search hosts, tags, or local shells...")
        ui.control("button", "Add")

    def check_created(previous, previous_ptys, expected_hosts):
        closed()
        ui.wait("one more workspace", lambda: len(snapshot()[1]) == len(previous[1]) + 1)
        active, tabs, workspaces = snapshot()
        assert set(tabs) - set(previous[1]) == {active} and active.startswith("ws-")
        assert active not in previous[2] and set(workspaces) - set(previous[2]) == {active}
        ws = workspaces[active]
        order = pane_ids(ws["root"])
        assert ws["explicitWorkspace"] and ws["viewMode"] == "focus" and not ws.get("customName")
        assert len(order) == len(expected_hosts) and ws["focusedSessionId"] == order[0]
        assert [ws["panes"][sid].get("hostId") for sid in order] == expected_hosts
        if len(order) > 1:
            assert ws["root"]["type"] == "split"
            sizes = ws["root"]["sizes"]
            assert len(sizes) == len(order) and all(abs(size - sizes[0]) < .001 for size in sizes)
        ui.wait("new workspace PTYs", lambda: len(ui.pty_masters() - previous_ptys) == len(order))
        actual_ttys = []
        for i, sid in enumerate(order):
            if i:
                ui.click_control("button", ws["panes"][sid]["title"])
                ui.wait("selected focus pane", lambda: snapshot()[2][active]["focusedSessionId"] == sid)
            ui.click(760, 380)
            marker = profile / ("pty-" + sid)
            tty = shell_report(marker, "/bin/sh", Path.home() if expected_hosts[i] else profile)
            actual_ttys.append(tty)
        assert set(actual_ttys) == ui.pty_masters() - previous_ptys
        if len(order) > 1:
            # "Split" sits immediately to the right of the Add Terminal button.
            plus = bounds("Add Terminal")
            ui.click(plus.x + plus.width + 16, plus.y + plus.height / 2)
            ui.wait("show split view", lambda: snapshot()[2][active]["viewMode"] == "split")
            bars = ui.wait("three visible pane toolbars", lambda: visible_toolbars(len(order)))
            assert max(b.y for b in bars) - min(b.y for b in bars) < 2
            gaps = [right.x - left.x for left, right in zip(bars, bars[1:])]
            assert min(gaps) > 300 and max(gaps) - min(gaps) < 3, gaps
            for i, toolbar in enumerate(bars):
                ui.click(toolbar.x, 380)
                marker = profile / ("split-tty-" + order[i])
                ui.type_text("tty > " + shlex.quote(str(marker)))
                ui.key("Return")
                ui.wait("split pane reports its PTY", lambda: marker.exists() and marker.stat().st_size)
                assert int(Path(marker.read_text().strip()).name) == actual_ttys[i]
            print("Three equal-width, side-by-side pane toolbars at", [(b.x, b.y) for b in bars], flush=True)
        print(f"Created {active} in focus mode; ordered pane hosts {expected_hosts}, live PTYs {sorted(actual_ttys)}.", flush=True)

    before_create = snapshot()
    previous_ptys = ui.pty_masters()
    open_create()
    ui.click_control(None, "Zulu")
    ui.click_control("button", "Cancel")
    closed()
    assert snapshot() == before_create and ui.pty_masters() == previous_ptys
    open_create()
    ui.click_control(None, "Zulu")
    ui.click_control("button", "Add 1")
    check_created(before_create, previous_ptys, ["zulu"])
    before_multi = snapshot()
    previous_ptys = ui.pty_masters()
    open_create()
    for name in ("Alpha", "Zulu", "Local Terminal"):
        ui.click_control(None, name)
    ui.key("ctrl+Return")
    check_created(before_multi, previous_ptys, [None, "zulu", "alpha"])
    assert all((profile / name).read_text() == name for name in ("Alpha", "Zulu"))
    print("Saved startup commands ran only on append. All shells reported their expected executable and cwd.", flush=True)


def exercise(binary, profile):
    os.environ["SHELL"] = "/bin/sh"  # Distinguish the system shell from the configured Vault default.
    restore = seed(profile)
    with native_window(binary) as ui:
        check_window(ui, profile, restore)


if __name__ == "__main__":
    run_private(exercise, __doc__)
