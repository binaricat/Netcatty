"""Check when SFTP follow enables local PTY cwd probes with restore cwd disabled.

Usage: python3 scripts/test-lab/local-cwd-follow-x11.py target/debug/netcatty-gpui
Requires the Linux X11 and accessibility dependencies used by session-cwd-x11.py.
"""
import json
from pathlib import Path
from shlex import quote
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    first, moved, observed = profile / "first", profile / "moved with spaces", profile / "observed"
    first.mkdir()
    moved.mkdir()
    observed.mkdir()
    restore = profile / "session-restore.json"
    marker = profile / "actual-cwd"

    def persisted():
        if not restore.exists():
            return None
        live = json.loads(restore.read_text()).get("workspaces", {})
        return next((p.get("lastCwd") for ws in live.values() for p in ws["panes"].values()), None)

    for name, panel, global_follow, host_follow, expected in [
        ("hidden", False, True, None, False),
        ("visible disabled", True, False, None, False),
        ("host disables", True, True, False, False),
        ("host enables", True, False, True, True),
        ("inherits global", True, True, None, True),
    ]:
        restore.unlink(missing_ok=True)
        marker.unlink(missing_ok=True)
        settings = {"settings": {"sftpFollowTerminalCwd": global_follow, "systemPrefs": {"restoreTerminalCwd": False}}}
        host = {"id": "cwd", "protocol": "local", "label": "Follow cwd fixture", "hostname": "localhost",
                "username": "", "os": "linux", "tags": [], "localShell": "/bin/bash",
                "localShellArgs": ["--noprofile", "--norc"], "localStartDir": str(first)}
        if host_follow is not None:
            host["sftpFollowTerminalCwd"] = host_follow
        (profile / "settings.json").write_text(json.dumps(settings))
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"])
            ui.wait("filtered saved host", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            ui.key("Return")
            ui.control("frame", host["label"])
            ui.wait("initial shell directory persisted", lambda: persisted() == str(first))
            if panel:
                compose = ui.control("toggle button", "Compose Bar").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                search = ui.control("toggle button", "Search terminal").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                # Default local toolbar order: SFTP, Browser, Compose, Search.
                ui.click(compose.x + compose.width / 2 - 2 * (search.x - compose.x), compose.y + compose.height / 2)
                ui.wait("SFTP sidebar opened", lambda: ui.control("toggle button", "Compose Bar")
                        .get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).x < compose.x - 100)
            ui.click(400, 410)
            # Establish a distinct live renderer observation; initial process cwd alone
            # is not a live OSC 7 report when the probe settings are disabled.
            ui.type_text(r"printf '\033]7;file://localhost%s\007' " + quote(str(observed)))
            ui.key("Return")
            ui.wait("live OSC 7 observation persisted", lambda: persisted() == str(observed))
            ui.type_text("cd " + quote(str(moved)) + " && pwd -P > " + quote(str(marker)))
            ui.key("Return")
            ui.wait("actual local shell changed directory", lambda: marker.is_file() and marker.read_text().strip() == str(moved))
            if expected:
                ui.wait("visible follow requested the updated cwd", lambda: persisted() == str(moved))
            else:
                ui.wait("old live cwd was invalidated", lambda: persisted() is None)
                # A disabled probe cannot introduce the new process path after debounce.
                time.sleep(.65)
                assert persisted() is None, (name, persisted())
            if expected:
                # OSC 7 describes the frontend's active shell and takes precedence over /proc.
                # Report a different directory to distinguish it from a late backend probe.
                osc = r"printf '\033]7;file://localhost%s\007' " + quote(str(first))
                ui.type_text(osc)
                ui.key("Return")
                ui.wait("explicit OSC 7 replaced the backend directory", lambda: persisted() == str(first))
                time.sleep(.65)
                assert persisted() == str(first), "a delayed process lookup overwrote OSC 7"
                ui.type_text("true")
                ui.key("Return")
                ui.wait("next command probed normally", lambda: persisted() == str(moved))
            print(name, "actual", marker.read_text().strip(), "persisted", persisted(), flush=True)
            if name == "host enables":
                gate = profile / "finish-in-background"
                ui.type_text("while [ ! -f " + quote(str(gate)) + " ]; do sleep .05; done; cd "
                             + quote(str(first)) + " && pwd -P > " + quote(str(marker)))
                ui.key("Return")
                ui.click(16, 22)
                ui.control("frame", "Vaults")
                gate.touch()
                ui.wait("background shell completed cd", lambda: marker.read_text().strip() == str(first))
                ui.wait("source tab still owns its SFTP follow setting", lambda: persisted() == str(first))
                print("Background command saved its directory using the originating tab's SFTP panel.", flush=True)


    # A restored snapshot that was never reported live survives ordinary commands
    # while both probes are disabled.
    settings["settings"]["sftpFollowTerminalCwd"] = False
    (profile / "settings.json").write_text(json.dumps(settings))
    restore.write_text(json.dumps({"savedAtMs": 0, "activeTabId": "remembered", "tabs": [{
        "tabId":"remembered", "title":host["label"], "protocol":"local", "hostId":"cwd",
        "localShell":"/bin/bash", "localShellArgs":["--noprofile", "--norc"],
        "localStartDir":str(first), "lastCwd":str(observed)}]}))
    marker.unlink(missing_ok=True)
    with native_window(binary) as ui:
        ui.control("frame", host["label"])
        ui.wait("restored shell started", lambda: len(ui.pty_masters()) == 1)
        ui.click(400, 410)
        ui.type_text("cd " + quote(str(moved)) + " && pwd -P > " + quote(str(marker)))
        ui.key("Return")
        ui.wait("restored shell changed directory", lambda: marker.is_file() and marker.read_text().strip() == str(moved))
        time.sleep(.7)
        state = json.loads(restore.read_text())
        recorded = persisted() if state.get("workspaces") else state["tabs"][0].get("lastCwd")
        assert recorded == str(observed), recorded
        print("Restored-only directory retained", recorded, flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
