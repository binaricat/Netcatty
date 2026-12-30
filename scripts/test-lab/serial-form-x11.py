"""Edit or create an actual serial profile from a GPUI window and verify PTY input."""
import json
import os
from pathlib import Path
import runpy
import time

from native_x11 import native_window, run_private


Device = runpy.run_path(str(Path(__file__).with_name("protocol-login-x11.py")))["Device"]


def exercise(binary, profile):
    mode = os.environ.get("NETCATTY_SERIAL_FORM", "edit")
    assert mode in ("edit", "modal", "connect")
    device = Device("serial", "form", {})
    path = device.host["serialConfig"]["path"]
    target = "Serial: " + Path(path).name
    device.host.update(hostname=path, label="Serial form fixture", backspaceBehavior="ctrl-h")
    device.host["serialConfig"].update(backspaceBehavior="default", fixtureMetadata="keep")
    vault = profile / "vault.json"
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [device.host] if mode == "edit" else [], "keys": [], "snippets": []}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "hotkeyScheme": "pc", "terminalSettings": {"startupCommandDelayMs": 0}}}))

    def saved_hosts():
        return json.loads(vault.read_text())["payload"]["hosts"]

    try:
        with native_window(binary) as ui:
            def bounds(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def press(role, name, scroll=True):
                def visible():
                    node = ui.find(role, name)
                    cancel = ui.find("button", "Cancel")
                    bottom = min(710, bounds(cancel).y - 12) if scroll and cancel else 710
                    if node:
                        box = bounds(node)
                        if box.width > 0 and box.height > 0 and box.y > 70 and box.y + box.height < bottom:
                            return box
                    if scroll:
                        direction = 4 if node and box.y < 70 else 5
                        ui.xdo("mousemove", "--window", ui.window, 1080 if mode == "edit" else 640,
                               515, "click", "--repeat", 2, "--delay", 30, direction)

                box = ui.wait(f"visible {name}", visible)
                x = box.x + box.width - 8 if role == "check box" else box.x + box.width // 2
                ui.click(x, box.y + box.height // 2)
                return box

            def checked(name):
                return ui.control("check box", name).get_state_set().contains(ui.atspi.StateType.CHECKED)

            def advanced():
                toggle = ui.control("button", "Advanced")
                assert not toggle.get_state_set().contains(ui.atspi.StateType.EXPANDED)
                return press("button", "Advanced")

            def edit():
                card = bounds(ui.control("button", device.host["label"]))
                ui.open_menu(card.x + card.width // 2, card.y + card.height // 2, "Edit")
                ui.click_control("menu item", "Edit")
                return advanced()

            ui.control("frame", "Vaults")
            if mode == "edit":
                advanced_box = edit()
                select_box = press("combo box", "Default (DEL, 0x7F)")
                press("list item", "Ctrl+H (BS, 0x08)", scroll=False)
                ui.control("combo box", "Ctrl+H (BS, 0x08)")
                for label in ("Byte-Oriented Backspace", "Force Local Echo", "Line Mode"):
                    press("check box", label)
                    ui.wait(f"{label} checked", lambda: checked(label))
                save = bounds(ui.control("button", "Save"))
                print("aside Advanced, Backspace and Save", [(b.width, b.height) for b in (advanced_box, select_box, save)], flush=True)
                ui.click_control("button", "Save")

                def persisted():
                    host = saved_hosts()[0]
                    config = host["serialConfig"]
                    if config.get("backspaceBehavior") == "ctrl-h" and config.get("lineMode"):
                        assert config["localEcho"] and config["byteOrientedBackspace"]
                        assert config["fixtureMetadata"] == "keep" and "backspaceBehavior" not in host
                        assert host["charset"] == "UTF-8"
                        return host

                written = ui.wait("saved serial options", persisted)
                edit()
                ui.control("combo box", "Ctrl+H (BS, 0x08)")
                assert all(checked(label) for label in ("Byte-Oriented Backspace", "Force Local Echo", "Line Mode"))
                press("check box", "Line Mode")
                ui.click_control("button", "Cancel")
                assert saved_hosts() == [written]
                ui.click_control("button", device.host["label"])
                ui.wait("startup reached the edited PTY", lambda: device.command in device.received)
            else:
                ui.click_control("button", "Serial")
                advanced()
                press("check box", "Line Mode")
                press("check box", "Save Configuration")
                ui.wait("Save Configuration checked", lambda: checked("Save Configuration"))
                ui.click_control("button", "Cancel")
                ui.click_control("button", "Serial")
                advanced_box = advanced()
                for name in ("Byte-Oriented Backspace", "Force Local Echo", "Line Mode", "Save Configuration"):
                    assert not checked(name)
                port = ui.control("entry", "/dev/cu.usbserial-0001 or COM3")
                press(port.get_role_name(), port.get_name())
                ui.type_text(path)
                press("check box", "Line Mode")
                ui.wait("Line Mode checked", lambda: checked("Line Mode"))
                if mode == "modal":
                    for name in ("Byte-Oriented Backspace", "Force Local Echo"):
                        press("check box", name)
                        ui.wait(f"{name} checked", lambda: checked(name))
                    press("check box", "Save Configuration")
                    press("entry", "e.g. Arduino Uno")
                    ui.type_text("Saved board")
                    label = "Connect & Save"
                else:
                    label = "Connect"
                action = bounds(ui.control("button", label))
                print("modal Advanced and connect action", [(b.width, b.height) for b in (advanced_box, action)], flush=True)
                ui.click_control("button", label)
                ui.wait("device-titled serial session", lambda: ui.find(None, target))
                if mode == "modal":
                    saved, = ui.wait("saved device entry", saved_hosts)
                    assert saved["label"] == "Saved board" and saved["charset"] == "UTF-8"
                    config = saved["serialConfig"]
                    assert config["path"] == path and config["lineMode"] and "backspaceBehavior" not in config
                    assert config["localEcho"] and config["byteOrientedBackspace"]
                    restore_path = profile / "session-restore.json"
                    restore = ui.wait("session restore snapshot", lambda: json.loads(restore_path.read_text()) if restore_path.exists() else None)
                    live = next(tab for tab in restore["tabs"] if tab["title"] == target)
                    assert live["hostId"] != saved["id"]
                    assert live["serialConfig"]["backspaceBehavior"] == "default"
                else:
                    assert not saved_hosts()

            ui.click(430, 320)
            time.sleep(.2)
            start = len(device.received)
            ui.type_text("formtest")
            time.sleep(.3)
            assert not device.received[start:], bytes(device.received[start:])
            ui.key("BackSpace")
            ui.key("Return")
            ui.wait("line editing applied to the real PTY", lambda: bytes(device.received[start:]) == b"formtes\r")
            print(mode, path, bytes(device.received[start:]).hex(), flush=True)
    finally:
        device.close()


if __name__ == "__main__":
    run_private(exercise, __doc__)
