"""Validate whole-workspace Copy Tab with the native Linux app, saved layouts and real PTYs."""
import json
from pathlib import Path
from shlex import quote

from native_x11 import native_window, run_private


def seed(profile):
    hosts, panes = [], {}
    for i, sid in enumerate(("one", "two", "three")):
        directory = profile / f"saved {i}"
        directory.mkdir()
        host = {"id": sid, "label": sid.title(), "hostname": "localhost", "protocol": "local",
                "username": "", "tags": [], "os": "linux", "localShell": "/bin/sh", "localStartDir": str(directory)}
        hosts.append(host)
        panes[sid] = {"tabId": sid, "title": sid.title(), "protocol": "local", "address": "localhost",
                      "hostId": sid, "localShell": "/bin/sh", "localStartDir": str(directory)}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0}}))
    def leaf(sid):
        return {"type": "pane", "id": "leaf-" + sid, "sessionId": sid}
    root = {"type": "split", "id": "outer", "direction": "horizontal", "sizes": [.4, .6], "children": [
        leaf("one"), {"type": "split", "id": "inner", "direction": "vertical", "sizes": [.25, .75],
                      "children": [leaf("two"), leaf("three")]}]}
    ws = {"explicitWorkspace": True, "customName": "Lab", "viewMode": "focus", "focusedSessionId": "two",
          "focusSessionOrder": ["three", "one", "two"],
          "root": root, "panes": panes, "sessionNames": {"one": "Build shell"}, "sessionFontSizes": {"two": 18}}
    tab = {"tabId": "ws-lab", "title": "Lab", "protocol": "local", "address": "localhost"}
    other = {**tab, "tabId": "ws-other", "title": "Other"}
    restore = profile / "session-restore.json"
    restore.write_text(json.dumps({"tabs": [tab, other], "workspaces": {"ws-lab": ws, "ws-other": {
        "explicitWorkspace": True, "customName": "Other", "focusedSessionId": "other", "viewMode": "split",
        "root": leaf("other"), "panes": {"other": {**other, "tabId": "other"}}}}, "activeTabId": "ws-other", "savedAtMs": 0}))
    return restore


def nodes(node):
    yield node
    for child in node.get("children", []):
        yield from nodes(child)


def exercise(binary, profile):
    restore = seed(profile)
    def snapshot():
        return json.loads(restore.read_text())

    def members(ws):
        return [n["sessionId"] for n in nodes(ws["root"]) if n["type"] == "pane"]

    def verify_layout(source, copied):
        old, new = list(nodes(source["root"])), list(nodes(copied["root"]))
        assert not {n["id"] for n in old}.intersection(n["id"] for n in new)
        assert len(old) == len(new) == 5, (old, new)
        for a, b in zip(old, new):
            assert (a["type"], a.get("direction"), a.get("sizes")) == (b["type"], b.get("direction"), b.get("sizes"))
        ids = members(copied)
        assert not set(ids).intersection(members(source))
        assert [copied["panes"][sid]["hostId"] for sid in ids] == ["one", "two", "three"]
        assert members(source).index(source["focusedSessionId"]) == ids.index(copied["focusedSessionId"])
        assert copied["customName"] == source["customName"] == "Lab" and copied["viewMode"] == source["viewMode"]
        assert not copied.get("sessionNames") and copied["panes"][ids[0]]["title"] == "Build shell"
        assert copied["sessionFontSizes"][ids[1]] == 18
        order = dict(zip(members(source), ids))
        assert copied["focusSessionOrder"] == [order[sid] for sid in source["focusSessionOrder"]]
        return ids

    with native_window(binary) as ui:
        ui.control("frame", "Other")
        ui.wait("four recovered local PTYs across the foreground and background workspaces",
                lambda: len(ui.pty_masters()) == 4)
        restored_ttys = ui.pty_masters()
        def saved():
            return snapshot()["workspaces"]
        def after_copy(source):
            ui.wait("new active copy saved", lambda: snapshot()["activeTabId"] not in (source, "ws-other"))
            data = snapshot()
            new = data["activeTabId"]
            ids = [tab["tabId"] for tab in data["tabs"]]
            assert ids[ids.index(source) + 1] == new and ids[-1] == "ws-other", ids
            verify_layout(saved()[source], saved()[new])
            return new

        ui.open_menu(153, 22, "Copy Tab")
        ui.click_control("menu item", "Copy Tab")
        ui.wait("three new terminals from the background workspace", lambda: len(ui.pty_masters() - restored_ttys) == 3)
        first = after_copy("ws-lab")
        def visit(ws, index):
            sid = members(saved()[ws])[index]
            pane = saved()[ws]["panes"][sid]
            label = saved()[ws].get("sessionNames", {}).get(sid, pane["title"])
            ui.click_control("button", label)
            ui.wait("focused pane " + sid, lambda: saved()[ws]["focusedSessionId"] == sid)
            ui.click(760, 380)

        def shell_report(tag, move_to=None):
            output = profile / tag
            command = "cd " + quote(str(move_to)) + " && " if move_to else ""
            ui.type_text(command + "{ tty; pwd -P; } > " + quote(str(output)))
            ui.key("Return")
            ui.wait("shell output " + tag, lambda: output.exists() and len(output.read_text().splitlines()) == 2)
            tty, path = output.read_text().splitlines()
            return int(Path(tty).name), Path(path)

        original_ttys = set()
        for i in range(3):
            visit(first, i)
            tty, path = shell_report(f"start-{i}")
            assert path == profile / f"saved {i}"
            original_ttys.add(tty)
            live = profile / f"live {i}"
            live.mkdir()
            assert shell_report(f"moved-{i}", live) == (tty, live)
        assert original_ttys == ui.pty_masters() - restored_ttys
        def drag_row(name, destination, after):
            def box(label):
                return ui.control("button", label).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            start, end = box(name), box(destination)
            x = start.x + start.width // 2
            y = start.y + start.height // 2
            target_y = end.y + (end.height - 3 if after else 3)
            ui.xdo("mousemove", "--window", ui.window, x, y, "mousedown", 1,
                   "mousemove", "--window", ui.window, x + 10, y, "sleep", ".1",
                   "mousemove", "--window", ui.window, x, target_y, "sleep", ".1", "mouseup", 1)
        one, two, three = members(saved()[first])
        drag_row("Build shell", "Three", False)
        ui.wait("dragged row before first sibling", lambda: saved()[first]["focusSessionOrder"] == [one, three, two])
        drag_row("Build shell", "Two", True)
        ui.wait("dragged row after last sibling", lambda: saved()[first]["focusSessionOrder"] == [three, two, one])
        assert saved()[first]["focusedSessionId"] == three
        assert members(saved()[first]) == [one, two, three]
        first_row = ui.control("button", "Build shell").path
        # The first copy occupies the second work tab, between Lab and Other.
        ui.xdo("mousemove", "--window", ui.window, 303, 22, "click", "--repeat", "2", "1")
        ui.wait("three additional terminals from double-clicking the active workspace", lambda: len(ui.pty_masters() - restored_ttys) == 6)
        second = after_copy(first)
        ui.wait("second copy's focus sidebar rendered", lambda: (row := ui.find("button", "Build shell"))
                and row.path != first_row)
        new_ttys = []
        for i in range(3):
            visit(second, i)
            tty, path = shell_report(f"copied-{i}")
            assert path == profile / f"live {i}", (i, path)
            new_ttys.append(tty)
        assert set(new_ttys) == ui.pty_masters() - original_ttys - restored_ttys
        plus = ui.control("button", "Add Terminal").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(plus.x + plus.width + 16, plus.y + plus.height / 2)
        ui.wait("copied workspace switched to split view", lambda: saved()[second]["viewMode"] == "split")
        def toolbars():
            boxes = [n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                     for n in ui.elements() if n.get_name() == "Compose Bar"]
            return sorted(boxes, key=lambda box: (box.x, box.y)) if len(boxes) == 3 else None
        bars = ui.wait("three visible terminal toolbars", toolbars)
        left, upper, lower = bars
        assert left.x < upper.x and upper.x == lower.x and left.y == upper.y < lower.y
        for i, box in enumerate(bars):
            ui.click(box.x, box.y + box.height + 36)
            tty, path = shell_report(f"split-{i}")
            assert tty == new_ttys[i] and path == profile / f"live {i}"
        ui.click(303, 22)
        ui.wait("original copy selected again", lambda: snapshot()["activeTabId"] == first)
        visit(first, 0)
        tty, path = shell_report("original-still-live")
        assert tty in original_ttys and path == profile / "live 0"
        ui.click(153, 22)
        ui.wait("restored source selected again", lambda: snapshot()["activeTabId"] == "ws-lab")
        visit("ws-lab", 0)
        tty, path = shell_report("restored-still-live")
        assert tty in restored_ttys and path == profile / "saved 0"
        for label, expected in (("Two", "saved 1"), ("Build shell", "saved 0")):
            box = ui.control("button", label).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            output = profile / ("fast-" + expected.replace(" ", "-"))
            # Keep selection, the first canvas click and the first typed character in one
            # X11 sequence so a superseded hit target cannot silently consume the command.
            ui.xdo("mousemove", "--window", ui.window, box.x + 20, box.y + box.height // 2, "click", "1",
                   "mousemove", "--window", ui.window, 760, 380, "click", "1",
                   "type", "--clearmodifiers", "--delay", "0", "--", "pwd -P > " + quote(str(output)))
            ui.key("Return")
            ui.wait("first input after selecting " + label,
                    lambda: output.exists() and output.read_text().strip() == str(profile / expected))
        print("Split view toolbar positions", [(b.x, b.y) for b in bars])
        print("Menu and double-click copied nested layout, position, names, focus and font override.")
        print("Six distinct PTYs; all three live shell working directories followed the correct pane.")


if __name__ == "__main__":
    run_private(exercise, __doc__)
