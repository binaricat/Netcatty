"""Exercise actual SFTP modal focus, cancellation and a disposable deletion."""

import os
import time
from base64 import b64decode
from pathlib import Path


def verify_modal_keys(ui, part, cwd, server, docker, item, bounds):
    local = part == "left"
    if os.environ.get("NETCATTY_SFTP_PERMISSIONS_KEYS") == "1":
        from sftp_permissions_keys import verify_permissions
        return verify_permissions(ui, part, cwd, server, docker, item, bounds)
    marker = "local-marker.txt" if local else "remote-marker.txt"
    source = Path(cwd) / marker
    payload = f"keep {part} {marker}"
    if os.environ.get("NETCATTY_SFTP_MODAL_TREE") == "1":
        switch = bounds(item("Switch to tree view", part, "button"))
        ui.click(switch.x + switch.width // 2, switch.y + switch.height // 2)
    narrow = os.environ.get("NETCATTY_SFTP_MODAL_NARROW") == "1"
    if narrow:
        ui.xdo("windowsize", ui.window, 800, 520)
    observe = os.environ.get("NETCATTY_SFTP_MODAL_OBSERVE") == "1"

    def write():
        if local:
            source.write_text(payload)
        else:
            docker("exec", server, "sh", "-ec", 'printf %s "$1" > "$2"; chown nctclone "$2"',
                   "sh", payload, str(source))

    def exists():
        if local:
            return source.exists()
        return docker("exec", server, "sh", "-c", '[ ! -e "$1" ] || echo yes',
                      "sh", str(source)).strip() == "yes"

    def read():
        if local:
            return source.read_text()
        return docker("exec", server, "cat", str(source))

    def focused():
        for node in ui.elements():
            if node.get_state_set().contains(ui.atspi.StateType.FOCUSED):
                if node.get_role_name() == "entry":
                    return "input"
                return node.get_name() or node.get_role_name()
        return None

    def row_on_screen():
        node = ui.find(None, marker)
        rect = bounds(node) if node else None
        if rect and rect.width and rect.height and 0 < rect.y and rect.y + rect.height < 520:
            return rect
        if rect and rect.width:
            x = min(790, max(10, rect.x + rect.width // 2))
        else:
            x = 200 if local else 600
        ui.xdo("mousemove", "--window", ui.window, x, 438, "click", "--repeat", 4,
               "--delay", 25, 4 if rect and rect.y < 0 else 5)

    def menu_action(label):
        row = ui.wait(f"visible {marker}", row_on_screen) if narrow else bounds(item(marker, part))
        ui.open_menu(row.x + min(45, row.width // 2), row.y + row.height // 2, label)
        ui.activate_menu_item_with_keyboard(label)

    def trace(title, confirm):
        sizes = [bounds(ui.control("dialog", title)), bounds(ui.control("button", "Cancel")),
                 bounds(ui.control("button", confirm))]
        window = "800x520" if narrow else "1280x800"
        print(part, title, window, "dialog/cancel/confirm",
              [(size.width, size.height) for size in sizes], flush=True)
        if not observe:
            ui.wait(f"{confirm} gets default focus", lambda: focused() == confirm)
        sequence = [focused()]
        for key, expected in [("Tab", "Close"), ("Tab", "Cancel"), ("Tab", confirm),
                              ("shift+Tab", "Cancel"), ("shift+Tab", "Close"), ("shift+Tab", confirm)]:
            ui.key(key)
            if observe:
                time.sleep(.2)
            else:
                ui.wait(f"{key} focused {expected}", lambda: focused() == expected)
            sequence.append(focused())
        print(part, confirm, "Tab/Shift+Tab", sequence, flush=True)

    def cancel(title):
        ui.control("dialog", title)
        ui.key("Escape")
        if observe:
            time.sleep(.8)
            if ui.find("dialog", title):
                print(part, title, "Escape left the dialog open", flush=True)
                ui.click_control("button", "Cancel")
        ui.wait(f"{title} dismissed", lambda: not ui.find("dialog", title))
        assert read() == payload
        print(part, title, "dismissed with original bytes intact", flush=True)

    try:
        write()
        menu_action("Delete")
        trace("Delete Item", "Delete")
        cancel("Delete Item")

        menu_action("Rename")
        ui.control("dialog", "Rename")
        ui.wait("input originally focused", lambda: focused() == "input")
        ui.key("ctrl+a")
        ui.type_text("never-committed.txt")
        cancel("Rename")

        menu_action("New Folder")
        ui.control("dialog", "New Folder")
        ui.wait("new folder name originally focused", lambda: focused() == "input")
        ui.type_text("never-created-folder")
        cancel("New Folder")

        menu_action("New File")
        ui.control("dialog", "New File")
        ui.wait("filename originally focused", lambda: focused() == "input")
        ui.key("ctrl+a")
        ui.type_text(marker)
        ui.key("Return")
        ui.control("dialog", "File Already Exists")
        assert read() == payload
        trace("File Already Exists", "Replace")
        cancel("File Already Exists")
        ui.control("dialog", "New File")
        ui.wait("file name focused again after canceling Replace", lambda: focused() == "input")
        cancel("New File")

        menu_action("Delete")
        ui.control("dialog", "Delete Item")
        if observe:
            ui.click_control("button", "Delete")
        else:
            ui.wait("Delete has default focus", lambda: focused() == "Delete")
            ui.key("Return")
        ui.wait("confirmed fixture deletion", lambda: not exists())
        ui.wait("Delete closed after the file operation", lambda: not ui.find("dialog", "Delete Item"))
        print(part, "Enter confirmed removal of disposable", marker, flush=True)
        write()
    finally:
        if narrow:
            ui.xdo("windowsize", ui.window, 1280, 800)


def verify_dual_pane_drag_and_paste(ui, item, bounds, home, profile, docker, server):
    from sftp_sidebar_clipboard import paste

    source = home / "local-marker.txt"
    original = b"bytes from a local file dragged to the SSH pane"
    source.write_bytes(original)

    def point(row):
        rect = bounds(row)
        return rect.x + min(64, rect.width // 2), rect.y + rect.height // 2

    def selected_source():
        row = item(source.name, "left")
        if row.get_state_set().contains(ui.atspi.StateType.SELECTED):
            return row
        ui.click(*point(row))
        # Let the pane finish taking focus and repainting after Vault activation.
        time.sleep(.6)

    start_x, start_y = point(ui.wait("left file selected", selected_source))
    end_x, end_y = point(item("visible-lab", "right"))
    ui.xdo("mousemove", "--window", ui.window, start_x, start_y, "mousedown", 1)
    for step in range(1, 9):
        ui.xdo("mousemove", "--window", ui.window, start_x + (end_x - start_x) * step // 8,
               start_y + (end_y - start_y) * step // 8)
        time.sleep(.05)
    ui.xdo("mouseup", 1)

    def remote_bytes(name):
        path = f"/home/nctclone/visible-lab/{name}"
        value = docker("exec", server, "sh", "-c", 'test ! -f "$1" || base64 -w0 "$1"', "sh", path)
        return b64decode(value) if value else None

    ui.wait("dual-pane drag copied exact bytes to OpenSSH", lambda: remote_bytes(source.name) == original)
    assert source.read_bytes() == original
    print("Physical dual-pane drag copied exact bytes and preserved its source.", flush=True)

    clipboard = profile / "dual clipboard fixture.txt"
    clipboard.write_bytes(b"bytes from X11 clipboard")
    paste(ui, clipboard, "visible-lab", lambda: remote_bytes(clipboard.name), surface="Dual pane")
