"""Check live terminal popup file-tool routing for copied and moved SSH terminals."""

from contextlib import contextmanager
from pathlib import Path
import runpy, json, os, subprocess, time, tempfile
from native_x11 import run_private, native_window

root = Path(__file__).resolve().parent
fixtures = runpy.run_path(str(root / "terminal-tools-service.py"))


@contextmanager
def window_manager(ui):
    process = subprocess.Popen(
        ["xfwm4", "--replace", "--compositor=off"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        ui.wait(
            "private X11 window manager",
            lambda: "window id #" in subprocess.check_output(
                ["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"], text=True
            ),
        )
        yield
    finally:
        process.terminate()
        process.wait(timeout=5)


def exercise(binary, p):
    with (
        fixtures["endpoints"](p) as spec,
        tempfile.TemporaryDirectory(
            prefix="netcatty-peer-home-", dir=Path.home()
        ) as marker,
    ):
        workspace = os.environ.get("NETCATTY_TOOLS_HOME_WORKSPACE") == "1"
        local = spec["hosts"][2]
        local_peer = {
            "tabId": "local-tab",
            "title": local["label"],
            "hostId": local["id"],
            "protocol": "local",
            "address": "localhost",
            "localShell": "/bin/bash",
            "localStartDir": str(p),
        }
        host = spec["hosts"][0]
        (p / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {
                        "hosts": [host, local] if workspace else [host],
                        "keys": [],
                        "snippets": [],
                        "syncedAt": 0,
                    },
                }
            )
        )
        (p / "settings.json").write_text(
            json.dumps(
                {
                    "settings": {
                        "fileAssociations": [{"extension": "txt", "opener": "builtin-editor"}],
                        "terminalSettings": {
                            "sshAutoReconnectEnabled": True,
                            "verifyHostKeys": False,
                            "rightClickBehavior": "context-menu",
                        },
                        "systemPrefs": {"restorePreviousSession": True},
                    }
                }
            )
        )
        arc = p / "session-restore.json"
        arc.write_text(
            json.dumps(
                {
                    "activeTabId": "one",
                    "savedAtMs": 0,
                    "tabs": [
                        {
                            "tabId": "one",
                            "title": host["label"],
                            "hostId": host["id"],
                            "protocol": "ssh",
                            "address": "nctclone@127.0.0.1",
                            "selectedPort": host["port"],
                        },
                        *([local_peer] if workspace else []),
                    ],
                }
            )
        )
        docker = fixtures["fixture"]["docker"]
        remote_folder = "/home/nctclone/forwarded-browser-files"
        docker("exec", "-u", "nctclone", spec["container"], "mkdir", remote_folder)
        docker("exec", "-u", "nctclone", spec["container"], "touch", remote_folder + "/forwarded-files-proof")

        def log():
            return docker("exec", spec["container"], "cat", "/tmp/remote-copy-sshd.log")

        with native_window(binary) as ui, window_manager(ui):
            main = ui.window

            def focus(w):
                ui.window = w
                ui.xdo("windowactivate", "--sync", w)

            def owners(label, home):
                result = []
                for n in ui.elements():
                    if n.get_name() != label:
                        continue
                    while n is not None and n.get_role_name() != "frame":
                        n = n.get_parent()
                    assert n is not None
                    result.append("home" if n == home else "peer")
                return result

            def prove(target):
                ui.click(260, 255)
                ui.type_text("echo " + target + " >/tmp/native-" + target)
                ui.key("Return")
                ui.wait(
                    "live SSH " + target,
                    lambda: (
                        docker(
                            "exec",
                            spec["container"],
                            "sh",
                            "-c",
                            "cat /tmp/native-" + target + " 2>/dev/null || true",
                        ).strip()
                        == target
                    ),
                )

            def cmd(x, y, action):
                ui.open_menu(x, y, action)
                ui.click_control("menu item", action)

            def forwarded_browser(popup):
                focus(popup)
                cmd(160, 250, "Open Browser")
                ui.wait("Browser belongs to main frame", lambda: owners("Web address", home) == ["home"])
                ui.wait("window manager focused Browser's frame", lambda: ui.xdo("getactivewindow") == main)
                ui.window = main

            ui.wait("source SSH handshake", lambda: "Starting session: shell" in log())
            for kind in ["Copy", "Move"]:
                focus(main)
                home = ui.wait(
                    "sole home frame",
                    lambda: next(
                        (n for n in ui.elements() if n.get_role_name() == "frame"), None
                    ),
                )
                if kind == "Move" and workspace:
                    ui.click_control("page tab", local["label"])
                    ui.click(250, 350)
                    ui.type_text("echo home > " + str(p / "home-before"))
                    ui.key("Return")
                    ui.wait(
                        "working home terminal before Move",
                        lambda: (p / "home-before").is_file(),
                    )
                    ui.click_control("button", "Open SFTP")
                    ui.wait(
                        "home SFTP shows local marker",
                        lambda: owners(Path(marker).name, home) == ["home"],
                    )
                tab = (
                    ui.control("page tab", host["label"])
                    .get_component_iface()
                    .get_extents(ui.atspi.CoordType.WINDOW)
                )
                cmd(
                    tab.x + tab.width / 2,
                    tab.y + tab.height / 2,
                    kind + " Tab to New Window",
                )
                popup = ui.wait(
                    "secondary X11 window",
                    lambda: next(
                        (
                            x
                            for x in ui.xdo(
                                "search",
                                "--all",
                                "--onlyvisible",
                                "--pid",
                                ui.process.pid,
                                "--name",
                                ".*",
                            ).split()
                            if x != main
                        ),
                        None,
                    ),
                )
                ui.xdo("windowmove", popup, 70, 85)
                focus(popup)
                print(
                    kind,
                    "X11",
                    [
                        (
                            w,
                            ui.xdo("getwindowname", w),
                            ui.xdo("getwindowgeometry", "--shell", w).splitlines()[1:5],
                        )
                        for w in (main, popup)
                    ],
                    flush=True,
                )
                ui.wait(
                    "live copy and source",
                    lambda: log().count("Starting session: shell") >= 2,
                )
                prove("before" + kind)
                before = log().count("subsystem 'sftp'")
                cmd(160, 250, "Open SFTP")
                if kind == "Copy":
                    ui.wait(
                        "remote file belongs to peer frame",
                        lambda: owners("only-on-remote", home) == ["peer"],
                    )
                    assert log().count("subsystem 'sftp'") == before + 1
                else:
                    time.sleep(0.45)
                    assert (
                        owners("Edit path", home) == (["home"] if workspace else [])
                        and log().count("subsystem 'sftp'") == before
                    )
                print(
                    kind,
                    "file owners",
                    owners("Edit path", home),
                    "SSH subsystems",
                    before,
                    log().count("subsystem 'sftp'"),
                    flush=True,
                )
                cmd(160, 250, "Open Browser")
                if kind == "Copy":
                    ui.wait(
                        "copy owns its Browser",
                        lambda: owners("Web address", home) == ["peer"],
                    )
                elif os.environ.get("NETCATTY_AUDIT_BASELINE") == "1":
                    time.sleep(0.4)
                    assert owners("Web address", home) == []
                else:
                    ui.wait(
                        "originating home window owns moved Browser",
                        lambda: owners("Web address", home) == ["home"],
                    )
                    ui.wait(
                        "home window activated",
                        lambda: ui.xdo("getactivewindow") == main,
                    )
                    assert not ui.find("page tab", host["label"]), (
                        "moving Browser made the compact terminal tab visible in the home window"
                    )
                    ui.window = main
                    ui.click(230, 380)
                    if workspace:
                        ui.type_text(
                            "echo home > "
                            + str(p / "home-during")
                            + "; echo detached >/tmp/main-must-not-write"
                        )
                    else:
                        ui.type_text("echo detached > /tmp/main-must-not-write")
                    ui.key("Return")
                    if workspace:
                        ui.wait(
                            "main terminal still receives its own input while Browser is borrowed",
                            lambda: (p / "home-during").is_file(),
                        )
                        assert json.loads(arc.read_text())["activeTabId"] == "local-tab"
                        assert owners("Edit path", home) == [], (
                            "temporary Browser appeared beside a second side panel"
                        )
                    assert (
                        docker(
                            "exec",
                            spec["container"],
                            "sh",
                            "-c",
                            "test ! -e /tmp/main-must-not-write && echo isolated",
                        ).strip()
                        == "isolated"
                    )
                print(kind, "Browser owners", owners("Web address", home), flush=True)
                if (
                    workspace
                    and kind == "Move"
                    and os.environ.get("NETCATTY_AUDIT_BASELINE") != "1"
                ):
                    ui.click_control("button", "Close panel")
                    ui.wait(
                        "closing borrowed Browser restores the same local SFTP",
                        lambda: owners(Path(marker).name, home) == ["home"],
                    )
                    forwarded_browser(popup)
                    if os.environ.get("NETCATTY_TOOLS_FORWARDED_SAVE") == "1":
                        from terminal_peer_remote_save import verify_save
                        ui.click_control("button", "Notes")
                        ui.control("button", "New Note")
                        before = log().count("subsystem 'sftp'")
                        ui.click_control("button", "SFTP")
                        ui.wait("forwarded remote file list", lambda: owners("only-on-remote", home) == ["home"])
                        assert log().count("subsystem 'sftp'") == before + 1
                        verify_save(ui, spec["container"], docker)
                        focus(popup)
                        prove("afterMovedSave")
                        return
                    ui.click_control("button", "Notes")
                    ui.wait("side toolbar opens Notes", lambda: not owners("Web address", home) and ui.find("button", "New Note"))
                    from notes_first_save import save_in_sidebar
                    save_in_sidebar(ui, p / "vault.json", "note from the forwarded sidebar")
                    ui.click_control("button", "Back")
                    before = log().count("subsystem 'sftp'")
                    ui.click_control("button", "SFTP")
                    ui.wait("popup's remote listing in forwarded panel", lambda: owners("only-on-remote", home) == ["home"])
                    assert not owners(Path(marker).name, home)
                    assert log().count("subsystem 'sftp'") == before + 1
                    ui.click_control("button", "Edit path")
                    ui.control("entry", "/path/to/directory")
                    ui.type_text(remote_folder)
                    ui.key("ctrl+f")
                    ui.control("entry", "Filter by filename...")
                    ui.wait("typed path reopened the SSH directory", lambda: owners("forwarded-files-proof", home) == ["home"])
                    ui.click_control("button", "Browser")
                    ui.wait("Browser restored on the same forwarded connection", lambda: owners("Web address", home) == ["home"])
                    print("SFTP from forwarded Browser listed the remote host and submitted a real SSH directory", flush=True)
                    cmd(252, 345, "Run Script / Snippet")
                    ui.wait(
                        "main terminal's scripts action replaces temporary Browser",
                        lambda: not owners("Web address", home)
                        and ui.find("button", "Running"),
                    )
                    ui.click_control("button", "SFTP")
                    ui.wait("main file panel restored", lambda: owners(Path(marker).name, home) == ["home"])
                    print("Forwarded Notes kept its SSH file source, and main terminal Scripts returned to the local sidebar", flush=True)
                    forwarded_browser(popup)
                focus(popup)
                prove("after" + kind)
                ui.request_close()
                focus(main)
                ui.wait(
                    "secondary closed",
                    lambda: subprocess.run(
                        ["xwininfo", "-id", str(popup)],
                        capture_output=True,
                    ).returncode != 0,
                )
                if workspace and kind == "Move":
                    ui.wait(
                        "closing popup restores home SFTP without opening moved tab",
                        lambda: owners(Path(marker).name, home) == ["home"],
                    )
                    assert json.loads(arc.read_text())["activeTabId"] == "local-tab"
                    print(
                        "Home work surface, prior SFTP, input and window ownership preserved",
                        flush=True,
                    )


if __name__ == "__main__":
    run_private(exercise, __doc__)
