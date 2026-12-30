"""Check the full copied Eternal Terminal window and its lifetime over a real ET service."""
import json
import os
from pathlib import Path
import runpy
import subprocess

from native_x11 import native_window, run_private


HERE = Path(__file__).resolve().parent
et = runpy.run_path(str(HERE / "et-x11.py"))


def exercise(binary, profile):
    os.environ["PATH"] = str(et["official_client"]().parent) + os.pathsep + os.environ["PATH"]
    with et["service"]() as (container, host, home, _):
        endpoint = et["Endpoint"](container, home)
        _, _, _, settings, prefs = et["seed"](profile, host, active="etcase")
        prefs["systemPrefs"]["closeToTray"] = False
        settings.write_text(json.dumps({"settings": prefs}))

        with native_window(binary) as ui:
            ui.wait("source ET PTY", endpoint.shell)
            et["connected"](ui)
            source = endpoint.report(ui, "peer-source")
            source_count = endpoint.counts()["primary"]
            primary = ui.window

            def windows():
                return subprocess.check_output(["xdotool", "search", "--all", "--onlyvisible",
                                                "--pid", str(ui.process.pid), "--name", ".*"],
                                               text=True).splitlines()

            tab = ui.control("page tab", host["label"])
            rect = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.open_menu(rect.x + rect.width / 2, rect.y + rect.height / 2, "Copy Tab to New Window")
            ui.click_control("menu item", "Copy Tab to New Window")
            peer = ui.wait("copied ET window", lambda: next((xid for xid in windows() if xid != primary), None))
            geometry = dict(line.split("=", 1) for line in ui.xdo(
                "getwindowgeometry", "--shell", peer).splitlines())
            assert (geometry["WIDTH"], geometry["HEIGHT"]) == ("1400", "900"), geometry
            ui.window = peer
            ui.xdo("windowfocus", "--sync", peer)
            ui.wait("another real ET connection", lambda: endpoint.counts()["primary"] > source_count)
            ui.wait("remote copy finished booting",
                    lambda: endpoint.shell() and endpoint.shell().split()[0] != source[0])

            def both_ready():
                controls = [node for node in ui.elements() if node.get_role_name() == "button"
                            and node.get_name() in ("Reconnect", "Disconnect")]
                return len(controls) == 4 and all(
                    node.get_state_set().contains(ui.atspi.StateType.ENABLED) for node in controls)

            ui.wait("source and copied terminal ready for input", both_ready)
            copy = endpoint.report(ui, "peer-copy")
            assert copy[0] != source[0] and copy[1] != source[1], (source, copy)

            ui.window = primary
            ui.xdo("windowfocus", "--sync", primary)
            ui.request_close()
            ui.wait("closed primary window", lambda: primary not in windows())
            ui.window = peer
            ui.xdo("windowfocus", "--sync", peer)
            assert endpoint.report(ui, "peer-after-primary-close") == copy
            ui.request_close()
            assert ui.process.wait(timeout=12) == 0
            print("Full ET copy used the selected service, kept its own PID and PTY after the primary closed, "
                  "and exited normally with the last window.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
