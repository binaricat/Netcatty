"""Check local terminal and Catty priorities using real X11 file, text and image targets."""
from contextlib import contextmanager
import os
from pathlib import Path
import runpy
import shlex
import subprocess
import sys
import time

from native_x11 import native_window, run_private


@contextmanager
def selection(source, types):
    process = subprocess.Popen([sys.executable, str(Path(__file__).with_name("file-clipboard-owner.py")),
                                str(source), types], stdout=subprocess.PIPE, text=True)
    try:
        assert process.stdout.readline().strip() == "READY"
        yield
    finally:
        process.terminate()
        process.wait(timeout=5)


def exercise(binary, profile):
    chat = runpy.run_path(str(Path(__file__).with_name("workspace-chat-anchor-x11.py")))
    chat["seed"](profile)
    source = profile / "document one.txt"
    source.write_text("only attached file\n")
    with native_window(binary) as ui:
        ui.control("frame", chat["WORK"])
        ui.click(650, 420)
        for index, (formats, value, quote_text) in enumerate([
            ("files+text+image", str(source), False),
            ("files+text", str(source), False),
            ("image+text", "ordinary clipboard text", True),
        ]):
            result = profile / f"shell-{index}"
            ui.type_text("printf '%s' " + ('"' if quote_text else ''))
            with selection(source, formats):
                ui.open_menu(650, 420, "Paste")
                ui.click_control("menu item", "Paste")
                ui.type_text(('"' if quote_text else '') + " > " + shlex.quote(str(result)))
                ui.key("Return")
                ui.wait("local shell committed " + formats, result.exists)
                assert result.read_text() == value, (formats, result.read_text())
            print("PTY", formats, value, flush=True)
        ui.click_control("button", "AI Assistant")
        ui.control("button", "Session history")
        ui.click_control("entry", "")

        def names():
            labels = set()
            for node in ui.elements():
                if node.get_role_name() == "label":
                    text = node.get_name()
                    if not text and node.get_text_iface():
                        text = ui.atspi.Text.get_text(node, 0, -1)
                    if text:
                        labels.add(text)
            return labels

        before = names()
        with selection(source, "files+text+image"):
            ui.key("ctrl+v")
            ui.wait("Catty attached file-manager document", lambda: source.name in names())
            time.sleep(.3)
            added = names() - before
            assert not any(n.lower().endswith(".png") for n in added), added
            assert source.name in added
        print("Catty added the original file without its clipboard preview.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
