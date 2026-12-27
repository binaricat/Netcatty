"""Right-click terminal tools on real SSH and local panes in a mixed GPUI workspace."""

import json, os, runpy, time, tempfile
from pathlib import Path
from native_x11 import native_window, run_private

LAB = Path(__file__).resolve().parent
fixtures = runpy.run_path(str(LAB / "terminal-tools-service.py"))


def exercise(binary, profile):
    strict = os.environ.get("NETCATTY_AUDIT_BASELINE") != "1"
    with (
        fixtures["endpoints"](profile) as spec,
        tempfile.TemporaryDirectory(
            prefix="netcatty-tools-local-", dir=Path.home()
        ) as local_mark,
    ):
        ssh, telnet, local, serial = spec["hosts"]
        local["localStartDir"] = str(profile)
        (profile / "only-on-local").touch()
        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {
                        "hosts": spec["hosts"],
                        "keys": [],
                        "snippets": [],
                        "syncedAt": 0,
                    },
                }
            )
        )
        (profile / "settings.json").write_text(
            json.dumps(
                {
                    "settings": {
                        "terminalSettings": {
                            "sshAutoReconnectEnabled": True,
                            "verifyHostKeys": False,
                            "disconnectedNoticeMode": "inline",
                            "rightClickBehavior": "context-menu",
                        },
                        "systemPrefs": {"restorePreviousSession": True},
                    }
                }
            )
        )

        def pane(sid, host):
            return {
                "title": host["label"],
                "tabId": sid,
                "hostId": host["id"],
                "protocol": host["protocol"],
                "address": host["hostname"],
                **(
                    {"selectedPort": ssh["port"]}
                    if host == ssh
                    else {"localShell": "/bin/bash", "localStartDir": str(profile)}
                ),
            }

        root = {
            "type": "split",
            "id": "root",
            "direction": "horizontal",
            "sizes": [0.5, 0.5],
            "children": [
                {"type": "pane", "id": "leaf-" + i, "sessionId": i}
                for i in ("left", "right")
            ],
        }
        archive = profile / "session-restore.json"
        ws = {
            "explicitWorkspace": True,
            "customName": "Tool owners",
            "viewMode": "split",
            "focusedSessionId": "right",
            "root": root,
            "panes": {"left": pane("left", ssh), "right": pane("right", local)},
        }
        archive.write_text(
            json.dumps(
                {
                    "activeTabId": "ws",
                    "savedAtMs": 0,
                    "tabs": [
                        {
                            "tabId": "ws",
                            "title": "Tool owners",
                            "protocol": "local",
                            "address": "localhost",
                        }
                    ],
                    "workspaces": {"ws": ws},
                }
            )
        )
        server = fixtures["fixture"]["docker"]

        def log():
            return server("exec", spec["container"], "cat", "/tmp/remote-copy-sshd.log")

        def count():
            return log().count("subsystem 'sftp'")

        def focus():
            return json.loads(archive.read_text())["workspaces"]["ws"][
                "focusedSessionId"
            ]

        with native_window(binary) as ui:
            ui.wait("SSH shell", lambda: "Starting session: shell" in log())
            ui.click(900, 332)
            ui.type_text("echo right > " + spec["marker"])
            ui.key("Return")
            ui.wait("physical local pane", lambda: Path(spec["marker"]).exists())

            def menu(x, y, label):
                ui.open_menu(x, y, label)
                return [
                    n.get_name()
                    for n in ui.elements()
                    if n.get_role_name() == "menu item"
                ]

            def press(label):
                ui.click_control("menu item", label)

            def check(mark, ok, details):
                print(mark, ok, details, flush=True)
                if strict:
                    assert ok, details

            items = menu(165, 204, "Open SFTP")
            check("SSH context", ("Open Browser" in items), items)
            if strict:

                def row(label):
                    item = ui.control("menu item", label)
                    return item.get_component_iface().get_extents(
                        ui.atspi.CoordType.WINDOW
                    )

                selected, files, browser_row = [
                    row(name) for name in ("Select All", "Open SFTP", "Open Browser")
                ]
                assert files.height == browser_row.height == 32
                assert selected.y < files.y < browser_row.y
            before = count()
            press("Open SFTP")
            ui.wait("sidebar appeared", lambda: ui.find(None, "Edit path"))
            found = ui.wait(
                "source or incorrect local files",
                lambda: next(
                    (
                        n.get_name()
                        for n in ui.elements()
                        if n.get_name()
                        in ["only-on-local", "only-on-remote", Path(local_mark).name]
                    ),
                    None,
                ),
            )
            check(
                "clicked SSH despite focused local sibling",
                found == "only-on-remote" and count() > before,
                (found, focus(), count(), before),
            )
            if strict:
                # A right mouse-down changes the displayed host before a menu row is pressed.
                menu(630, 229, "Open SFTP")
                ui.wait(
                    "right pane and local files selected on mouse-down",
                    lambda: focus() == "right" and ui.find(None, Path(local_mark).name),
                )
                press("Open SFTP")
                ui.wait(
                    "context command closed SFTP",
                    lambda: not ui.find(None, "Edit path"),
                )
                menu(163, 202, "Open SFTP")
                press("Open SFTP")
                ui.wait(
                    "SSH files after reopening", lambda: ui.find(None, "only-on-remote")
                )
            browser = "Open Browser" if strict else "Open Host Browser"
            ui.click(780, 260)
            menu(124, 226, browser)
            press(browser)
            time.sleep(0.5)
            check(
                "browser action chose origin",
                focus() == "left",
                (
                    focus(),
                    [
                        (n.get_role_name(), n.get_name())
                        for n in ui.elements()
                        if n.get_name() and "rowser" in n.get_name()
                    ][:8],
                ),
            )
            menu(124, 226, browser)
            press(browser)
            time.sleep(0.4)
            check(
                "reopening Browser kept panel",
                bool(ui.find("entry", "Web address")),
                [n.get_name() for n in ui.elements() if n.get_name()][:30],
            )

            def vault(label):
                ui.key("ctrl+j")
                ui.control(
                    "entry",
                    "Search hosts, open tabs, ssh user@host:port, or commands...",
                )
                ui.type_text(label)
                time.sleep(0.35)
                ui.key("Return")
                time.sleep(0.65)

            vault(telnet["label"])
            ui.click(300, 350)
            ui.type_text("telnet-physical")
            ui.key("Return")
            ui.wait(
                "actual Telnet bytes",
                lambda: (
                    Path(spec["telnet"]).exists()
                    and b"telnet-physical" in Path(spec["telnet"]).read_bytes()
                ),
            )
            items = menu(210, 232, "Open SFTP")
            check(
                "Telnet canvas without Browser",
                not any("Browser" in s for s in items),
                items,
            )
            ui.key("Escape")
            if spec["serialCase"]:
                vault(serial["label"])
                ui.click(300, 350)
                ui.type_text("serial-physical")
                ui.key("Return")
                items = menu(210, 232, "Copy")
                check(
                    "Serial canvas excludes both files and Browser",
                    not any("SFTP" in label or "Browser" in label for label in items),
                    items,
                )
                ui.key("Escape")
                if strict:
                    assert not ui.find("button", "Open SFTP") and not ui.find(
                        "button", "Open Browser"
                    )
                vault(telnet["label"])
            if strict:
                ui.control("button", "Open SFTP")
                assert not ui.find("button", "Open Browser")
                vault(ssh["label"])
                ui.control("button", "Open SFTP")
                ui.click_control("button", "Open SFTP")
                ui.wait(
                    "physical SSH via toolbar", lambda: ui.find(None, "only-on-remote")
                )
                ui.click_control("button", "Open SFTP")
                ui.wait(
                    "toolbar closes same endpoint",
                    lambda: not ui.find(None, "Edit path"),
                )

                def set_toolbar_visibility(label):
                    more = ui.control("button", "More actions")
                    rect = more.get_component_iface().get_extents(
                        ui.atspi.CoordType.WINDOW
                    )
                    ui.open_menu(rect.x + rect.width / 2, rect.y + rect.height / 2, label)
                    press(label)
                    ui.key("Escape")

                set_toolbar_visibility("Open SFTP")
                assert not ui.find("button", "Open SFTP")
                ui.click_control("button", "More actions")
                press("Open SFTP")
                ui.wait(
                    "physical SSH via collapsed toolbar",
                    lambda: ui.find(None, "only-on-remote"),
                )
                ui.click_control("button", "More actions")
                press("Open SFTP")
                ui.wait(
                    "collapsed toolbar closes same endpoint",
                    lambda: not ui.find(None, "Edit path"),
                )
                ui.click_control("button", "Disconnect")
                ui.click_control("button", "More actions")
                disabled = ui.control("menu item", "Available after connect")
                press("Available after connect")
                assert not ui.find(None, "Edit path")
                assert ui.find("menu item", "Available after connect"), disabled
                ui.click_control("button", "More actions")
                set_toolbar_visibility("Open SFTP")
                disabled = ui.control("button", "Available after connect")
                assert not disabled.get_state_set().contains(ui.atspi.StateType.ENABLED)
                items = menu(210, 232, "Open Browser")
                assert "Open SFTP" not in items, items
                press("Open Browser")
                ui.control("entry", "Web address")
                print(
                    "SSH inline and collapsed toolbar open and close real remote files; disconnect disables both, removes canvas SFTP and preserves Browser",
                    flush=True,
                )


if __name__ == "__main__":
    run_private(exercise, __doc__)
