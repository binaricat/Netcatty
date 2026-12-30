"""Exercise nested host selects with AccessKit enabled and check saved values."""
import json
import time
from native_x11 import native_window, run_private


def exercise(binary, profile):
    vault = profile / "vault.json"
    host = {"id": "ssh", "label": "SSH fixture", "hostname": "localhost", "protocol": "ssh",
            "username": "fixture", "tags": [], "os": "linux"}
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "customGroups": ["Nested"],
        "groupConfigs": [{"path": "Nested", "username": "fixture", "backspaceBehavior": "ctrl-h"}],
        "syncedAt": 0}}))

    def payload():
        return json.loads(vault.read_text())["payload"]

    with native_window(binary) as ui:
        def rect(node):
            return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

        def click(node, button=1):
            r = rect(node)
            ui.click(r.x + r.width // 2, r.y + r.height // 2, button)

        def edit(name):
            click(ui.control("button", name), 3)
            ui.click_control("menu item", "Edit")

        def options():
            return [n for n in ui.elements() if n.get_role_name() == "list item"]

        def selected(node):
            return node.get_state_set().contains(ui.atspi.StateType.SELECTED)

        def expect_focused(name):
            def focused():
                n = ui.find("list item", name)
                return n and n.get_state_set().contains(ui.atspi.StateType.FOCUSED)
            ui.wait("actual option focus on " + name, focused)

        def group_trigger():
            ui.control("separator", "Resize panel width")
            time.sleep(.3)
            ui.xdo("mousemove", "--window", ui.window, 1060, 620, "click", "--repeat", 75, "--delay", 12, 5)
            time.sleep(.18)
            ui.xdo("click", "--repeat", 10, "--delay", 25, 4)
            time.sleep(.25)
            advanced = next(n for n in ui.elements() if n.get_role_name() == "button"
                            and n.get_name().startswith("Advanced algorithm"))
            y = rect(advanced).y - 253
            return (952, y)

        for before, after, arrow, value in [
                ("^H (0x08)", "Default", "Up", None),
                ("Default", "^H (0x08)", "Down", "ctrl-h")]:
            edit("Nested")
            trigger = group_trigger()
            ui.click(*trigger)
            ui.wait("Backspace options", lambda:
                    {n.get_name() for n in options()} == {"Default", "^H (0x08)"})
            assert selected(ui.control("list item", before))
            expect_focused(before)
            # Moving past either endpoint must retain it when Enter commits.
            ui.key("Down" if arrow == "Up" else "Up")
            expect_focused(before)
            ui.key("Return")
            ui.wait("endpoint committed", lambda: not options())
            ui.click(*trigger)
            expect_focused(before)
            ui.key("Home")
            expect_focused("Default")
            ui.key("End")
            expect_focused("^H (0x08)")
            for chord in ("Tab", "shift+Tab"):
                ui.key(chord)
                expect_focused("^H (0x08)")
            ui.key("Home" if before == "Default" else "End")
            expect_focused(before)
            ui.key(arrow)
            expect_focused(after)
            assert selected(ui.control("list item", before))
            ui.key("Escape")
            ui.wait("Escape dismissed list", lambda: not options())
            ui.click(*trigger)
            assert selected(ui.control("list item", before))
            ui.key(arrow)
            ui.key("Return")
            ui.wait("keyboard choice dismissed list", lambda: not options())
            ui.click(*trigger)
            assert selected(ui.control("list item", after))
            ui.key("Escape")
            ui.wait("list closed before save", lambda: not options())
            ui.click(1070, 767)
            ui.wait("group saved and form closed", lambda:
                    payload()["groupConfigs"][0].get("backspaceBehavior") == value
                    and not ui.find("separator", "Resize panel width"))
            print("Group Backspace", before, "to", after, "persisted", value, flush=True)

        edit("SSH fixture")
        ui.wait("host form", lambda: ui.find("button", "Test Connection"))
        ui.xdo("mousemove", "--window", ui.window, 1070, 640, "click", "--repeat", 3, "--delay", 35, 5)
        time.sleep(.2)
        login_hint = next(n for n in ui.elements() if n.get_role_name() == "button"
                          and n.get_name().startswith("Try the SSH agent"))
        ui.click(1180, rect(login_hint).y + 10)
        ui.wait("host login options", lambda: any(n.get_name() == "Password only" for n in options()))
        assert {n.get_name() for n in options()} == {"Automatic","Password only","Key","Certificate"}
        expect_focused("Automatic")
        ui.key("Down")
        expect_focused("Password only")
        ui.key("Return")
        ui.wait("password login selected", lambda: not options())
        ui.xdo("mousemove", "--window", ui.window, 1060, 620, "click", "--repeat", 100, "--delay", 10, 5)
        time.sleep(.25)
        hint = ui.control("button", "This command will be executed automatically after SSH connection is established.")
        ui.click(1085, rect(hint).y - 189)
        ui.wait("Proxy panel", lambda: not ui.find("button", "Test Connection"))
        ui.click(1050, 180)
        ui.wait("proxy source options", lambda: any(n.get_name() == "Custom proxy" for n in options()))
        assert {n.get_name() for n in options()} == {"Direct (no proxy)", "Custom proxy"}
        expect_focused("Custom proxy")
        ui.key("Up")
        expect_focused("Direct (no proxy)")
        ui.key("Return")
        ui.wait("direct proxy selected", lambda: not options())
        edge = rect(ui.control("separator", "Resize panel width")).x + 4
        ui.click(edge + 32, 74)
        ui.control("button", "Test Connection")
        ui.click(1070, 767)
        ui.wait("host and proxy both saved", lambda: payload()["hosts"][0].get("authMethod") == "password"
                and payload()["hosts"][0].get("directProxy") is True)
        print("SSH login Password only and proxy Direct persisted on host ssh", flush=True)


if __name__ == "__main__":
    run_private(exercise, "select-focus-x11.py BINARY")
