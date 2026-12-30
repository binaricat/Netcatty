"""Check SFTP-specific remaps without consuming text field shortcuts."""
from pathlib import Path
import os
import subprocess
import time


def verify_rename(ui, part, cwd, server, docker, item, start, click, bounds):
    marker = "local-marker.txt" if part == "left" else "remote-marker.txt"
    renamed = part + "-marker-renamed.txt"
    check_destination = os.environ.get("NETCATTY_SFTP_RENAME_DESTINATION") == "1"

    def clipboard():
        return subprocess.run(["xclip", "-selection", "clipboard", "-o"],
                              capture_output=True, text=True, timeout=2).stdout

    def copy_text(widget, expected):
        ui.key("ctrl+a")
        ui.key("ctrl+c")
        ui.wait("text selection copied", lambda: clipboard() == expected)
        assert widget.get_state_set().contains(ui.atspi.StateType.FOCUSED)
        assert not ui.find("dialog", "Rename")
        print(part, "input kept focus and copied", expected, flush=True)

    def files(directory=cwd):
        if part == "left":
            return os.listdir(directory)
        return docker("exec", server, "ls", "-1", directory).splitlines()

    def focused_input(name):
        def active():
            entry = ui.find("entry", name)
            if entry and entry.get_state_set().contains(ui.atspi.StateType.FOCUSED):
                return entry
        return ui.wait(f"{part} focused input {name}", active)

    def rename(old, new, view, parent=""):
        directory = str(Path(cwd) / parent)
        row = item(old, part)
        if check_destination and view == "tree":
            rect = bounds(row)
            ui.open_menu(rect.x + min(60, rect.width // 2), rect.y + rect.height // 2, "Rename")
            ui.activate_menu_item_with_keyboard("Rename")
        else:
            click(row)
            ui.key("ctrl+c")
        dialog = ui.control("dialog", "Rename")
        entry = focused_input(old)
        assert ui.atspi.Text.get_text(entry, 0, -1) == old
        layout = bounds(dialog)
        print(part, view, "Rename dialog", (layout.width, layout.height), flush=True)
        if check_destination:
            source = f"{part}-{view}-source"
            occupied = f"{part}-{view}-existing"
            target = occupied if view == "list" else occupied + "/child"

            def write(path, payload):
                if part == "left":
                    (Path(directory) / path).write_text(payload)
                else:
                    docker("exec", "-u", "nctclone", server, "sh", "-ec",
                           'printf %s "$1" > "$2"', "sh", payload, directory + "/" + path)

            def read(path):
                if part == "left":
                    return (Path(directory) / path).read_text()
                return docker("exec", server, "cat", directory + "/" + path)

            write(old, source)
            if view == "tree":
                if part == "left":
                    (Path(directory) / occupied).mkdir()
                else:
                    docker("exec", "-u", "nctclone", server, "mkdir", directory + "/" + occupied)
            write(target, "independent bytes")
            ui.key("ctrl+a")
            ui.type_text(occupied)
            ui.wait("typed occupied destination", lambda: ui.atspi.Text.get_text(entry, 0, -1) == occupied)
            ui.key("Return")
            try:
                alert = ui.wait("rename conflict alert in the open dialog", lambda: next(
                    (node for node in ui.elements() if "already exists" in node.get_name()), None))
            except AssertionError:
                print("Rename conflict diagnostics", [(node.get_role_name(), node.get_name())
                      for node in ui.elements() if node.get_role_name() in ("dialog", "entry", "alert", "notification", "label")],
                      files(directory), flush=True)
                raise
            enlarged = bounds(ui.control("dialog", "Rename"))
            notice = bounds(alert)
            print(part, view, "occupied Rename dialog and alert", (enlarged.width, enlarged.height),
                  (notice.width, notice.height), alert.get_role_name(), flush=True)
            assert ui.atspi.Text.get_text(focused_input(old), 0, -1) == occupied
            assert read(old) == source and read(target) == "independent bytes"
        ui.key("ctrl+a")
        ui.type_text(new)
        ui.key("Return")
        ui.wait("renamed file on the selected filesystem",
                lambda: new in (entries := files(directory)) and old not in entries)
        ui.wait("rename dialog closed after the successful mutation", lambda: not ui.find("dialog", "Rename"))
        if check_destination:
            assert read(new) == source and read(target) == "independent bytes"
            if parent:
                assert new not in files()
            print(part, view, parent or "root", "independent target and open draft survived, retry saved source bytes", flush=True)
        print(part, view, old, "->", new, flush=True)

    click(item(marker, part))
    entry = start(part)
    copy_text(entry, cwd)
    ui.key("Escape")
    click(item(marker, part))
    ui.key("ctrl+f")
    entry = ui.wait("file filter", lambda: ui.find("entry", "Filter by filename...") or ui.find("entry", "Filter files..."))
    ui.type_text("marker")
    ui.wait("query entered", lambda: ui.atspi.Text.get_text(entry, 0, -1) == "marker")
    copy_text(entry, "marker")
    ui.key("Escape")
    time.sleep(.3)
    if ui.find("entry", "Filter by filename...") or ui.find("entry", "Filter files..."):
        ui.key("Escape")
    rename(marker, renamed, "list")
    click(item("Switch to tree view", part, "button"))
    rename(renamed, marker, "tree")
    if check_destination:
        child = f"{part}-child.txt"
        folder = bounds(item("visible-lab", part))
        ui.click(folder.x + 18, folder.y + folder.height // 2)
        rename(child, f"{part}-child-renamed.txt", "tree", "visible-lab")
    click(item("Switch to list view", part, "button"))

    if part in ("right", "sidebar") and os.environ.get("NETCATTY_SFTP_MODAL_INPUTS") == "1":
        folder = ("cap-lab-1" if part == "right" else "cap-lab-2") if check_destination else f"{part}-fresh-folder"
        if not check_destination:
            new_file = f"{part}-fresh.txt"
            for action, placeholder, name in (("New Folder", "new-folder", folder), ("New File", "untitled.txt", new_file)):
                click(item(action, part, "button"))
                ui.control("dialog", action)
                initial_name = ui.atspi.Text.get_text(focused_input(placeholder), 0, -1)
                ui.key("ctrl+a")
                ui.type_text("cancelled-draft")
                ui.key("Escape")
                ui.wait("cancelled create dialog closed", lambda: not ui.find("dialog", action))
                click(item(action, part, "button"))
                ui.control("dialog", action)
                entry = focused_input(placeholder)
                assert ui.atspi.Text.get_text(entry, 0, -1) == initial_name
                ui.key("ctrl+a")
                ui.type_text(name)
                ui.wait(f"typed fresh {action} name", lambda: ui.atspi.Text.get_text(entry, 0, -1) == name)
                ui.key("Return")
                ui.wait(f"{action} saved the fresh name on the SSH server", lambda: name in files())
                assert "cancelled-draft" not in files()
                ui.wait("create dialog dismissed", lambda: not ui.find("dialog", action))
                print(part, action, "reopened with the focused default and created", name, flush=True)

        is_move = part == "sidebar"
        menu_label = "Move to..." if is_move else "Copy To..."
        dialog_title = "Move To..." if is_move else "Copy To..."
        if is_move:
            click(item("Switch to tree view", part, "button"))

        def open_destination():
            row = bounds(item(marker, part))
            ui.open_menu(row.x + min(60, row.width // 2), row.y + row.height // 2, menu_label)
            if is_move:
                ui.activate_menu_item_with_keyboard(menu_label)
            else:
                ui.click_control("menu item", menu_label)
            try:
                ui.control("dialog", dialog_title)
            except AssertionError:
                print("Move/Copy window diagnostics", [(n.get_role_name(), n.get_name()) for n in ui.elements()
                    if n.get_role_name() in ("dialog", "menu", "entry", "alert")], flush=True)
                raise
            return focused_input("/target/directory")

        payload = f"source bytes from {part}"
        docker("exec", "-u", "nctclone", server, "sh", "-c", 'printf %s "$1" > "$2"', "sh", payload, cwd + "/" + marker)
        initial = ui.atspi.Text.get_text(open_destination(), 0, -1)
        ui.key("ctrl+a")
        ui.type_text(cwd + "/discarded-target")
        ui.key("Escape")
        ui.wait(f"cancelled {dialog_title} closed", lambda: not ui.find("dialog", dialog_title))
        assert ui.atspi.Text.get_text(open_destination(), 0, -1) == initial
        destination_input = focused_input("/target/directory")
        ui.key("ctrl+a")
        ui.type_text(cwd + "/" + folder)
        ui.wait("typed destination", lambda: ui.atspi.Text.get_text(destination_input, 0, -1) == cwd + "/" + folder)
        ui.key("Return")
        ui.wait(f"{dialog_title} wrote the selected destination on the SSH server", lambda:
                docker("exec", server, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh",
                       cwd + "/" + folder + "/" + marker) == payload)
        ui.wait(f"{dialog_title} closed after the mutation", lambda: not ui.find("dialog", dialog_title))
        assert (marker in files()) == (not is_move)
        print(part, f"reopened {dialog_title} focused the new request and wrote the exact bytes", flush=True)

    if check_destination and part == "right" and os.environ.get("NETCATTY_SFTP_RENAME_CUT") == "1":
        destination = str(Path(cwd) / "cap-lab-0")
        witness = "paste-destination.txt"
        docker("exec", "-u", "nctclone", server, "touch", f"{destination}/{witness}")
        payload = docker("exec", server, "cat", f"{cwd}/{marker}")
        click(item(marker, part))
        ui.key("ctrl+x")
        click(item("cap-lab-0", part))
        ui.key("Return")
        click(item(witness, part))
        ui.key("ctrl+v")
        ui.wait("cut moved the file into the selected pane directory", lambda:
                marker in files(destination) and marker not in files())
        assert docker("exec", server, "cat", f"{destination}/{marker}") == payload
        # Leave the original fixture available for the separate SSH sidebar session.
        docker("exec", "-u", "nctclone", server, "mv", f"{destination}/{marker}", f"{cwd}/{marker}")
        print(part, "same-filesystem Cut and Paste moved the exact bytes", flush=True)
