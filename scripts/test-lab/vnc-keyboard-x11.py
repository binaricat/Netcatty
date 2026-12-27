#!/usr/bin/env python3
"""Check Ctrl+J in a real TigerVNC connection with GPUI keyboard grab off/on/off.

Use the isolated netcatty-handoff-vnc Docker fixture (local image netcatty-gpui-vnc:cloud-debian,
TigerVNC on :1, RFB mapped to 127.0.0.1:15900) and export NETCATTY_VNC_TEST_PASSWORD.
Override NETCATTY_VNC_TEST_CONTAINER, NETCATTY_VNC_TEST_DISPLAY or NETCATTY_VNC_TEST_PORT
for another dedicated fixture with python3 and libX11. The check creates and destroys its
own receiver window on that display and runs the GPUI app on a separate Xvfb display.
Usage: python3 scripts/test-lab/vnc-keyboard-x11.py target/debug/netcatty-gpui
"""
import json
import os
from pathlib import Path
import subprocess
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    password = os.environ["NETCATTY_VNC_TEST_PASSWORD"]
    port = int(os.environ.get("NETCATTY_VNC_TEST_PORT", "15900"))
    container = os.environ.get("NETCATTY_VNC_TEST_CONTAINER", "netcatty-handoff-vnc")
    remote_display = os.environ.get("NETCATTY_VNC_TEST_DISPLAY", ":1")
    host = {"id": "fixture-grab", "label": "Grab fixture", "hostname": "127.0.0.1", "username": "",
            "tags": [], "protocol": "vnc", "port": port, "vncConfig": {"port": port, "viewOnly": False},
            "password": password, "authMethod": "password"}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0}}))
    program = Path(__file__).with_name("fixtures").joinpath("vnc-x11-key-receiver.py").read_text()
    events = profile / "receiver-events"
    with events.open("w") as output:
        receiver = subprocess.Popen(["docker", "exec", "-i", "-e", "DISPLAY=" + remote_display,
                                     container, "python3", "-u", "-c", program],
                                    stdin=subprocess.PIPE, stdout=output)
        try:
            with native_window(binary) as ui:
                ui.wait("remote receiver window", lambda: "READY" in events.read_text())
                ui.control("frame", "Vaults")
                ui.key("ctrl+j")
                ui.control("button", "New Workspace")
                ui.type_text("Grab fixture")
                ui.key("Return")
                ui.control("frame", "Grab fixture")

                def remote_ready():
                    if "j 0" in events.read_text().splitlines():
                        return True
                    ui.click(620, 410)
                    ui.key("j")
                    return False

                ui.wait("ordinary j received in the remote window", remote_ready)
                def ctrl_j(expect_remote):
                    start = len(events.read_text())
                    ui.click(620, 410)
                    ui.key("ctrl+j")
                    def delivered_to_remote():
                        return any(int(line.split()[1]) & 4 for line in events.read_text()[start:].splitlines()
                                   if line.startswith("j "))  # X11 ControlMask
                    if expect_remote:
                        ui.wait("Ctrl+j received in the remote window", delivered_to_remote)
                    else:
                        ui.control("button", "New Workspace")
                    time.sleep(.3)
                    ui.wait("process pending accessibility events", lambda: True)
                    assert delivered_to_remote() == expect_remote
                    assert bool(ui.find("button", "New Workspace")) != expect_remote
                    if not expect_remote:
                        ui.key("Escape")
                    print("Ctrl+J reached " + ("the remote X window" if expect_remote else "the local Quick Switcher"),
                          flush=True)

                ctrl_j(False)
                # Grab is the first button after the identity divider in the 1280px English toolbar.
                ui.click(230, 52)
                ctrl_j(True)
                ui.click(230, 52)
                ctrl_j(False)
        finally:
            receiver.stdin.close()
            receiver.wait(timeout=8)


if __name__ == "__main__":
    run_private(exercise, __doc__)
