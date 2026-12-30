"""Verify Quick Connect focus, protocol fields and a real OpenSSH login."""
from pathlib import Path
from runpy import run_path
import json
import time
from native_x11 import native_window, run_private


def exercise(binary, profile):
    lab = Path(__file__).resolve().parent
    ssh = run_path(str(lab / "remote-copy-x11.py"))
    observe = run_path(str(lab / "force-prompt-line-x11.py"))["observe"]
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "terminalSettings": {
            "verifyHostKeys": False, "rightClickBehavior": "select-word", "copyOnSelect": True,
        },
    }}))
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [], "keys": [], "snippets": [], "syncedAt": 0,
        "identities": [{"id": "spare", "label": "Spare identity", "username": "spare",
                        "authMethod": "password", "created": 1}],
    }}))
    with ssh["openssh"]() as (container, port, _, password):
        with native_window(binary) as ui:
            target = f"ssh -p {port} nctclone@127.0.0.1"
            title = f"Connect to 127.0.0.1:{port}"

            def focus(name):
                ui.control("button", name)
                for _ in range(18):
                    try:
                        if any(node.get_role_name() == "button" and node.get_name() == name
                               and node.get_state_set().contains(ui.atspi.StateType.FOCUSED)
                               for node in ui.elements()):
                            return
                    except ui.glib.Error:
                        continue
                    ui.key("Tab")
                    time.sleep(0.06)
                raise AssertionError(f"Tab did not reach {name}")

            def field_with(value):
                return next((
                    node for node in ui.elements() if node.get_role_name() == "entry"
                    and node.get_text_iface() and ui.atspi.Text.get_text(node, 0, -1) == value
                ), None)

            def click_port():
                field = ui.wait("original port remains in the configuration", lambda: field_with(str(port)))
                rect = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(rect.x + 6, rect.y + rect.height / 2)

            ui.control("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(target)
            ui.wait("quick target typed", lambda: ui.atspi.Text.get_text(search, 0, -1) == target)
            ui.key("Return")
            dialog = ui.control("dialog", title)
            rect = dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            assert rect.width == 560, rect
            ui.click_control("button", "Choose a saved identity")
            ui.control("button", "Spare identity · spare")
            ui.key("Escape")
            ui.wait("identity choices closed", lambda: not ui.find("button", "Spare identity · spare"))
            ui.control("dialog", title)
            click_port()
            ui.key("Escape")
            ui.control("dialog", title)
            focus("RDP")
            ui.key("Return")
            time.sleep(0.15)
            focus("VNC")
            ui.key("space")
            time.sleep(0.15)
            focus("Continue")
            ui.key("Return")
            ui.control(None, "Password (optional)")
            ui.key("Escape")
            ui.control("dialog", title)
            focus("Back")
            ui.key("Return")
            focus("SSH")
            ui.key("Return")
            click_port()
            ui.click(45, rect.y + 3)
            ui.control("dialog", title)
            click_port()
            ui.key("Return")
            ui.wait("pre-filled username", lambda: field_with("nctclone"))
            ui.click_control("button", "Continue")
            ui.control(None, "Password (optional)")
            ui.type_text(password)
            ui.click_control("button", "Continue & Save")
            ui.control("menu item", "Continue & Save")
            ui.key("Escape")
            ui.wait("save choices closed", lambda: not ui.find("menu item", "Continue & Save"))
            ui.control("dialog", title)
            ui.click_control("button", "Continue")
            ui.wait("real SSH password accepted", lambda: "Accepted password for nctclone" in
                    ssh["docker"]("exec", container, "cat", "/tmp/remote-copy-sshd.log"))
            ui.wait("SSH terminal accepts input", lambda: (
                (button := ui.find("button", "Disconnect")) is not None and
                button.get_state_set().contains(ui.atspi.StateType.ENABLED)
            ))
            observe(ui, "real SSH prompt rendered", lambda rows: rows and rows[-1].endswith(("$", "#")))
            ui.type_text("echo reachable >/tmp/quick-connect-stage")
            ui.key("Return")
            ui.wait("new terminal accepted a command", lambda: ssh["docker"](
                "exec", container, "sh", "-c", "test ! -f /tmp/quick-connect-stage || cat /tmp/quick-connect-stage"
            ) == "reachable")
            print("Quick Connect keyboard focus, dialog width, Escape and a real SSH login passed.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
