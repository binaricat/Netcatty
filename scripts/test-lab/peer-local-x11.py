import json
import os
from pathlib import Path
import runpy
import shlex

from native_x11 import native_window, run_private

lab = runpy.run_path(str(Path(__file__).with_name("local-reconnect-x11.py")))


def exercise(binary, profile):
    os.environ.pop("NETCATTY_TEST_FULL_SESSION_PEER", None)
    close_primary_first = os.environ.get("NETCATTY_TEST_CLOSE_PRIMARY_FIRST") == "1"
    (profile / "settings.json").write_text(json.dumps({"settings": {"systemPrefs": {
        "closeToTray": False, "restorePreviousSession": True,
    }}}))
    work = profile / "cwd"
    work.mkdir()
    other = profile / "other"
    other.mkdir()
    saved = {
        "id": "snapshot-host",
        "label": "Snapshot host",
        "hostname": "localhost",
        "username": "",
        "tags": [],
        "os": "linux",
        "protocol": "local",
        "localShell": "/bin/bash",
        "localShellArgs": ["--noprofile", "--norc"],
        "localStartDir": str(work),
    }
    (profile / "vault.json").write_text(
        json.dumps(
            {
                "schemaVersion": 1,
                "payload": {
                    "hosts": [
                        saved,
                        dict(
                            saved,
                            id="other-host",
                            label="Stored peer inventory",
                            localStartDir=str(other),
                        ),
                    ],
                    "keys": [],
                    "snippets": [],
                    "syncedAt": 0,
                },
            }
        )
    )
    with native_window(binary) as ui:
        lab["open_saved"](ui)

        def identity(file):
            path = profile / file
            lab["shell_input"](
                ui, "{ echo $$; tty; pwd -P; } > " + shlex.quote(str(path))
            )
            return ui.wait(
                "live local PTY " + file,
                lambda: (
                    path.read_text().splitlines()
                    if path.exists() and len(path.read_text().splitlines()) == 3
                    else None
                ),
            )

        moved_cwd = work / "source-working-directory"
        moved_cwd.mkdir()
        lab["shell_input"](ui, "cd " + shlex.quote(str(moved_cwd)))
        source = identity("source")
        assert source[2] == str(moved_cwd), source
        original_ttys = ui.pty_masters()
        restore = profile / "session-restore.json"

        def layout():
            snap = json.loads(restore.read_text())
            return (
                snap.get("activeTabId"),
                [row["tabId"] for row in snap["tabs"]],
                {
                    i: sorted(ws["panes"])
                    for i, ws in snap.get("workspaces", {}).items()
                },
            )

        baseline = layout()
        if os.environ.get("NETCATTY_TEST_PEER_MOVE") == "1":
            lab["tab_action"](ui, "Move Tab to New Window")
            main = lab["focus_popup"](ui)
            extent = ui.xdo("getwindowgeometry", "--shell", ui.window)
            assert "WIDTH=920" in extent and "HEIGHT=580" in extent, extent
            assert identity("moved") == source
            assert ui.pty_masters() == original_ttys
            ui.request_close()
            ui.wait("returned to the source window", lambda: ui.find_window() == main)
            ui.window = main
            ui.xdo("windowfocus", "--sync", main)
            assert identity("moved-back") == source
            print("Move and return preserved the real PID, PTY and working directory.", flush=True)
            return
        lab["tab_action"](ui, "Copy Tab to New Window")
        main = lab["focus_popup"](ui)
        ui.wait("new local PTY", lambda: len(ui.pty_masters()) == 2)
        peer = identity("peer")
        assert source[:2] != peer[:2] and source[0] != peer[0] and source[1] != peer[1]
        assert peer[2] == str(work), peer
        extent = ui.xdo("getwindowgeometry", "--shell", ui.window)
        assert "WIDTH=1400" in extent and "HEIGHT=900" in extent, extent
        assert layout() == baseline, (baseline, layout())
        ui.click(30, 20)
        ui.control("frame", "Vaults")
        ui.key("ctrl+j")
        search = ui.control(
            "entry", "Search hosts, open tabs, ssh user@host:port, or commands..."
        )
        ui.type_text("Stored peer inventory")
        ui.wait(
            "typed profile host in peer search",
            lambda: ui.atspi.Text.get_text(search, 0, -1) == "Stored peer inventory",
        )
        ui.key("Return")
        ui.wait(
            "peer connected to its second saved local host",
            lambda: len(ui.pty_masters()) == 3,
        )
        second = identity("other-pty")
        assert second[2] == str(other) and second[0] not in (peer[0], source[0])
        print("peer Vault opened another saved host", second, flush=True)
        print(
            "peer",
            peer,
            "source",
            source,
            "window",
            extent.replace("\n", " "),
            flush=True,
        )
        if close_primary_first:
            peer_window = ui.window
            ui.window = main
            ui.xdo("windowraise", main, "windowfocus", "--sync", main)
            ui.request_close()
            ui.wait("only the copied window remains", lambda: ui.find_window() == peer_window)
            ui.wait("primary PTY released", lambda: not Path("/proc", source[0]).exists())
            ui.window = peer_window
            ui.xdo("windowraise", peer_window, "windowfocus", "--sync", peer_window)
            assert identity("surviving-peer") == second
            assert Path("/proc", peer[0]).exists()
            assert layout() == baseline, (baseline, layout())
            ui.request_close()
            assert ui.process.wait(timeout=15) == 0
            assert not any(Path("/proc", row[0]).exists() for row in (source, peer, second))
            print("primary closed; both peer PTYs survived, then final window released them and exited", flush=True)
            return
        lab["close_popup"](ui, main, int(peer[0]), original_ttys)
        assert source == identity("survivor")
        assert layout() == baseline, (baseline, layout())
        print(
            "peer close released only its PTY, primary restore and input intact",
            flush=True,
        )


if __name__ == "__main__":
    run_private(exercise, "peer-local-x11.py PATH_TO_BINARY")
