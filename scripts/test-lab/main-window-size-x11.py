"""Measure native startup geometry without a WM, resize or move. Run in private Xvfb only."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def measure(binary, name, expected, minimum, saved=None):
    root = Path(os.environ["XDG_DATA_HOME"]) / name
    profile = root / "netcatty-gpui"
    profile.mkdir(parents=True, mode=0o700)
    state = profile / "window-state.json"
    if saved:
        state.write_text(json.dumps(dict(zip(("x", "y", "width", "height"), saved))))
        original = state.read_bytes()
    env = dict(os.environ, XDG_DATA_HOME=str(root), NETCATTY_UI_TEST_PROFILE=str(profile))
    app = subprocess.Popen([binary], env=env)
    try:
        window = subprocess.check_output(["xdotool", "search", "--sync", "--all", "--onlyvisible",
                                          "--pid", str(app.pid), "--name", ".*"], text=True, timeout=20).strip()
        time.sleep(.6)
        geometry = subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", window], text=True)
        fields = dict(line.split("=") for line in geometry.splitlines())
        actual = tuple(int(fields[k]) for k in ("X", "Y", "WIDTH", "HEIGHT"))
        hints = subprocess.check_output(["xprop", "-id", window, "WM_NORMAL_HINTS"], text=True)
        print(name, actual, hints.strip(), flush=True)
        assert actual == expected, (actual, expected)
        assert "minimum size: %d by %d" % minimum in hints, hints
        if saved:
            assert state.read_bytes() == original
    finally:
        app.terminate()
        app.wait(timeout=10)


if __name__ == "__main__":
    binary = sys.argv[1]
    screen = subprocess.check_output(["xdotool", "getdisplaygeometry"], text=True).strip()
    if screen == "1920 1080":
        measure(binary, "default", (260, 90, 1400, 900), (944, 524))
        normal = (73, 119, 1075, 631)
        measure(binary, "saved", normal, (944, 524), normal)
    elif screen == "1600 900":
        subprocess.run(["xprop", "-root", "-f", "_NET_WORKAREA", "32c", "-set", "_NET_WORKAREA",
                        "0, 0, 1600, 852"], check=True)
        measure(binary, "taskbar", (100, 0, 1400, 852), (784, 410))
    elif screen == "1024 768":
        measure(binary, "small", (0, 0, 1024, 768), (496, 368))
        subprocess.run(["xprop", "-root", "-f", "_NET_WORKAREA", "32c", "-set", "_NET_WORKAREA",
                        "12, 27, 1000, 710"], check=True)
        measure(binary, "panel", (12, 27, 1000, 710), (484, 339))
        measure(binary, "offscreen", (12, 398, 1000, 339), (484, 339), (-400, 570, 1400, 300))
    else:
        sys.exit("Use private Xvfb -noreset at 1920x1080, 1600x900 or 1024x768")
