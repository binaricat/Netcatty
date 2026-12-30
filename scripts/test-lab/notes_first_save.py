"""Exercise the first local Notes record on a partial vault and an explicitly empty vault."""
import json
import subprocess
from uuid import UUID

from native_x11 import native_window


def notes(path):
    return json.loads(path.read_text())["payload"].get("notes", [])


def click_editor(ui, node):
    box = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(box.x + min(box.width // 2, 48), box.y + min(box.height // 2, 20))


def save_in_sidebar(ui, vault, body):
    previous_ids = {r["id"] for r in notes(vault)}
    ui.click_control("button", "New Note")
    editor = ui.control("entry", "Write Markdown notes for this host...")
    created = ui.wait("new note on disk", lambda: next((r for r in notes(vault) if r["id"] not in previous_ids), None))
    assert UUID(created["id"]).version == 4 and not created["content"]
    click_editor(ui, editor)
    ui.type_text(body)
    ui.wait("sidebar text entered", lambda: ui.atspi.Text.get_text(editor, 0, -1) == body)
    save = ui.control("button", "Save")
    bounds = save.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    print(f"Notes Save control {bounds.width}×{bounds.height} px", flush=True)
    ui.click_control("button", "Save")
    ui.wait("submitted sidebar note on disk", lambda: any(r["id"] == created["id"] and r["content"] == body for r in notes(vault)))
    return created["id"]


def verify_first_records(binary, vault, host, open_ui):
    for sidebar in (False, True):
        for explicit in (False, True):
            payload = {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0, "futureField": [17]}
            if explicit:
                payload["notes"] = []
            vault.write_text(json.dumps({"schemaVersion": 1, "payload": payload}))
            # Each case starts on the Vault, regardless of the preceding case's live local terminal.
            (vault.parent / "session-restore.json").unlink(missing_ok=True)
            body = f"First note from {'local terminal' if sidebar else 'Vault'} with {'empty' if explicit else 'missing'} notes"
            with native_window(binary) as ui:
                open_ui(ui, sidebar)
                if sidebar:
                    note_id = save_in_sidebar(ui, vault, body)
                else:
                    ui.click_control("button", "New Note")
                    editor = ui.control("entry", "")
                    created = ui.wait("first Vault note on disk", lambda: next(iter(notes(vault)), None))
                    note_id = created["id"]
                    assert UUID(note_id).version == 4 and not created["content"]
                    click_editor(ui, editor)
                    ui.type_text(body)
                    ui.wait("live Markdown saved", lambda: any(r["id"] == note_id and r["content"] == body for r in notes(vault)))
            with native_window(binary) as ui:
                ui.key("ctrl+1")
                open_ui(ui, False)
                row = ui.control("button", "Actions for note Note title").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(row.x - 35, row.y + row.height // 2)
                ui.click_control("button", "Export & Share")
                ui.click_control("menu item", "Copy Markdown Source")
                def copied_body():
                    result = subprocess.run(["xclip", "-selection", "clipboard", "-o"], capture_output=True, timeout=4)
                    return result.returncode == 0 and result.stdout.decode() == body
                ui.wait("reopened note rendered its saved Markdown", copied_body)
                assert [(r["id"], r["content"]) for r in notes(vault)] == [(note_id, body)]
                raw = json.loads(vault.read_text())["payload"]
                assert raw["futureField"] == [17] and "identities" not in raw
                print(body, "survived reopening", flush=True)
