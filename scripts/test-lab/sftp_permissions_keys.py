"""Exercise the nine permission bits and the footer through a real OpenSSH channel."""
from pathlib import Path


def verify_permissions(ui, part, cwd, server, docker, item, bounds):
    if part == "left":
        return
    marker = "remote-marker.txt"
    file = str(Path(cwd) / marker)
    mode = lambda: docker("exec", server, "stat", "-c", "%a", file).strip()
    original = mode()
    state = ui.atspi.StateType

    def children(dialog):
        stack = list(ui.children(dialog))
        while stack:
            node = stack.pop()
            yield node
            stack.extend(ui.children(node))

    def boxes():
        dialog = ui.find("dialog", "Edit Permissions")
        if not dialog:
            return []
        checkboxes = [node for node in children(dialog) if node.get_role_name() in ("check box", "checkbox")]
        return sorted(checkboxes, key=lambda n: (bounds(n).y, bounds(n).x))

    def focused():
        dialog = ui.find("dialog", "Edit Permissions")
        if not dialog:
            return None
        for index, node in enumerate(boxes()):
            if node.get_state_set().contains(state.FOCUSED):
                return index
        return next((n.get_name() for n in children(dialog) if n.get_state_set().contains(state.FOCUSED)), None)

    def open_dialog():
        row = bounds(item(marker, part))
        ui.open_menu(row.x + min(45, row.width // 2), row.y + row.height // 2, "Permissions")
        ui.activate_menu_item_with_keyboard("Permissions")

        def ready():
            controls = boxes()
            return len(controls) == 9 and focused() == 0 and all(
                node.get_state_set().contains(state.ENABLED) for node in controls
            )

        ui.wait("nine permission bits with initial focus on owner Read", ready)

    def stage():
        ui.key("space")
        ui.wait("owner Read unchecked", lambda: len(boxes()) == 9 and not boxes()[0].get_state_set().contains(state.CHECKED))
        assert mode() == "644"
        print(part,"staged 244; stored mode 644; focus",focused(),flush=True)

    try:
        docker("exec",server,"chmod","644",file)
        open_dialog()
        dialog = bounds(ui.control("dialog", "Edit Permissions"))
        owner_read = bounds(boxes()[0])
        print(part, "permissions dialog", (dialog.width, dialog.height),
              "owner read", (owner_read.width, owner_read.height), flush=True)
        cycle = [*range(9), "Cancel", "Apply", "Close"]
        for step in (1, -1):
            for index in range(1, len(cycle) + 1):
                expected = cycle[step * index % len(cycle)]
                ui.key("Tab" if step == 1 else "shift+Tab")
                ui.wait("permission focus on " + str(expected), lambda: focused() == expected)
        stage()
        ui.key("Escape")
        ui.wait("Escape dismissed permissions", lambda: not ui.find("dialog", "Edit Permissions"))
        assert mode() == "644"
        open_dialog()
        stage()
        for _ in range(len(cycle)):
            if focused() == "Apply":
                break
            previous = focused()
            ui.key("Tab")
            ui.wait("Tab reached the next control", lambda: focused() != previous)
        assert focused() == "Apply"
        ui.key("Return")
        ui.wait("Apply wrote staged mode to SSH server", lambda: mode() == "244")
        ui.wait("applied permissions closed", lambda: not ui.find("dialog", "Edit Permissions"))
        print(part,"Escape kept 644; Enter on Apply wrote 244",flush=True)
    finally:
        docker("exec",server,"chmod",original,file)
