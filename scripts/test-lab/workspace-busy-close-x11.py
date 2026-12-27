"""Check that closing a busy workspace pane needs confirmation in the Linux GPUI window."""
import json
import subprocess
from pathlib import Path
from shlex import quote

from native_x11 import native_window, run_private


def close_busy_pane(binary, profile, *, use_pointer):
    workspace_id = "ws-jobs"
    tab = {"tabId": workspace_id, "title": "Jobs", "protocol": "local",
           "localShell": "/bin/sh", "localStartDir": str(profile)}
    ids = ["idle", "job"]
    layout = {"explicitWorkspace": True, "customName": "Jobs", "focusedSessionId": "job",
              "viewMode": "split", "panes": {sid: {**tab, "tabId": sid, "title": sid} for sid in ids},
              "root": {"type": "split", "id": "root", "direction": "horizontal", "sizes": [.5, .5],
                       "children": [{"type": "pane", "id": "leaf-" + sid, "sessionId": sid} for sid in ids]}}
    restore = profile / "session-restore.json"
    restore.write_text(json.dumps({"tabs": [tab], "activeTabId": workspace_id,
                                   "savedAtMs": 0, "workspaces": {workspace_id: layout}}))

    def panes():
        return set(json.loads(restore.read_text())["workspaces"][workspace_id]["panes"])

    shell_pid = profile / "shell-pid"

    def foreground_sleep():
        if not shell_pid.exists() or not (pid := shell_pid.read_text().strip()):
            return None
        processes = subprocess.run(["ps", "-o", "pid=,comm=", "--ppid", pid],
                                   capture_output=True, text=True, check=False)
        return next((int(line.split()[0]) for line in processes.stdout.splitlines()
                     if line.split()[-1] == "sleep"), None)

    with native_window(binary) as ui:
        ui.control("frame", "Jobs")
        ui.wait("two restored shells", lambda: len(ui.pty_masters()) == 2)
        ui.click(975, 450)
        ui.type_text("echo $$ > " + quote(str(shell_pid)) + "; sleep 125")
        ui.key("Return")
        title = "Confirm close"
        def confirm_shown():
            ui.key("ctrl+shift+w")
            prompt = ui.control("alert", title)
            bounds = prompt.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            assert bounds.width > 0 and bounds.height > 0
            ui.control("button", "Cancel")
            ui.control("button", "Close")
            return (bounds.width, bounds.height)

        for attempt, cancel in enumerate(["Escape", "Return", "Tab", None]):
            child = ui.wait("foreground sleep before Cancel", foreground_sleep)
            confirm_shown()
            if cancel is None:
                ui.click_control("button", "Cancel")
            elif cancel == "Tab":
                ui.key("Tab")
                ui.key("shift+Tab")
                ui.key("Return")
            else:
                ui.key(cancel)
            ui.wait("Cancel dismissed the prompt", lambda: ui.find("alert", title) is None)
            assert panes() == set(ids) and len(ui.pty_masters()) == 2
            ui.key("ctrl+c")
            ui.wait("Cancel returned focus to the original shell", lambda: not Path("/proc", str(child)).exists())
            ui.type_text("sleep " + str(220 + attempt))
            ui.key("Return")
        ui.wait("foreground sleep before Close", foreground_sleep)
        dialog_size = confirm_shown()
        if use_pointer:
            ui.click_control("button", "Close")
        else:
            ui.key("Tab")
            ui.key("Return")
        ui.wait("Close terminated only the busy pane", lambda: panes() == {"idle"} and len(ui.pty_masters()) == 1)
        marker = profile / "survivor"
        ui.click(680, 450)
        ui.type_text("tty > " + quote(str(marker)))
        ui.key("Return")
        ui.wait("surviving shell still accepts input", lambda: marker.exists() and marker.read_text().startswith("/dev/pts/"))
        print("GPUI dialog", dialog_size, "confirmed with", "mouse" if use_pointer else "keyboard", "and verified the surviving PTY.")


def exercise(binary, profile):
    for pointer in (False, True):
        close_busy_pane(binary, profile, use_pointer=pointer)
        (profile / "shell-pid").unlink()
        (profile / "survivor").unlink()


if __name__ == "__main__":
    run_private(exercise, __doc__)
