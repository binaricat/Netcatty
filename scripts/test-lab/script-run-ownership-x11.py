#!/usr/bin/env python3
"""Operate two live SSH shells and assert that script controls follow the focused session."""
import json
import os
from pathlib import Path
import runpy
import sys
import time

lab = Path(os.environ.get("NETCATTY_TEST_LAB", Path(__file__).resolve().parent))
sys.path.insert(0, str(lab))
from native_x11 import native_window, run_private

ssh = runpy.run_path(str(lab / "session-cwd-x11.py"))
observe = runpy.run_path(str(lab / "force-prompt-line-x11.py"))["observe"]


def exercise(binary, profile):
    split = os.environ.get("SCRIPT_LAYOUT", "tabs") == "split"
    with ssh["openssh"]() as (container, port, password):
        source = {"id": "source", "label": "Script lab", "hostname": "127.0.0.1",
                  "protocol": "ssh", "os": "linux", "username": "cwdtest", "tags": [],
                  "port": port, "password": password, "authMethod": "password"}
        peer = dict(source, id="peer", label="Script peer")
        snippet = {"id": "audit", "label": "Audit", "kind": "script", "language": "javascript",
                   "targets": [source["id"]], "command": """
await nct.screen.sendLine('printf ready > /tmp/audit-start');
await nct.sleep(10000);
await nct.screen.sendLine('printf done > /tmp/audit-end');
"""}
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [source, peer], "snippets": [snippet], "keys": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {"terminalSettings": {
            "verifyHostKeys": False, "copyOnSelect": True, "rightClickBehavior": "select-word"}}}))

        def remote_file(name):
            return ssh["docker"]("exec", container, "sh", "-c", f"cat /tmp/{name} 2>/dev/null || true")

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")

            def open_ssh(name):
                ssh["open_host"](ui, name)
                observe(ui, "OpenSSH prompt", lambda rows: rows and rows[-1].endswith(("$", "#")))

            def tty(x, name):
                ui.click(x, 300)
                ui.type_text("tty > /tmp/" + name)
                ui.key("Return")
                return ui.wait("live " + name, lambda: remote_file(name))

            def open_scripts():
                buttons = [n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                           for n in ui.elements() if n.get_name() == "Start session log"]
                log_button = min(buttons, key=lambda rect: rect.x)
                ui.click(log_button.x + 38, log_button.y + 12)

            if split:
                open_ssh("Script lab")
                first = tty(300, "source-tty")
                ui.key("ctrl+shift+d")
                def both_connected():
                    toolbars = [n for n in ui.elements() if n.get_name() == "Compose Bar"]
                    shells = ssh["docker"]("exec", container, "sh", "-c", "pgrep -u cwdtest -x sh | wc -l")
                    return len(toolbars) == 2 and int(shells) >= 2
                ui.wait("both split SSH shells", both_connected)
                second = tty(900, "peer-tty")
                ui.click(200, 300)
            else:
                open_ssh("Script peer")
                second = tty(450, "peer-tty")
                open_ssh("Script lab")
                first = tty(450, "source-tty")
            assert first != second, (first, second)

            open_scripts()
            ui.click_control("button", "Running")
            assert not ui.find("button", "Stop")
            ui.click_control("button", "Library")
            ui.click(1000, 152)
            ui.wait("first remote command", lambda: remote_file("audit-start") == "ready")
            ui.click_control("button", "Running")
            ui.control("button", "Stop")

            action = os.environ.get("SCRIPT_ACTION", "switch")
            if action in ("pause", "stop", "close"):
                if action == "close":
                    open_scripts()
                else:
                    ui.click_control("button", "Running")
                    ui.key("Tab")
                    if action == "stop":
                        ui.key("Tab")
                    label = "Stop" if action == "stop" else "Pause"

                    def focused(label):
                        control = ui.find("button", label)
                        return control and control.get_state_set().contains(ui.atspi.StateType.FOCUSED)

                    ui.wait("Tab focuses " + label, lambda: focused(label))
                    ui.key("Return" if action == "stop" else "space")
                    if action == "pause":
                        ui.control("button", "Resume")
                    time.sleep(10.5)
                    assert not remote_file("audit-end"), action
                    if action == "pause":
                        if not focused("Resume"):
                            ui.click_control("button", "Running")
                            ui.key("Tab")
                        ui.wait("Resume keyboard focus", lambda: focused("Resume"))
                        ui.key("space")
                    open_scripts()
                if action != "stop":
                    ui.wait("script completes after " + action, lambda: remote_file("audit-end") == "done")
                assert tty(250, "after-control") == first
                print("Script action", action, "SSH remained interactive", first, flush=True)
                return

            if split:
                ui.click(700, 300)
            else:
                open_scripts()
                ui.click_control("page tab", "Script peer")
                ui.control("frame", "Script peer")
                open_scripts()
                ui.click_control("button", "Running")
            ui.wait("no controls for the other shell", lambda: not ui.find("button", "Stop"))
            ui.click(945, 176)  # Where Stop was in the source session
            deadline = time.monotonic() + 13
            while remote_file("audit-end") != "done" and time.monotonic() < deadline:
                time.sleep(.2)
            assert remote_file("audit-end") == "done", "the other shell stopped the source script"
            print("Independent SSH script", "split" if split else "tabs", first, second, flush=True)


if __name__ == "__main__":
    run_private(exercise, "script-run-ownership-x11.py PATH_TO_BINARY")
