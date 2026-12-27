"""Observe the SFTP Retry dialog separately from its underlying queue row."""


def bounds(ui, node):
    return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)


def open_ssh_sidebar(ui, docker, container, label):
    ui.key("ctrl+j")
    entry = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
    ui.type_text(label)
    ui.wait("host query typed", lambda: ui.atspi.Text.get_text(entry, 0, -1) == label)
    ui.key("Return")
    compose = ui.control("toggle button", "Compose Bar")
    ui.wait("OpenSSH accepted the new shell", lambda: "Starting session: shell" in
            docker("exec", container, "cat", "/tmp/remote-copy-sshd.log"))
    rect = bounds(ui, compose)
    ui.click(rect.x + rect.width // 2 - 52, rect.y + rect.height // 2)
    ui.control("list item", "remote-list-down.txt")
    print("New SSH shell and its SFTP sidebar are visible.", flush=True)


def decide_conflict(ui, surface, decision, keyboard, filename="retry-file.txt", observer=None):
    def dialog():
        return next((node for node in ui.elements() if node.get_role_name() == "dialog"
                     and filename in node.get_name() and "already exists" in node.get_name()), None)

    def in_dialog(node):
        while node:
            if node.get_role_name() == "dialog" and filename in node.get_name():
                return True
            node = node.get_parent()
        return False

    def button(label, foreground):
        return next((node for node in ui.elements() if node.get_role_name() == "button"
                     and node.get_name() == label and in_dialog(node) == foreground), None)

    panel = ui.wait("foreground Retry conflict in " + surface, dialog)
    if observer is not None:
        peer_nodes = list(observer())
        assert any(n.get_role_name()=="frame" and n.get_name()=="Vaults" for n in peer_nodes)
        assert not any(n.get_role_name()=="dialog" and filename in n.get_name() for n in peer_nodes)
        print("Separate live Vault window has no source-window conflict.", flush=True)
    panel_box = bounds(ui, panel)
    assert panel.get_name() == f"File Conflict: {filename} already exists"
    print(surface, panel.get_name(), f"dialog {panel_box.width}×{panel_box.height}", flush=True)
    for label, old_width in (("Stop", 41), ("Skip", 39), ("Duplicate", 64), ("Replace", 55)):
        front = bounds(ui, ui.wait("dialog button " + label, lambda: button(label, True)))
        assert (front.width, front.height) == (96, 36), (label, front)
        background = bounds(ui, ui.wait("queue button " + label, lambda: button(label, False)))
        assert (background.width, background.height) == (old_width, 24), (label, background)
        print(surface, label, f"dialog {front.width}×{front.height}, row {background.width}×{background.height}", flush=True)
    assert not ui.find("button", "Retry")
    if keyboard:
        assert decision == "Skip"
        def focused(label):
            node = button(label, True)
            return node and node.get_state_set().contains(ui.atspi.StateType.FOCUSED)
        cycle = ["Replace", "Close", "Stop", "Skip", "Duplicate"]
        ui.wait("initial foreground focus on Replace", lambda: focused("Replace"))
        for step in (1, -1):
            for index in range(1, len(cycle) + 1):
                label = cycle[index * step % len(cycle)]
                ui.key("Tab" if step == 1 else "shift+Tab")
                ui.wait("foreground keyboard focus on " + label, lambda: focused(label))
        ui.key("Escape")
    else:
        rect = bounds(ui, button(decision, True))
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)
    ui.wait("Retry decision removed foreground dialog", lambda: not dialog())
    if surface == "vault":
        ui.control("frame", "Vaults")
    elif surface == "ssh":
        ui.control("toggle button", "Compose Bar")
        ui.control("list item", "remote-list-down.txt")
    print(surface, "Retry decision", "Escape to Skip" if keyboard else decision, flush=True)
