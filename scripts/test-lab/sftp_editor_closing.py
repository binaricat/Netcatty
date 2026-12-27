"""Attempt to transfer a second real SFTP file while an independent editor is confirming closure."""
import time


def closing_transfer(ui, docker, container, source_path, main, popup, origin):
    assert origin in ("modal", "tab")
    name = "aaa-second.txt"
    other = "/home/nctclone/" + name
    docker("exec", "-u", "nctclone", container, "sh", "-c", 'echo SECOND > "$1"', "sh", other)

    def activate(handle):
        ui.window = handle
        ui.xdo("windowraise", handle, "windowfocus", "--sync", handle)

    def in_frame(node, handle):
        title = ui.xdo("getwindowname", handle)
        while node and node.get_role_name() != "frame":
            node = node.get_parent()
        return node and node.get_name() == title

    def named(role, label):
        return ui.wait(label + " in its window", lambda: next(
            (n for n in ui.elements() if n.get_role_name() == role
             and n.get_name() == label and in_frame(n, ui.window)), None))

    def document(value):
        return ui.wait("document in its source window", lambda: next(
            (n for n in ui.elements() if n.get_role_name() == "entry" and n.get_text_iface()
             and ui.atspi.Text.get_text(n, 0, -1) == value and in_frame(n, ui.window)), None))

    def rect(node):
        return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

    def edit(before, after):
        box = rect(document(before))
        ui.click(box.x + min(40, box.width // 2), box.y + min(12, box.height // 2))
        ui.key("ctrl+a")
        ui.type_text(after)
        document(after)

    activate(main)
    ui.click(16, 22)
    ui.open_menu(440, 220, "Open SFTP")
    ui.click_control("menu item", "Open SFTP")
    row = rect(named("list item", name))
    ui.open_menu(row.x + row.width // 2, row.y + row.height // 2, "Open")
    ui.click_control("menu item", "Open")
    edit("SECOND\n", "SECOND_PENDING_TRANSFER")
    if origin == "tab":
        ui.click_control("button", "Maximize")
        named("page tab", name)
    activate(popup)
    edit("Detached title", "FIRST_HELD_OPEN")
    ui.request_close()
    time.sleep(.2)
    activate(main)
    if origin == "tab":
        tab = rect(named("page tab", name))
        ui.open_menu(tab.x + 15, tab.y + tab.height // 2, "Open in editor window")
        ui.click_control("menu item", "Open in editor window")
        ui.open_menu(tab.x + 15, tab.y + tab.height // 2, "Open in editor window")
        ui.key("Escape")
    else:
        ui.click_control("button", "Open in editor window")
    # Independent identity and content are checked by actually saving both files.
    edit("SECOND_PENDING_TRANSFER", "SECOND_AFTER_REFUSAL")
    ui.key("ctrl+s")
    ui.wait("second draft saved from its original window",
            lambda: docker("exec", container, "cat", other) == "SECOND_AFTER_REFUSAL")
    assert docker("exec", container, "cat", source_path) == "Detached title"
    activate(popup)
    ui.click(10, 120)  # Cancel by clicking outside the first file's unsaved-changes dialog.
    edit("FIRST_HELD_OPEN", "FIRST_AFTER_CANCEL")
    ui.key("ctrl+s")
    ui.wait("original independent editor still writes only its own file",
            lambda: docker("exec", container, "cat", source_path) == "FIRST_AFTER_CANCEL")
    assert docker("exec", container, "cat", other) == "SECOND_AFTER_REFUSAL"
    print(origin, "closing receiver preserved both draft owners and both exact remote files.", flush=True)
