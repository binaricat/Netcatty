"""Check physical file-manager paste into a local terminal or the offline Catty composer."""
import os
from pathlib import Path
import runpy
import shlex
import subprocess

from native_x11 import native_window, run_private


def offer_file(source):
    payload = (source.as_uri() + "\r\n").encode()
    subprocess.run(["xclip", "-selection", "clipboard", "-target", "text/uri-list", "-in"],
                   input=payload, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    assert subprocess.check_output(["xclip", "-selection", "clipboard", "-target", "text/uri-list", "-out"]) == payload


def exercise(binary, profile):
    fixture = runpy.run_path(str(Path(__file__).with_name("workspace-chat-anchor-x11.py")))
    fixture["seed"](profile)
    if os.environ.get("NETCATTY_FILE_PASTE") == "local-sidebar":
        import json
        home = profile / "home"
        home.mkdir()
        os.environ["HOME"] = str(home)
        folder = home / "clipboard destination"
        folder.mkdir()
        data = profile / "session-restore.json"
        state = json.loads(data.read_text())
        state["workspaces"][fixture["WORK"]]["panes"]["last-pane"]["localStartDir"] = str(home)
        data.write_text(json.dumps(state))
    source = profile / "clipboard document.txt"
    source.write_text("user selected file\n")
    mode = os.environ.get("NETCATTY_FILE_PASTE", "terminal")
    with native_window(binary) as ui:
        ui.control("frame", fixture["WORK"])
        if mode == "terminal":
            ui.click(650, 420)
            marker = profile / "shell-ready"
            ui.type_text("printf ready > " + shlex.quote(str(marker)))
            ui.key("Return")
            ui.wait("local PTY is ready", lambda: marker.exists())
            result = profile / "pasted-path"
            ui.type_text("printf '%s' ")
            offer_file(source)
            ui.open_menu(650, 420, "Paste")
            ui.click_control("menu item", "Paste")
            ui.type_text(" > " + shlex.quote(str(result)))
            ui.key("Return")
            ui.wait("shell executed pasted command", lambda: result.exists())
            assert result.read_text() == str(source), result.read_text()
            print("Local shell received one argument containing the exact path with a space.", flush=True)
        elif mode == "local-sidebar":
            from sftp_sidebar_clipboard import paste
            ui.click_control("button", "Open SFTP")
            ui.control("list item", folder.name)
            target = folder / source.name
            paste(ui, source, folder.name, lambda: target.read_bytes() if target.exists() else None)
            assert not (home / source.name).exists()
        elif mode == "catty":
            if not ui.find("button", "Session history"):
                ui.click_control("button", "AI Assistant")
            ui.control("button", "Session history")
            ui.click_control("entry", "")
            offer_file(source)
            initial_buttons = sum(n.get_role_name() == "button" for n in ui.elements())
            ui.key("ctrl+v")

            def chip():
                for node in ui.elements():
                    if node.get_role_name() == "label":
                        if node.get_name() == source.name:
                            return True
                        if node.get_text_iface() and ui.atspi.Text.get_text(node, 0, -1) == source.name:
                            return True
                return False
            try:
                ui.wait("offline composer attachment " + source.name, chip)
            except AssertionError:
                buttons = sum(n.get_role_name() == "button" for n in ui.elements())
                print(f"Composer buttons before/after paste: {initial_buttons}/{buttons}", flush=True)
                raise
            print("Offline Catty composer attached the selected file by name.", flush=True)
        else:
            raise ValueError(mode)


if __name__ == "__main__":
    run_private(exercise, __doc__)
