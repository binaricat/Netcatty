"""Type two separate local paths with two live full-shell SFTP tabs and verify both listings."""

import json
from pathlib import Path
import runpy
from native_x11 import native_window, run_private

lab = runpy.run_path(str(Path(__file__).with_name("local-reconnect-x11.py")))


def exercise(binary, profile):
    host = {
        "id": "local",
        "label": "Snapshot host",
        "protocol": "local",
        "hostname": "localhost",
        "username": "",
        "tags": [],
        "os": "linux",
        "localShell": "/bin/bash",
    }
    (profile / "vault.json").write_text(
        json.dumps(
            {
                "schemaVersion": 1,
                "payload": {
                    "hosts": [
                        host,
                        dict(host, id="peer-host", label="Independent peer"),
                    ],
                    "keys": [],
                    "snippets": [],
                    "syncedAt": 0,
                },
            }
        )
    )
    catalogs = [profile / "source-catalog", profile / "peer-catalog"]
    names = ["only-in-source.txt", "only-in-peer.txt"]
    for path, marker in zip(catalogs, names):
        path.mkdir()
        (path / marker).write_text(marker)
    with native_window(binary) as ui:
        lab["open_saved"](ui)
        lab["tab_action"](ui, "Copy Tab to New Window")
        source = lab["focus_popup"](ui)
        peer = ui.window
        ui.wait("two live local shells", lambda: len(ui.pty_masters()) == 2)

        def activate(xid):
            ui.window = xid
            ui.xdo("windowraise", xid)
            ui.xdo("windowfocus", "--sync", xid)

        def children(root):
            pending = [root]
            while pending:
                node = pending.pop()
                yield node
                pending.extend(child for child in ui.children(node) if child)

        def bounds(node):
            return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

        ui.key("ctrl+j")
        ui.control(
            "entry", "Search hosts, open tabs, ssh user@host:port, or commands..."
        )
        ui.type_text("Independent peer")
        ui.key("Return")
        ui.control("frame", "Independent peer")

        def frame(width):
            for n in ui.elements():
                if n.get_role_name() == "frame" and n.get_name() == "SFTP":
                    is_peer = any(
                        c.get_role_name() == "page tab"
                        and c.get_name() == "Independent peer"
                        for c in children(n)
                    )
                    if is_peer == (width == 1400):
                        return n
            return None

        def field(width):
            f = frame(width)
            return (
                next(
                    (
                        n
                        for n in children(f)
                        if n.get_role_name() == "entry"
                        and 0 <= bounds(n).x < width // 2
                        and 50 <= bounds(n).y <= 110
                    ),
                    None,
                )
                if f
                else None
            )

        def read(n):
            return ui.atspi.Text.get_text(n, 0, -1)

        def names_in(width):
            return [(n.get_role_name(), n.get_name()) for n in children(frame(width))]

        def open_sftp(xid, width):
            activate(xid)
            ui.click(53, 20)
            ui.key("ctrl+2")
            return ui.wait(
                "SFTP in the window containing expected work tabs", lambda: frame(width)
            )

        # Open both root tabs before either text input receives focus.
        open_sftp(peer, 1400)
        open_sftp(source, 1280)

        def edit(xid, width, path):
            activate(xid)
            ui.click(width // 2 - 20, 81)
            node = ui.wait("editable local path", lambda: field(width))
            r = bounds(node)
            ui.click(r.x + r.width // 2, r.y + r.height // 2)
            ui.key("ctrl+a")
            ui.type_text(str(path))
            ui.wait("typed path into owning SFTP form", lambda: read(node) == str(path))

        def listing(width, own, other):
            visible = names_in(width)
            return (
                field(width) is None
                and any(name == own for _, name in visible)
                and all(name != other for _, name in visible)
            )

        def verify_switch(first, second, paths, markers):
            first_xid, first_width = first
            second_xid, second_width = second
            edit(first_xid, first_width, paths[0])
            edit(second_xid, second_width, paths[1])
            ui.wait(
                "leaving the first window submitted its own path",
                lambda: listing(first_width, markers[0], markers[1]),
            )
            assert read(field(second_width)) == str(paths[1])
            ui.key("Return")
            ui.wait(
                "Enter in the second window submitted its own path",
                lambda: listing(second_width, markers[1], markers[0]),
            )
            assert listing(first_width, markers[0], markers[1])

        main_window = (source, 1280)
        peer_window = (peer, 1400)
        verify_switch(main_window, peer_window, catalogs, names)
        nested = [p / "nested" for p in reversed(catalogs)]
        markers = ["nested-peer.txt", "nested-source.txt"]
        for path, marker in zip(nested, markers):
            path.mkdir()
            (path / marker).touch()
        verify_switch(peer_window, main_window, nested, markers)
        print(
            "Blur and Enter each navigated the owning local SFTP pane in both window orders.",
            flush=True,
        )


if __name__ == "__main__":
    run_private(exercise, "peer-sftp-x11.py PATH_TO_BINARY")
