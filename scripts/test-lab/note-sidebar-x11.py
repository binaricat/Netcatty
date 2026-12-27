"""Edit, share, and export actual terminal sidebar notes while a local PTY is live."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time
from zipfile import ZipFile

from native_x11 import native_window, run_private

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("note_export", HERE / "note-export-x11.py")
exports = importlib.util.module_from_spec(spec)
spec.loader.exec_module(exports)


def run(binary, profile):
    notes = json.loads((HERE / "note-export-seed.json").read_text())
    vault = profile / "vault.json"
    host = {"id": "local", "label": "Sidebar note PTY", "hostname": "localhost", "username": "",
            "tags": [], "os": "linux", "protocol": "local", "localShell": "/bin/sh"}
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "notes": notes, "noteGroups": ["Ops", "Ops/Prod", "Empty"],
        "snippets": [], "keys": [], "syncedAt": 0}}))
    outputs = profile / "downloads"
    outputs.mkdir()

    def persisted():
        return next(n["content"] for n in json.loads(vault.read_text())["payload"]["notes"] if n["id"] == "a")

    def check_archive(name, contents, all_notes=False):
        names = ["Ops/Prod/A-udit.md", "Ops/Prod/a-UDIT-2.md"] + (["空.md"] if all_notes else [])
        with ZipFile(outputs / name) as archive:
            assert archive.namelist() == names and archive.testzip() is None
            assert archive.read(names[0]) == contents.encode()
            assert archive.read(names[1]) == notes[1]["content"].encode()
            if all_notes:
                assert archive.read(names[2]) == b""

    def open_panel(ui, terminal_marker):
        ui.control("frame", "Vaults")
        ui.key("ctrl+j")
        search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
        ui.type_text(host["label"])
        ui.wait("quick-connect target", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
        ui.key("Return")
        ui.control("frame", host["label"])
        ui.wait("live local PTY", ui.pty_masters)
        ui.click(570, 390)
        ui.type_text("tty > " + str(terminal_marker))
        ui.key("Return")
        ui.wait("shell wrote PTY", terminal_marker.is_file)
        log = ui.control("toggle button", "Start session log").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(log.x + 38, log.y + 12)
        library = ui.control("button", "Library").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(library.x + 191, library.y - 24)
        time.sleep(.2)
        ui.click(library.x + 161, library.y + 12)

    with exports.desktop_portal(), native_window(binary) as ui:
        def rect(role, name):
            return ui.control(role, name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

        def open_row(name):
            box = rect("button", "Actions for note " + name)
            ui.click(box.x - 35, box.y + box.height / 2)
            ui.control("button", "Export & Share")

        def click_group(path, context=False):
            box = rect("button", "Actions for " + path)
            if context:
                ui.click(box.x - 28, box.y + box.height / 2, 3)
            else:
                ui.click_control("button", "Actions for " + path)
            ui.click_control("menu item", "Export Folder")

        def share(item):
            ui.click_control("button", "Export & Share")
            ui.click_control("menu item", item)

        def draft(text):
            label = "Write Markdown notes for this host..."

            def focus_editor():
                entry = ui.find("entry", label)
                if entry and entry.get_state_set().contains(ui.atspi.StateType.FOCUSED):
                    return entry
                if entry:
                    box = entry.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(box.x + 16, box.y + 10)
                return None

            entry = ui.wait("sidebar drafts editor focused", focus_editor)
            ui.key("ctrl+a")
            if text:
                ui.type_text(text)
            else:
                ui.key("BackSpace")
            ui.wait("live editor value", lambda: ui.atspi.Text.get_text(entry, 0, -1) == text)
            assert persisted() != text, "draft must still be pending at this point"

        open_panel(ui, profile / "pty")

        ui.control("button", "Export Notes")
        root = rect("button", "Actions for Ops")
        ui.click(root.x - 28, root.y + root.height / 2)
        ui.wait("parent hides nested folder", lambda: not ui.find("button", "Actions for Ops/Prod"))
        ui.click(root.x - 28, root.y + root.height / 2)
        open_row("A:udit")
        share("Copy Markdown Source")
        def clipboard():
            result = subprocess.run(["xclip", "-selection", "clipboard", "-o"], capture_output=True, timeout=3)
            return result.stdout if result.returncode == 0 else None

        def expect_clipboard(content):
            ui.wait("clipboard reflects the exported note", lambda: clipboard() == content)

        assert ui.wait("raw clipboard", clipboard) == notes[0]["content"].encode()
        def focused(role, label):
            node = ui.find(role, label)
            return node and node.get_state_set().contains(ui.atspi.StateType.FOCUSED)
        ui.wait("copy returned focus", lambda: focused("button", "Export & Share"))
        ui.key("space")
        ui.wait("first share row", lambda: focused("menu item", "Export as Markdown (.md)"))
        rows = [rect("menu item", label) for label in
                ["Export as Markdown (.md)", "Copy Markdown Source", "Export All as ZIP Archive"]]
        assert [(r.width, r.height) for r in rows] == [(222, 32)] * 3
        print("Terminal share item bounds", [(r.width, r.height) for r in rows], flush=True)
        ui.key("End")
        ui.wait("last share row", lambda: focused("menu item", "Export All as ZIP Archive"))
        ui.key("Down")
        ui.wait("Down wraps", lambda: focused("menu item", "Export as Markdown (.md)"))
        ui.key("Up")
        ui.wait("Up wraps", lambda: focused("menu item", "Export All as ZIP Archive"))
        ui.key("Home")
        ui.wait("Home returns to first row", lambda: focused("menu item", "Export as Markdown (.md)"))
        ui.key("Escape")
        ui.wait("Escape returned focus", lambda: focused("button", "Export & Share"))
        ui.key("space")
        ui.wait("reopened share", lambda: focused("menu item", "Export as Markdown (.md)"))
        ui.key("Tab")
        ui.wait("Tab exits share", lambda: not ui.find("menu item", "Copy Markdown Source"))
        ui.click_control("button", "Preview Mode")
        draft("pending copy")
        share("Copy Markdown Source")
        expect_clipboard(b"pending copy")
        draft("pending single")
        share("Export as Markdown (.md)")
        exports.save(ui, "A-udit.md", outputs / "draft.md")
        assert (outputs / "draft.md").read_bytes() == b"pending single"
        draft("pending all")
        share("Export All as ZIP Archive")
        exports.save(ui, "netcatty-notes-all.zip", outputs / "draft-all.zip")
        check_archive("draft-all.zip", "pending all", True)
        draft("pending group")
        ui.click_control("button", "Back")
        click_group("Ops/Prod", context=True)
        exports.save(ui, "netcatty-notes-Ops-Prod.zip", outputs / "draft-group.zip")
        check_archive("draft-group.zip", "pending group")
        click_group("Ops")
        exports.save(ui, "netcatty-notes-Ops.zip", outputs / "parent.zip")
        check_archive("parent.zip", "pending group")
        ui.click_control("button", "Export Notes")
        exports.save(ui, "netcatty-notes-all.zip", outputs / "toolbar.zip")
        check_archive("toolbar.zip", "pending group", True)
        ns = set(outputs.iterdir())
        click_group("Empty")
        time.sleep(.4)
        assert not exports.picker_id("Save File") and set(outputs.iterdir()) == ns

        open_row("A:udit")
        ui.click_control("button", "Preview Mode")
        draft("")
        share("Export as Markdown (.md)")
        exports.save(ui, "A-udit.md", outputs / "cleared.md")
        assert (outputs / "cleared.md").read_bytes() == b"" and persisted() == ""
        draft("saved after debounce")
        ui.wait("idle draft persisted", lambda: persisted() == "saved after debounce")
        ui.click_control("button", "Edit Mode")
        ui.click_control("button", "Back")
        open_row("A:udit")
        share("Copy Markdown Source")
        expect_clipboard(b"saved after debounce")
        ui.click_control("button", "Preview Mode")
        draft("quick insert after typing")
        ui.click_control("button", "Insert Timestamp")
        combined = "quick insert after typing\n[UTC] Verified on host."
        ui.wait("quick insert kept unsaved edit", lambda: persisted() == combined)
        share("Copy Markdown Source")
        expect_clipboard(combined.encode())
        share("Export as Markdown (.md)")
        exports.save(ui, "A-udit.md")
        assert set(outputs.iterdir()) == ns | {outputs / "cleared.md"}

        # Occupy the private profile's vault file with a directory so the
        # real Vault writer cannot read and replace it temporarily.
        backup = profile / "vault-before-write-error.json"
        vault.rename(backup)
        vault.mkdir()
        try:
            entry = ui.control("entry", "Write Markdown notes for this host...")
            box = entry.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(box.x + 16, box.y + 10)
            ui.key("ctrl+a")
            ui.type_text("draft through write failure")
            ui.wait("dirty draft still visible", lambda: ui.atspi.Text.get_text(entry, 0, -1)
                    == "draft through write failure")
            ui.wait("real Vault storage failure reported", lambda: any(
                "Is a directory" in node.get_name() for node in ui.elements()))
            ui.click_control("button", "Export & Share")
            ui.wait("first share item focused through save failure",
                    lambda: focused("menu item", "Export as Markdown (.md)"))
            ui.key("End")
            ui.wait("ZIP share item focused through save failure",
                    lambda: focused("menu item", "Export All as ZIP Archive"))
            ui.key("Return")
            exports.save(ui, "netcatty-notes-all.zip", outputs / "failed-save-draft.zip")
            check_archive("failed-save-draft.zip", "draft through write failure", True)
        finally:
            vault.rmdir()
            backup.rename(vault)
        assert persisted() == combined
        ui.click_control("button", "Export & Share")
        ui.wait("first share item focused after storage recovery",
                lambda: focused("menu item", "Export as Markdown (.md)"))
        ui.key("Down")
        ui.wait("copy share item focused after storage recovery",
                lambda: focused("menu item", "Copy Markdown Source"))
        ui.key("Return")
        expect_clipboard(b"draft through write failure")
        ui.wait("same draft persisted after restoring storage",
                lambda: persisted() == "draft through write failure")
        print("A real Vault write failure preserved the current ZIP and clipboard bytes, and restoring the file let the same draft save.",
              flush=True)
        ui.wait("failed-write notice dismissed", lambda: not any(
            "Is a directory" in node.get_name() for node in ui.elements()))

        assert ui.pty_masters()
        draft("typed just before closing")
        ui.request_close()
        ui.process.wait(timeout=10)
        assert persisted() == "typed just before closing", "window close lost a pending draft"
        # The empty terminal sidebar keeps its toolbar and disables Export.
        empty_profile = profile.parent / "empty-note-profile"
        empty_profile.mkdir(mode=0o700)
        empty_vault = json.loads(vault.read_text())
        empty_vault["payload"]["notes"] = []
        (empty_profile / "vault.json").write_text(json.dumps(empty_vault))
        original_profile = os.environ["NETCATTY_UI_TEST_PROFILE"]
        os.environ["NETCATTY_UI_TEST_PROFILE"] = str(empty_profile)
        try:
            with native_window(binary) as empty_ui:
                open_panel(empty_ui, empty_profile / "pty")
                export = empty_ui.control("button", "Export Notes")
                assert not export.get_state_set().contains(empty_ui.atspi.StateType.ENABLED)
                empty_ui.click_control("button", "Export Notes")
                time.sleep(.3)
                assert not exports.picker_id("Save File")
                assert not empty_ui.find("button", "Export & Share")
        finally:
            os.environ["NETCATTY_UI_TEST_PROFILE"] = original_profile
        print("Terminal", (profile / "pty").read_text().strip(),
              "verified unsaved, empty and debounced drafts, raw clipboard, Markdown, whole and nested ZIPs.")


if __name__ == "__main__":
    run_private(run, "note-sidebar-x11.py /path/to/netcatty-gpui")
