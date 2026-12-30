"""Real SFTP filter lifetime checks for a file pane or terminal sidebar."""

from pathlib import Path
import json
import os
import subprocess
import time


def key_conflict():
    case = os.environ.get("NETCATTY_SFTP_KEY_CONFLICT")
    if not case:
        return None
    pc = {"pc": "Ctrl + F"}
    profile = {
        "rename": ("pc", "ctrl+c", {"sftp-rename": {"pc": "Ctrl + C"}}, False, False),
        "rename-extra": ("pc", "ctrl+c", {"sftp-rename": {"extra": [{"pc": "Ctrl + C"}]}}, False, False),
        "quick": ("pc", "ctrl+f", {"quick-switch": pc}, True, False),
        "unavailable": ("pc", "ctrl+f", {"add-session-to-workspace": pc}, False, False),
        "both": ("pc", "ctrl+f", {"quick-switch": pc, "search-terminal": pc}, True, True),
        "disabled": ("disabled", "ctrl+f", {"quick-switch": pc}, False, False),
        "mac-extra": ("mac", "super+f", {"quick-switch": {"extra": [{"mac": "⌘ + F"}]}}, True, False),
    }[case]
    return dict(zip(("scheme", "chord", "bindings", "quick", "filter"), profile))


def verify(ui, part, cwd, child, server, docker, item, start, bounds):
    if os.environ.get("NETCATTY_SFTP_MODAL_KEYS") == "1":
        from sftp_modal_keys import verify_modal_keys
        return verify_modal_keys(ui, part, cwd, server, docker, item, bounds)
    if os.environ.get("NETCATTY_SFTP_MENU_GEOMETRY") == "1":
        from sftp_menu_geometry import verify_menu
        return verify_menu(ui, part, item, bounds)
    rebound = os.environ.get("NETCATTY_SFTP_FILTER_REBIND") == "1"
    search_key = "ctrl+g" if rebound else "ctrl+f"

    def click(node):
        rect = bounds(node)
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)

    def lookup(name, role=None):
        return next(
            (
                node
                for node in ui.elements()
                if node.get_name() == name
                and (role is None or node.get_role_name() == role)
                and bounds(node).width
                and (part == "sidebar" or (bounds(node).x < 640) == (part == "left"))
            ),
            None,
        )

    def field():
        return lookup("Filter by filename...", "entry") or lookup(
            "Filter files...", "entry"
        )

    def click_field():
        def click_current():
            current = field()
            if not current:
                return False
            click(current)
            return True
        ui.wait(f"{part} visible filter input", click_current)

    def read():
        e = field()
        return ui.atspi.Text.get_text(e, 0, -1) if e else None

    def wait_value(wanted):
        ui.wait(f"{part} query {wanted!r}", lambda: read() == wanted)

    def focused():
        e = field()
        return e and e.get_state_set().contains(ui.atspi.StateType.FOCUSED)

    if os.environ.get("NETCATTY_SFTP_ENTRY_DIALOGS") == "1":
        from sftp_entry_defaults import verify_entries
        return verify_entries(ui, part, cwd, server, docker, item, bounds)
    conflict = key_conflict()
    if conflict and "sftp-rename" in conflict["bindings"]:
        from sftp_rename_shortcut import verify_rename
        return verify_rename(ui, part, cwd, server, docker, item, start, click, bounds)
    if conflict:
        def check_chord(origin):
            ui.key(conflict["chord"])
            time.sleep(.6)
            quick = ui.find("dialog", "Quick Switcher")
            query = field()
            assert bool(quick) == conflict["quick"], (part, origin, "Quick Switch", bool(quick))
            assert bool(query) == conflict["filter"], (part, origin, "file filter", bool(query))
            if quick:
                quick_input = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                assert quick_input.get_state_set().contains(ui.atspi.StateType.FOCUSED)
                ui.key("Escape")
                ui.wait("Quick Switch dismissed", lambda: not ui.find("dialog", "Quick Switcher"))
            if query:
                click_field()
                ui.key("Escape")
                ui.wait("filter dismissed", lambda: not field())
            print(part, origin, "quick", bool(quick), "filter", bool(query), flush=True)
        start(part)
        check_chord("path")
        if lookup("/path/to/directory", "entry"):
            ui.key("Escape")
        click(item("Switch to tree view", part, "button"))
        check_chord("tree toolbar")
        click(item("Switch to list view", part, "button"))
        return

    def button(name):
        click(item(name, part, "button"))

    def toggle():
        button("Filter")

    def navigate(path, key="Return"):
        start(part)
        ui.type_text(path)
        ui.key(key)
        ui.wait(
            "directory input dismissed",
            lambda: not ui.find("entry", "/path/to/directory"),
        )

    marker = "local-marker.txt" if part == "left" else "remote-marker.txt"
    click(item(marker, part))
    ui.key(search_key)
    ui.wait("first filter focus", focused)
    entry_bounds = bounds(field())
    filter_box = next(
        node
        for node in ui.elements()
        if node.get_name() == "Filter"
        and node.get_role_name() != "button"
        and bounds(node).x <= entry_bounds.x
        and bounds(node).x + bounds(node).width >= entry_bounds.x + entry_bounds.width
        and abs(bounds(node).y - entry_bounds.y) < 10
    )
    bar_bounds = bounds(filter_box)
    close = next(
        node
        for node in ui.elements()
        if node.get_name() == "Close"
        and node.get_role_name() == "button"
        and abs(bounds(node).y - entry_bounds.y) < 10
        and bounds(node).x > entry_bounds.x
    )
    close_bounds = bounds(close)
    assert bar_bounds.height == 32, bar_bounds
    assert (close_bounds.width, close_bounds.height) == (24, 24), close_bounds
    print(
        part,
        "filter layout (bar, accessible text bounds, close button)",
        (bar_bounds.width, bar_bounds.height),
        (entry_bounds.width, entry_bounds.height),
        (close_bounds.width, close_bounds.height),
        flush=True,
    )
    ui.type_text("marker")
    wait_value("marker")
    click(item(marker, part))
    ui.key(search_key)
    ui.wait("shortcut refocuses visible filter", focused)
    wait_value("marker")
    assert ui.atspi.Text.get_n_selections(field()) == 0
    toggle()
    wait_value(None)
    assert not lookup("visible-lab")
    toggle()
    ui.wait("toggle refocuses", focused)
    wait_value("marker")
    toggle()
    wait_value(None)
    start(part)
    if rebound:
        ui.key("ctrl+f")
        time.sleep(.2)
        path = ui.control("entry", "/path/to/directory")
        assert path.get_state_set().contains(ui.atspi.StateType.FOCUSED) and field() is None
    ui.key(search_key)
    ui.wait("path input handed focus to its file filter", focused)
    wait_value("marker")
    ui.key(search_key)
    ui.wait("search shortcut kept focus in the filter", focused)
    wait_value("marker")
    ui.wait("path closed on blur", lambda: not ui.find("entry", "/path/to/directory"))
    ui.key("Home")
    ui.key("shift+Right")
    ui.key("shift+Right")
    ui.key(search_key)
    ui.type_text("z")
    wait_value("zrker")
    ui.key("ctrl+a")
    ui.type_text("marker")
    wait_value("marker")
    cancelled = cwd + "/cancelled-filter-path-" + part
    navigate(cancelled, "Escape")
    ui.key(search_key)
    wait_value("marker")
    item(marker, part)
    if part != "left":
        assert cancelled not in docker("exec", server, "cat", "/tmp/netcatty-sftp-requests.log")
    print(part, "editable path handed the retained query to the focused filter", flush=True)
    missing = cwd + "/no-sftp-filter-path-" + part
    if part != "left":
        workers = docker(
            "exec", server, "ps", "-C", "sftp-server", "-o", "pid="
        ).split()
        assert workers
        docker("exec", server, "kill", "-STOP", *workers)
        try:
            navigate(missing)
            wait_value("")
            click_field()
            ui.type_text("in-flight")
            wait_value("in-flight")
            ui.key("ctrl+1")
            search = ui.control(
                "entry",
                "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...",
            )
            click(search)
            ui.type_text("focus-proof")
        finally:
            docker("exec", server, "kill", "-CONT", *workers)
        ui.wait(
            "server handled failed navigation",
            lambda: missing
            in docker(
                "exec",
                server,
                "sh",
                "-c",
                "cat /tmp/netcatty-sftp-requests.log 2>/dev/null || true",
            ),
        )
        time.sleep(0.4)
        assert search.get_state_set().contains(ui.atspi.StateType.FOCUSED)
        assert ui.atspi.Text.get_text(search, 0, -1) == "focus-proof"
        ui.key("ctrl+a")
        ui.key("BackSpace")
        if part == "sidebar":
            ui.click_control("page tab", "Path host")
        else:
            ui.key("ctrl+2")
    else:
        navigate(missing)
    wait_value("marker")
    item(marker, part)
    navigate(cwd + "/visible-lab", search_key)
    wait_value("")
    item(child, part)
    print(part, "search committed the typed directory on blur; Escape left it unchanged", flush=True)
    if part != "left":
        success = cwd + "/success-" + part
        docker("exec", "-u", "nctclone", server, "mkdir", "-p", success)
        docker("exec", "-u", "nctclone", server, "touch", success + "/success-proof")
        docker("exec", server, "kill", "-STOP", *workers)
        try:
            navigate(success)
            wait_value("")
            click_field()
            ui.type_text("pending-success")
            wait_value("pending-success")
        finally:
            docker("exec", server, "kill", "-CONT", *workers)
        wait_value("")
        item("success-proof", part)
        navigate(cwd + "/visible-lab")
        item(child, part)
        docker("exec", server, "chmod", "000", cwd + "/visible-lab")
        try:
            docker("exec", server, "kill", "-STOP", *workers)
            try:
                click(item(child, part))
                ui.key("F5")
                click_field()
                ui.type_text("child")
                wait_value("child")
            finally:
                docker("exec", server, "kill", "-CONT", *workers)
            ui.wait(
                "refresh denied by server",
                lambda: "permission denied"
                in docker(
                    "exec", server, "cat", "/tmp/netcatty-sftp-requests.log"
                ).lower()
                or any(
                    "permission denied" in (node.get_name() or "").lower()
                    for node in ui.elements()
                ),
            )
            wait_value("child")
        finally:
            docker("exec", server, "chmod", "755", cwd + "/visible-lab")
    else:
        click_field()
        ui.type_text("child")
        wait_value("child")
    click(item(child, part))
    ui.key("F5")
    time.sleep(0.3)
    wait_value("child")
    click_field()
    ui.key("Escape")
    wait_value("")
    ui.key("Escape")
    wait_value(None)
    toggle()
    ui.wait("empty filter focused", focused)
    toggle()
    wait_value(None)
    toggle()
    ui.wait("empty filter reopened", focused)
    wait_value("")
    ui.type_text("child")
    wait_value("child")
    button("Switch to tree view")
    wait_value(None)
    if rebound:
        ui.key("ctrl+f")
        time.sleep(.2)
        assert field() is None
    ui.key(search_key)
    ui.wait("toolbar activation kept the search shortcut with this pane", focused)
    wait_value("")
    ui.key("Escape")
    wait_value(None)
    print(part, "tree toolbar kept the shortcut in the same file pane", flush=True)
    button("Switch to list view")
    toggle()
    ui.wait("filter reopened after tree", focused)
    wait_value("")
    toggle()
    navigate(cwd)
    item(marker, part)
    button("Switch to tree view")

    def branch():
        r = bounds(item("visible-lab", part))
        ui.click(r.x + 18, r.y + r.height // 2)

    branch()
    item(child, part)
    toggle()
    ui.wait("tree filter focus", focused)
    ui.type_text("CHILD")
    wait_value("CHILD")
    item(child, part)
    item("visible-lab", part)
    assert not lookup(marker)
    branch()
    ui.wait(
        "collapse removes unmatched ancestor and child",
        lambda: not lookup("visible-lab") and not lookup(child),
    )
    click_field()
    ui.key("ctrl+a")
    ui.type_text("folder")
    wait_value("folder")
    assert not lookup("visible-lab") and lookup("..")
    click_field()
    ui.key("ctrl+a")
    ui.type_text("agent" if part == "left" else "nctclone")
    wait_value("agent" if part == "left" else "nctclone")
    assert not lookup(marker)
    button("Switch to list view")
    wait_value("agent" if part == "left" else "nctclone")
    entry_bounds = bounds(field())
    close = next(
        node
        for node in ui.elements()
        if node.get_name() == "Close"
        and node.get_role_name() == "button"
        and abs(bounds(node).y - entry_bounds.y) < 10
        and bounds(node).x > entry_bounds.x
    )
    click(close)
    wait_value(None)
    item(marker, part)
    toggle()
    ui.wait("filename filter reopened for whitespace", focused)
    ui.type_text("   ")
    wait_value("   ")
    item(marker, part)
    item("..", part)
    ui.key("ctrl+a")
    ui.type_text("no-matching-filename")
    wait_value("no-matching-filename")
    item("..", part)
    assert not lookup(marker)
    ui.key("Escape")
    wait_value("")
    ui.key("Escape")
    wait_value(None)
    print(
        part,
        "expanded child retained its ancestor; collapse removed both; file owner excluded",
        flush=True,
    )
    print(
        part,
        "focus, toggle, refresh, directory success and rollback, Escape, tree and empty filters passed",
        flush=True,
    )


def release(checkout, dist):
    import runpy

    lab = Path(__file__).resolve().parent
    api = runpy.run_path(str(lab / "remote-copy-x11.py"))
    protocol = os.environ.get("NETCATTY_SFTP_RENAME_PROTOCOL")
    with api["openssh"](log_sftp=True, sftp_subsystem=protocol != "auto-fallback") as (container, port, _, password):
        host = dict(
            id="filter-proof",
            label="Filter proof",
            protocol="ssh",
            hostname="127.0.0.1",
            port=port,
            username="nctclone",
            password=password,
            authMethod="password",
            autoOpenSftpPanel=True,
            tags=[],
        )
        if protocol == "scp":
            host["sftpFileProtocol"] = "scp"
        api["docker"](
            "exec",
            "-u",
            "nctclone",
            container,
            "sh",
            "-ec",
            "cd && mkdir visible-lab && touch remote-marker.txt visible-lab/remote-child.txt",
        )
        if os.environ.get("NETCATTY_SFTP_ENTRY_DIALOGS") == "1":
            from sftp_entry_defaults import seed
            seed(api["docker"], container)
        if os.environ.get("NETCATTY_HISTORY_SNIPPET_KEYS") == "1":
            api["docker"]("exec", "-u", "nctclone", container, "sh", "-ec",
                         "printf 'printf history-capture-proof\\n' > /home/nctclone/.bash_history")
        spec = dict(mode="filter", hosts=[host], container=container, keyConflict=key_conflict(),
                    filterRebound=os.environ.get("NETCATTY_SFTP_FILTER_REBIND") == "1")
        subprocess.run(
            [
                "dbus-run-session",
                "--",
                "xvfb-run",
                "-a",
                "-s",
                "-screen 0 1440x1000x24",
                "node",
                str(lab / "session-window-reference.cjs"),
                str(checkout),
                str(dist),
            ],
            env={**os.environ, "NETCATTY_SFTP_SIDEBAR_SPEC": json.dumps(spec)},
            check=True,
        )
        if protocol in ("scp", "auto-fallback"):
            sessions = api["docker"]("exec", container, "cat", "/tmp/remote-copy-sshd.log")
            assert "Starting session: command" in sessions and "subsystem 'sftp'" not in sessions
            print(f"Electron used SSH shell commands for the selected {protocol} file protocol.", flush=True)
