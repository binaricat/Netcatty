"""Exercise keyword colors and search navigation in a private X11 local terminal."""
import json
import re
import runpy
import subprocess
import shlex
from pathlib import Path

from native_x11 import native_window, run_private


def exercise(binary, profile):
    fixture = runpy.run_path(str(Path(__file__).with_name("workspace-chat-anchor-x11.py")))
    _, settings, _ = fixture["seed"](profile)
    rule = dict(id="probe", label="Probe", enabled=True, customized=True,
                patterns=["ZEBRA"], color="#ff00ff")
    settings.write_text(json.dumps({"settings": {"terminalSettings": {
        "keywordHighlightEnabled": True, "keywordHighlightRules": [rule]}}}))
    with native_window(binary) as ui:
        ui.control("frame", fixture["WORK"])
        ui.click(650, 420)
        source = profile / "lines"
        source.write_text("\033[2J\033[Hone ZEBRA\nZEB\nRA\ntwo zebra\n\033[38;2;0;255;255mthree ZEBRA\033[0m\n")
        # Keep the literal search term out of the echoed command and scrollback.
        ui.type_text(f"cat {shlex.quote(str(source))}")
        ui.key("Return")

        def visible(active):
            rgb = subprocess.check_output(["import", "-window", ui.window, "-crop", "500x280+0+0",
                                           "-depth", "8", "rgb:-"])
            def rows(*colors):
                return sorted({m.start() // (500 * 3) for color in colors
                               for m in re.finditer(re.escape(bytes.fromhex(color)), rgb)
                               if m.start() % 3 == 0})

            # Include the foreground colors after the default light selection tint.
            keyword, ansi = rows("ff00ff", "da61ff"), rows("00ffff", "4eedff")
            yellow, selected = rows("ffff00"), rows("daac73")
            if not keyword or not ansi:
                return False
            # The gap between the two words contains ZEB and RA on separate lines.
            first, last = keyword[0], ansi[0]
            step = (last - first) / 4
            if step < 10:
                return False
            centers = [first + step * i + step / 3 for i in (0, 3, 4)]
            if any(min(abs(y - c) for c in centers[:2]) > step / 2 for y in keyword):
                return False
            if not all(any(abs(y - c) < step / 3 for y in keyword) for c in centers[:2]):
                return False
            # Inactive matches have yellow outlines; the selected hit must move independently.
            inactive = [i for i, c in enumerate(centers) if any(abs(y - c) < step / 2 for y in yellow)]
            expected = [] if active is None else [i for i in range(3) if i != active]
            if inactive != expected or (active is None and selected):
                return False
            if active is not None and not any(abs(y - centers[active]) < step / 2 for y in selected):
                return False
            print(f"keyword={first}..{keyword[-1]} ANSI={last} active={active} inactive={inactive}", flush=True)
            return True

        ui.wait("two highlighted words and preserved ANSI", lambda: visible(None))
        ui.click_control("toggle button", "Search terminal")
        ui.xdo("mousemove", "--window", ui.window, 650, 420)
        ui.type_text("zebra")
        ui.wait("first search result", lambda: visible(0))
        for key, active in [("F3", 1), ("F3", 2), ("F3", 0), ("shift+F3", 2),
                            ("shift+F3", 1), ("Escape", None)]:
            ui.key(key)
            ui.wait(f"{key} selects {active}", lambda: visible(active))


if __name__ == "__main__":
    run_private(exercise, __doc__)
