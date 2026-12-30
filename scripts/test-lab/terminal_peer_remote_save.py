"""Check a forwarded SFTP editor against distinct files sharing one absolute path."""

from pathlib import Path
from tempfile import TemporaryDirectory


def verify_save(ui, container, docker):
    def editor_point(expected):
        for node in ui.elements():
            if node.get_role_name() != "entry" or not node.get_text_iface():
                continue
            if ui.atspi.Text.get_text(node, 0, -1) != expected:
                continue
            rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            if rect.width and rect.height:
                return rect.x + min(20, rect.width // 2), rect.y + min(12, rect.height // 2)

    with TemporaryDirectory(prefix="forwarded-sftp-") as path:
        draft = Path(path) / "draft.txt"
        draft.write_text("local-before")
        docker("exec", "-u", "nctclone", container, "mkdir", path)
        docker("exec", "-u", "nctclone", container, "sh", "-ec",
               'printf remote-before > "$1"', "sh", str(draft))
        ui.click_control("button", "Edit path")
        entry = ui.control("entry", "/path/to/directory")
        ui.key("ctrl+a")
        ui.type_text(path)
        ui.wait("path input holds the absolute directory", lambda: ui.atspi.Text.get_text(entry, 0, -1) == path)
        ui.key("Return")
        row = ui.control(None, "draft.txt")
        rect = row.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.open_menu(rect.x + rect.width // 2, rect.y + rect.height // 2, "Open")
        ui.click_control("menu item", "Open")
        ui.control("button", "Find")
        ui.click(*ui.wait("editor read the remote bytes", lambda: editor_point("remote-before")))
        ui.key("ctrl+a")
        ui.type_text("edited-from-moved-panel")
        ui.wait("editor contains the draft", lambda: editor_point("edited-from-moved-panel"))
        ui.key("ctrl+s")
        ui.control("status bar", "Saved successfully")
        assert docker("exec", container, "cat", str(draft)).strip() == "edited-from-moved-panel"
        assert draft.read_text() == "local-before"
        print("Forwarded Ctrl+S changed only the SSH file at the shared absolute path.", flush=True)
