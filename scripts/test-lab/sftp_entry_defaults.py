"""Test new-entry dialog defaults and protect existing local and OpenSSH file bytes."""

from pathlib import Path


def seed(docker, server, home=None):
    for name in ("UNTITLED.TXT", "Untitled (1).txt"):
        docker("exec", "-u", "nctclone", server, "touch", "/home/nctclone/" + name)
        if home:
            (home / name).touch()
    # Both the local and remote proof files contain nonempty data before opening the UI.
    for part in ("right", "sidebar"):
        docker("exec", "-u", "nctclone", server, "sh", "-ec",
               'printf original > "$1"', "sh", f"/home/nctclone/protected-{part}.txt")
    if home:
        (home / "protected-left.txt").write_bytes(b"original")


def verify_entries(ui, part, cwd, server, docker, item, bounds):
    def click(node):
        rect = bounds(node)
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)

    def focused_name(label):
        ui.control("dialog", label)
        return ui.wait("focused name", lambda: next((n for n in ui.elements()
            if n.get_role_name() == "entry" and n.get_state_set().contains(ui.atspi.StateType.FOCUSED)), None))

    def open_tool(label):
        click(item(label, part, "button"))
        return focused_name(label)

    def open_from_menu(target, label):
        rect = bounds(item(target, part))
        ui.open_menu(rect.x + min(60, rect.width // 2), rect.y + rect.height // 2, label)
        ui.activate_menu_item_with_keyboard(label)
        return focused_name(label)

    def value(node):
        return ui.atspi.Text.get_text(node, 0, -1)

    def close(label):
        ui.key("Escape")
        ui.wait("closed "+label, lambda: not ui.find("dialog", label))

    def exists(name):
        if part == "left":
            return (Path(cwd) / name).exists()
        return docker("exec", server, "sh", "-c", 'test ! -e "$1" || echo yes', "sh", cwd + "/" + name).strip() == "yes"

    def contents(name):
        if part == "left":
            return (Path(cwd) / name).read_text()
        return docker("exec", server, "cat", cwd + "/" + name)

    def type_name(name):
        ui.key("ctrl+a")
        ui.type_text(name)

    def measure(name):
        rect = bounds(ui.control("dialog", name))
        print(part, name, (rect.width, rect.height), flush=True)

    marker = "local-marker.txt" if part == "left" else "remote-marker.txt"
    protected_name = f"protected-{part}.txt"
    assert value(open_tool("New Folder")) == ""
    measure("New Folder")
    assert not ui.control("button", "Create").get_state_set().contains(ui.atspi.StateType.ENABLED)
    ui.key("Return")
    ui.control("dialog", "New Folder")
    assert not exists("new-folder")
    close("New Folder")
    click(item(marker, part))
    ui.key("ctrl+shift+n")
    assert value(focused_name("New Folder")) == ""
    close("New Folder")
    assert value(open_tool("New File")) == "untitled (2).txt"
    measure("New File")
    type_name(protected_name)
    protected = contents(protected_name)
    assert protected == "original"
    ui.key("Return")
    measure("File Already Exists")
    assert contents(protected_name) == protected
    ui.click_control("button", "Cancel")
    ui.control("dialog", "New File")
    assert contents(protected_name) == protected
    close("New File")

    assert value(open_from_menu(marker, "New File")) == "untitled (2).txt"
    type_name(protected_name)
    ui.click_control("button", "Create")
    ui.control("dialog", "File Already Exists")
    assert contents(protected_name) == protected
    ui.click_control("button", "Replace")
    ui.wait("explicit confirmation replaced the original file", lambda: contents(protected_name) == "")
    ui.wait("replacement confirmation closed", lambda: not ui.find("dialog", "File Already Exists"))

    test_name = part + "-created.txt"
    open_tool("New File")
    type_name(test_name)
    ui.key("Return")
    ui.wait("created exact path", lambda: exists(test_name))
    assert contents(test_name) == ""
    ui.wait("new file dialog closed", lambda: not ui.find("dialog", "New File"))

    click(item("Switch to tree view", part, "button"))
    assert value(open_from_menu("visible-lab", "New File")) == ""
    nested_file = f"{part}-tree-entry.txt"
    type_name(nested_file)
    ui.key("Return")
    ui.wait("tree directory got the new file", lambda: exists(f"visible-lab/{nested_file}"))
    assert not exists(nested_file)
    ui.wait("nested file dialog closed", lambda: not ui.find("dialog", "New File"))

    folder = bounds(item("visible-lab", part))
    ui.xdo("mousemove", "--window", ui.window, folder.x + min(folder.width // 2, 45), folder.y + folder.height // 2,
           "click", "--repeat", 2, "--delay", 80, "1")
    marker = "local-child.txt" if part == "left" else "remote-child.txt"
    assert value(open_from_menu(marker, "New Folder")) == ""
    nested_folder = f"{part}-tree-folder"
    type_name(nested_folder)
    ui.key("Return")
    ui.wait("tree file's parent got the new folder", lambda: exists(f"visible-lab/{nested_folder}"))
    assert not exists(nested_folder)
    ui.wait("nested folder dialog closed", lambda: not ui.find("dialog", "New Folder"))
    click(item("Switch to list view", part, "button"))
    print(part, "blank folder, case-insensitive suggestion, exact tree targets, cancellation and explicit Replace passed", flush=True)
