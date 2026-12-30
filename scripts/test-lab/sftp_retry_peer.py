"""Exercise the hidden owner queue and a same-profile observer during SFTP Retry."""
from copy import copy


def open_observer(ui, session_label):
    def descendants(root):
        nodes = [root]
        while nodes:
            node = nodes.pop()
            yield node
            nodes.extend(child for child in ui.children(node) if child)

    source_id = ui.window
    tab = ui.control("page tab", session_label)
    row = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.open_menu(row.x + 10, row.y + row.height // 2, "Copy Tab to New Window")
    ui.click_control("menu item", "Copy Tab to New Window")

    def peer_xid():
        windows = ui.xdo("search", "--onlyvisible", "--all", "--pid", ui.process.pid, "--name", ".*").split()
        return next((window for window in windows if window != source_id), None)

    peer_id = ui.wait("another physical window", peer_xid)

    def focus(xid):
        ui.window = xid
        ui.xdo("windowraise", xid, "windowfocus", "--sync", xid)

    focus(peer_id)
    ui.key("ctrl+1")
    ui.control("frame", "Vaults")
    focus(source_id)

    def frame_nodes(title):
        frame = next((node for node in ui.elements() if node.get_role_name() == "frame"
                      and node.get_name() == title), None)
        return descendants(frame) if frame else iter(())

    source_ui = copy(ui)
    source_ui.elements = lambda: frame_nodes(session_label)
    source_ui.control("list item", "remote-list-down.txt")
    print("Separate SSH copy parked on Vault, XIDs", source_id, peer_id, flush=True)
    return source_ui, lambda: frame_nodes("Vaults")


def collapse_owner_queue(ui):
    geom = dict(line.split("=", 1) for line in ui.xdo("getwindowgeometry", "--shell", ui.window).splitlines())
    height = int(geom["HEIGHT"])
    if not ui.find("button", "Retry"):
        ui.click(55, height - 18)
    ui.control("button", "Retry")
    # The fresh profile gives this drawer a 188px height, 10px resize handle and 32px header.
    ui.click(55, height - 188 + 26)
    ui.wait("failed row hidden in collapsed owner queue", lambda: not ui.find("button", "Retry"))
    print("Collapsed owner queue hides the actual failed row.", flush=True)
