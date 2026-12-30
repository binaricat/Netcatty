"""Open, edit and save local files in the built-in editor: loading, size limit, language and dedup."""
import fcntl
import json
import os
from pathlib import Path
import signal
import subprocess
import time

from native_x11 import native_window, run_private

LIMIT = 10 * 1024 * 1024


def exercise(binary, profile):
    home = profile / "home"
    home.mkdir()
    os.environ["HOME"] = str(home)
    lab = home / "lab"
    (lab / "nginx" / "conf.d").mkdir(parents=True)
    (lab / "other").mkdir()
    picker_owner = os.environ.get("NETCATTY_EDITOR_PICKER_OWNER") == "1"
    note = lab / ("note.xyz" if picker_owner else "note.txt")
    note.write_text("alpha\n")
    invalid = lab / "invalid.txt"
    invalid.write_bytes(b"KEEP\xff\r\n")
    gone = lab / "gone.txt"
    gone.write_bytes(b"KEEP")
    nginx_conf = lab / "nginx" / "conf.d" / "site.conf"
    nginx_conf.write_text("server {\n  listen 80;\n}\n")
    other_conf = lab / "other" / "site.conf"
    other_conf.write_bytes(b"[section]\r\nkey=value\r\n")
    big = lab / "big.txt"
    big.write_bytes(b"x" * (LIMIT + 1))

    (profile / "session-restore.json").write_text(json.dumps({
        "tabs": [{"tabId": "editor-proof", "title": "Editor proof", "protocol": "local",
                  "address": "localhost", "localShell": "/bin/bash",
                  "localShellArgs": ["--noprofile", "--norc"], "localStartDir": str(home)}],
        "activeTabId": "editor-proof", "workspaces": {}, "savedAtMs": 0,
    }))
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [], "keys": [], "snippets": [], "syncedAt": 0}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "hotkeyScheme": "pc",
        "sftpDefaultViewMode": "list",
        "fileAssociations": [{"extension": "txt", "opener": "builtin-editor"},
                             {"extension": "conf", "opener": "builtin-editor"}],
        "terminalSettings": {"verifyHostKeys": False}}}))

    for key in ("HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "NETCATTY_UI_TEST_PROFILE"):
        path = Path(os.environ[key])
        assert path.is_absolute() and path.resolve().is_relative_to(profile.parent.resolve()), path
        print(key, path, flush=True)
    with native_window(binary) as ui:
        def text(node):
            try:
                return ui.atspi.Text.get_text(node, 0, -1) if node.get_text_iface() else None
            except Exception:
                return None

        def bounds(node):
            return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

        def visible(node):
            try:
                rect = bounds(node)
            except Exception:
                return False
            return rect.width > 0 and rect.height > 0

        evidence = Path(os.environ.get("NETCATTY_QIS62_EVIDENCE", str(profile / "evidence")))
        evidence.mkdir(parents=True, exist_ok=True)

        def capture(name):
            shot = evidence / f"{name}.png"
            subprocess.run(["import", "-window", ui.window, str(shot)], check=True)
            return shot

        def unique_colors(name, rect):
            """Count distinct colours inside a window rectangle of a real screenshot."""
            shot = capture(name)
            geometry = f"{int(rect.width)}x{int(rect.height)}+{int(rect.x)}+{int(rect.y)}"
            out = subprocess.check_output(["convert", str(shot), "-crop", geometry, "+repage",
                                           "-format", "%k", "info:"], text=True)
            return int(out.strip())

        def documents():
            found = []
            for node in ui.elements():
                try:
                    if node.get_role_name() == "entry" and node.get_text_iface() and visible(node):
                        found.append(node)
                except Exception:
                    continue
            return found

        def document(value):
            return ui.wait(f"editor document {value!r}", lambda: next(
                (node for node in documents() if text(node) == value), None))

        def focused(value):
            return any(text(n) == value and n.get_state_set().contains(ui.atspi.StateType.FOCUSED)
                       for n in documents())

        BUTTON_ROLES = ("button", "push button", "toggle button")

        def node_named(name, roles=None):
            for node in ui.elements():
                try:
                    if not visible(node) or (roles and node.get_role_name() not in roles):
                        continue
                    if node.get_name() == name or text(node) == name:
                        return node
                except Exception:
                    continue
            return None

        def click_named(name, roles=BUTTON_ROLES):
            node = ui.wait(f"{roles} {name}", lambda: node_named(name, roles))
            rect = bounds(node)
            ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)

        def row(name):
            return ui.wait(f"list item {name}", lambda: node_named(name, ("list item",)))

        def open_row(name, move_to=None):
            rect = bounds(row(name))
            ui.open_menu(rect.x + rect.width // 2, rect.y + rect.height // 2, "Open")
            if move_to:
                (lab / name).rename(move_to)
            ui.click_control("menu item", "Open")

        def enter(name):
            """Open a directory row in the terminal file sidebar."""
            rect = bounds(row(name))
            ui.xdo("mousemove", "--window", ui.window, rect.x + 28, rect.y + rect.height // 2,
                   "click", "--repeat", 2, 1)
            ui.wait(f"entered {name}", lambda: node_named(name, ("list item",)) is None)

        def up(expect):
            """Leave the current directory and wait for the row we came from."""
            # Two successive '..' rows occupy the same spot. Avoid a quadruple click.
            time.sleep(.55)
            rect = bounds(row(".."))
            ui.xdo("mousemove", "--window", ui.window, rect.x + 28, rect.y + rect.height // 2,
                   "click", "--repeat", 2, 1)
            ui.wait(f"parent listing with {expect}", lambda: node_named(expect, ("list item",)) is not None)

        def show_files():
            """Return to the terminal tab so the file sidebar is visible again."""
            click_named("Editor proof", ("page tab",))
            ui.wait("file sidebar visible", lambda: node_named("..", ("list item",)) is not None)

        def focus_document(value):
            rect = bounds(document(value))
            ui.click(rect.x + min(40, rect.width // 2), rect.y + min(12, rect.height // 2))
            ui.wait("editor keeps focus", lambda: focused(value))

        def replace_document(before, after):
            focus_document(before)
            ui.key("ctrl+a")
            ui.type_text(after)
            document(after)

        def page_tabs(name):
            found = []
            for node in ui.elements():
                try:
                    if node.get_role_name() == "page tab" and (node.get_name() or "").startswith(name):
                        found.append(node)
                except Exception:
                    continue
            return found

        def close_modal():
            click_named("Close")
            ui.wait("editor modal closed", lambda: node_named("Maximize", BUTTON_ROLES) is None)

        def toggle_language():
            save = bounds(node_named("Save", BUTTON_ROLES))
            ui.click(save.x - 60, save.y + 12)

        def language_ink(name):
            # The language text has no AT-SPI node. Compare the glyphs left of Save
            # with the automatically detected Nginx label in the same window.
            save = bounds(ui.wait("save button", lambda: node_named("Save", BUTTON_ROLES)))
            return subprocess.check_output(["convert", str(capture(name)), "-crop",
                                            f"65x18+{save.x - 115}+{save.y + 3}", "+repage",
                                            "-trim", "+repage", "-depth", "8", "rgb:-"])

        ui.wait("local login shell", ui.pty_masters)
        click_named("Open SFTP")
        row("lab")
        enter("lab")
        row(note.name)

        if picker_owner:
            # Run under a private X11 WM and GTK portal. A WM can restore focus
            # even for an unparented picker, so check the relationship separately.
            open_row(note.name)
            time.sleep(.7)
            ui.click(473, 478)  # Clear Remember choice at 1280×800.
            ui.click(590, 410)  # Choose Application.
            picker = subprocess.check_output([
                "timeout", "10", "xdotool", "search", "--sync", "--onlyvisible",
                "--name", "^Select Application$",
            ], text=True).strip()
            ui.wait("picker focus", lambda: ui.xdo("getwindowfocus") == picker)
            parent = subprocess.check_output(["xprop", "-id", picker, "WM_TRANSIENT_FOR"], text=True)
            ui.xdo("key", "Escape")
            ui.wait("focus returned to opener", lambda: ui.xdo("getwindowfocus") == ui.window
                    and ui.xdo("getactivewindow") == ui.window)
            assert note.read_bytes() == b"alpha\n"
            assert parent.strip().endswith("# " + hex(int(ui.window))), parent
            print("GTK picker parent and focus restored:", ui.window, flush=True)
            return

        kept = profile / "kept"
        for path, message in ((gone, "No such file"), (invalid, "not valid")):
            open_row(path.name, kept if path == gone else None)
            ui.wait(message, lambda: any(message in (n.get_name() or "") for n in ui.elements()))
            capture(path.stem)
            ui.key("ctrl+s")
            assert not page_tabs(path.name) and not documents()
        assert not gone.exists() and kept.read_bytes() == b"KEEP"
        assert invalid.read_bytes() == b"KEEP\xff\r\n"
        print("Missing and invalid UTF-8 files reported errors without opening or writing.", flush=True)

        # A Linux write lease blocks the real open until we release it, even as root.
        before = note.stat()
        previous = signal.signal(signal.SIGIO, signal.SIG_IGN)
        try:
            with note.open("r+b") as held:
                fcntl.fcntl(held, fcntl.F_SETLEASE, fcntl.F_WRLCK)
                open_row(note.name)
                ui.wait("read blocked on lease", lambda: fcntl.fcntl(held, fcntl.F_GETLEASE) == fcntl.F_RDLCK)
                ui.wait("loading editor focused", lambda: focused(""))
                ui.type_text("early")
                ui.key("ctrl+s")
                click_named("Save")
                click_named("Maximize")
                capture("loading")
                assert focused("") and not node_named("Saved successfully")
                assert fcntl.fcntl(held, fcntl.F_GETLEASE) == fcntl.F_RDLCK, "pending write"
                assert not page_tabs(note.name) and held.read() == b"alpha\n"
                fcntl.fcntl(held, fcntl.F_SETLEASE, fcntl.F_UNLCK)
        finally:
            signal.signal(signal.SIGIO, previous)
        placeholder_seen = False
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and not any(text(node) == "alpha\n" for node in documents()):
            placeholder_seen = placeholder_seen or any(
                "# Opened from" in (text(node) or "") for node in documents())
            time.sleep(.02)
        document("alpha\n")
        assert focused("alpha\n")
        assert note.read_bytes() == b"alpha\n" and note.stat().st_mtime_ns == before.st_mtime_ns
        assert not placeholder_seen, "editor showed a synthetic placeholder while loading"
        plain_colors = unique_colors("plain-text", bounds(document("alpha\n")))
        print("Open showed the real file with no placeholder content; plain text colours:", plain_colors, flush=True)

        # 2. Typing and Ctrl+S write the exact bytes (sftp-074, sftp-084).
        replace_document("alpha\n", "alpha edited")
        ui.key("ctrl+s")
        ui.wait("saved notification", lambda: node_named("Saved successfully"))
        assert note.read_text() == "alpha edited", note.read_text()
        print("Ctrl+S wrote the exact edited bytes to disk.", flush=True)

        # 3. A dirty document is not reloaded when the same file is opened again (sftp-113).
        replace_document("alpha edited", "alpha dirty draft")
        click_named("Maximize")
        ui.wait("promoted editor tab", lambda: page_tabs("note.txt"))
        show_files()
        row("note.txt")
        open_row("note.txt")
        time.sleep(1.0)
        document("alpha dirty draft")
        assert note.read_text() == "alpha edited", note.read_text()
        assert len(page_tabs("note.txt")) == 1
        print("Reopening the same path focused the dirty tab without reloading it.", flush=True)

        # 4. Path-contextual syntax highlighting (sftp-026, sftp-063, sftp-064, sftp-744, sftp-746).
        # The language label is not exposed through the accessibility tree, so the real window is
        # measured instead: a highlighted document paints more distinct colours than plain text.
        show_files()
        enter("nginx")
        enter("conf.d")
        row("site.conf")
        open_row("site.conf")
        nginx_document = document("server {\n  listen 80;\n}\n")
        nginx_colors = unique_colors("nginx-conf", bounds(nginx_document))
        nginx_ink = language_ink("nginx-label")
        print("nginx document colours:", nginx_colors, "plain:", plain_colors, flush=True)
        close_modal()
        show_files()
        up("conf.d")
        up("nginx")
        enter("other")
        row("site.conf")
        open_row("site.conf")
        original = "[section]\r\nkey=value\r\n"
        ini_document = document(original)
        ini_colors = unique_colors("ini-conf", bounds(ini_document))
        print("ini document colours:", ini_colors, flush=True)
        assert language_ink("ini-label") != nginx_ink
        toggle_language()
        field = bounds(ui.control("entry", "Syntax highlighting..."))
        ui.type_text("nginx")
        ui.key("ctrl+s")
        ui.wait("search save", lambda: node_named("Saved successfully"))
        assert other_conf.read_bytes() == original.encode(), other_conf.read_bytes()
        assert focused("nginx")
        # A popover behind the dialog still exposes a clickable AT-SPI entry.
        assert unique_colors("language-search", field) > 1, "search field hidden behind document"
        ui.click(field.x + 40, field.y + field.height + 12)
        ui.wait("picker closed", lambda: not node_named("Syntax highlighting..."))
        assert language_ink("selected") == nginx_ink
        focus_document(original)
        ui.key("ctrl+End")
        ui.type_text("tail")
        ui.key("ctrl+s")
        edited = original + "tail"
        ui.wait("saved CRLF bytes", lambda: other_conf.read_bytes() == edited.encode())
        assert language_ink("saved") == nginx_ink and focused(edited)
        click_named("Maximize")
        ui.wait("promoted site.conf", lambda: page_tabs("site.conf"))
        ui.wait("promoted editor focused", lambda: focused(edited))
        assert language_ink("promoted") == nginx_ink and len(page_tabs("site.conf")) == 1
        toggle_language()
        ui.wait("empty tab filter focused", lambda: focused(""))
        ui.type_text("ini")
        ui.wait("tab filter focused", lambda: focused("ini"))
        toggle_language()
        ui.wait("tab picker closed", lambda: not node_named("Syntax highlighting..."))
        toggle_language()
        ui.wait("tab filter reset", lambda: focused(""))
        toggle_language()
        document(edited)
        assert other_conf.read_bytes() == edited.encode() and note.read_bytes() == b"alpha edited"
        print("Language search left the file intact; Nginx survived save and promotion.", flush=True)
        assert nginx_colors > plain_colors, (nginx_colors, plain_colors)
        assert ini_colors > plain_colors, (ini_colors, plain_colors)
        print("Highlighted documents paint more colours than plain text:",
              {"plain": plain_colors, "nginx": nginx_colors, "ini": ini_colors}, flush=True)

        # 5. Files above the built-in editor limit are refused before reading (sftp-693, sftp-757).
        show_files()
        up("other")
        row("big.txt")
        open_row("big.txt")
        def size_error():
            for node in ui.elements():
                try:
                    if "10 MB" in (node.get_name() or ""):
                        return True
                except Exception:
                    continue
            return False

        ui.wait("size limit error", size_error)
        time.sleep(.5)
        assert not any((text(node) or "").startswith("xxxx") for node in documents())
        assert big.stat().st_size == LIMIT + 1
        print("A 10 MB + 1 byte file was refused with an explicit error and never loaded.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
