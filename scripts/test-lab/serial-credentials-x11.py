"""Check serial credential editing and saving through actual X11 input."""
import json

from native_x11 import native_window, run_private


def exercise(binary, profile):
    vault = profile / "vault.json"
    original = " original password "

    hosts = []
    for index, case in enumerate(("preserve", "blank", "remove")):
        path = f"/dev/ttyUSB{index}"
        label = f"Serial credential {case}"
        hosts.append({"id": case, "label": label, "hostname": path, "protocol": "serial",
                      "username": "operator", "password": original,
                      "serialConfig": {"path": path, "baudRate": 115200}})
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": hosts}}))

    def saved_host(case):
        return next(host for host in json.loads(vault.read_text())["payload"]["hosts"] if host["id"] == case)

    with native_window(binary) as ui:
        def bounds(node):
            return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

        def control(label):
            if label in ("Username", "Password"):
                return next((node for node in ui.elements() if node.get_name() == label
                             and node.get_state_set().contains(ui.atspi.StateType.EDITABLE)), None)
            return ui.find("button", label)

        def field(label):
            def visible():
                node = control(label)
                if node is None:
                    return None
                rect = bounds(node)
                if 70 < rect.y and rect.y + rect.height < 710:
                    return rect
                direction = 4 if rect.y < 70 else 5
                ui.xdo("mousemove", "--window", ui.window, rect.x + rect.width // 2, 510,
                       "click", "--repeat", 2, "--delay", 25, direction)
            rect = ui.wait(f"visible {label}", visible)
            ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)

        def edit(case):
            card = bounds(ui.control("button", f"Serial credential {case}"))
            ui.open_menu(card.x + card.width / 2, card.y + card.height / 2, "Edit")
            ui.click_control("menu item", "Edit")
            ui.control(None, "Password")

        def save():
            ui.click_control("button", "Save")
            ui.wait("serial form closed", lambda: ui.find("button", "Cancel") is None)

        edit("preserve")
        clear = bounds(ui.control("button", "Clear saved password"))
        reveal = bounds(ui.control("button", "Show password"))
        assert (clear.width, clear.height, reveal.width, reveal.height) == (22, 22, 24, 24)
        assert reveal.x - (clear.x + clear.width) == 2
        assert abs((clear.y + clear.height / 2) - (reveal.y + reveal.height / 2)) <= 1
        saves = bounds(ui.control("button", "Save"))
        cancels = bounds(ui.control("button", "Cancel"))
        assert abs(saves.width - cancels.width) <= 1, (saves.width, cancels.width)
        field("Username")
        ui.key("ctrl+a")
        ui.type_text("  changed operator  ")
        field("Show password")
        ui.control("button", "Hide password")
        field("Hide password")
        ui.control("button", "Show password")
        save()
        assert saved_host("preserve")["username"] == "changed operator"

        edit("blank")
        field("Password")
        ui.key("ctrl+a")
        ui.key("BackSpace")
        save()
        blank = saved_host("blank")
        assert blank.get("gpuiHostPassword") is True and "password" not in blank

        edit("remove")
        field("Clear saved password")
        ui.click_control("button", "Cancel")
        ui.wait("cancelled serial form closed", lambda: ui.find("button", "Cancel") is None)
        assert saved_host("remove")["password"] == original
        edit("remove")
        field("Clear saved password")
        save()
        removed = saved_host("remove")
        assert "password" not in removed and "gpuiHostPassword" not in removed

    print("X11 saved preserved, blank, and removed serial credentials and cancelled an edit.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "serial-credentials-x11.py BINARY")
