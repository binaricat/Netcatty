"""Exercise tab navigation in the Vault host picker and the terminal Font sidebar on Linux."""
import json
import subprocess
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    host = {"id": "one", "label": "Keyboard host", "hostname": "127.0.0.1", "username": "test",
            "protocol": "ssh", "os": "linux", "tags": ["Work"]}
    key = profile / "temporary-key"
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(key)], check=True)
    identity = {"id": "key", "label": "Keyboard key", "type": "ED25519", "privateKey": key.read_text(),
                "publicKey": key.with_suffix(".pub").read_text(), "source": "generated", "category": "key", "created": 1}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host, {**host, "id": "two", "label": "Z other host", "tags": []}], "keys": [identity], "snippets": [
            {"id": "sample", "label": "Keyboard example", "command": "pwd"},
            {"id": "script", "label": "Z terminal script", "command": "void 0", "kind": "script", "language": "javascript"}], "syncedAt": 0}}))
    settings = profile / "settings.json"
    settings.write_text(json.dumps({"settings": {"followAppTerminalTheme": False}}))

    with native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.click(100, 252)  # Vault → Port Forwarding
        ui.control("entry", "Search...")
        time.sleep(.45)
        ui.click(280, 72)  # New Forwarding → Local Forwarding
        time.sleep(.45)
        ui.click(280, 118)

        def wizard_open():
            entry = ui.find("entry", "Search...")
            return entry and entry.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).width < 100

        ui.wait("forwarding wizard", wizard_open)
        ui.click(1110, 764)  # Skip wizard and use the form
        ui.control("button", "Select a host")
        ui.xdo("mousemove", "--window", ui.window, 1150, 550, "click", "--repeat", 12, "--delay", 35, 5)

        def visible_host_selector():
            button = ui.find("button", "Select a host")
            if button:
                bounds = button.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                return 100 < bounds.y < 720

        ui.wait("host selector inside scrolled forwarding form", visible_host_selector)
        ui.click_control("button", "Select a host")
        ui.control("list item", host["label"])
        def expect_state(role, label, state, expected=True):
            ui.wait(f"{label}: {state.value_nick}={expected}",
                    lambda: (node := ui.find(role, label)) and node.get_state_set().contains(state) == expected)

        def navigate_picker():
            # Select the search entry on the same toolbar as Tags, including the centered modal.
            tags = ui.control("button", "Tags").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            for node in ui.elements():
                if node.get_role_name() == "entry" and node.get_name() == "Search...":
                    bounds = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    if tags.y <= bounds.y < tags.y + tags.height:
                        break
            else:
                raise AssertionError("Picker search entry missing")
            ui.click(bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
            for button in ("Tags", "Sort hosts"):
                rect = ui.control("button", button).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                assert (rect.width, rect.height) == (32, 32), (button, rect)
                ui.key("Tab")
                expect_state("button", button, ui.atspi.StateType.FOCUSED)
                ui.key("Return")
                if button == "Tags":
                    ui.control("entry", "Search tags")
                    ui.key("Escape")
                    ui.wait("tag popover closed", lambda: not ui.find("entry", "Search tags"))
                    expect_state("button", button, ui.atspi.StateType.FOCUSED)
                else:
                    # The third 36px row in the sort popup is Z–A. Read the actual resulting order.
                    time.sleep(.3)
                    ui.click(rect.x + rect.width - 85, rect.y + rect.height + 103)
                    def reversed_rows():
                        rows = [n for n in ui.elements() if n.get_role_name() == "list item"]
                        ys = {n.get_name().removeprefix("Toggle "): n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).y for n in rows}
                        return set(ys) >= {host["label"], "Z other host"} and ys["Z other host"] < ys[host["label"]]
                    ui.wait("Z–A reordered both saved hosts", reversed_rows)
            # Re-enter from search after choosing a sort option with the mouse.
            ui.click(bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
            for button in ("Tags", "Sort hosts"):
                ui.key("Tab")
                expect_state("button", button, ui.atspi.StateType.FOCUSED)
            ui.key("Tab")
            # AccessKit reports the active descendant of this single list tab stop.
            def active_item(label):
                return any(node.get_role_name() == "list item" and node.get_name().removeprefix("Toggle ") == label
                           and node.get_state_set().contains(ui.atspi.StateType.FOCUSED) for node in ui.elements())
            ui.wait("Tab entered the sorted host list", lambda: active_item("Z other host"))
            ui.key("End")
            ui.wait("End focused the last saved host", lambda: active_item(host["label"]))

        navigate_picker()
        ui.key("Return")
        ui.wait("keyboard chose host and returned to forwarding form",
                lambda: ui.find("button", "Select a host") and not ui.find("list box", "Select Host"))
        print("Picker reached Tags, Sort hosts and Select Host in sequence; Enter selected the saved host.", flush=True)

        ui.click(100, 172)  # Vault → Keychain
        ui.control("entry", "Search keys, certs, identities...")
        ui.open_menu(350, 205, "Key Export")
        ui.click_control("menu item", "Key Export")
        ui.control("button", "Advanced")
        ui.click(1060, 244)  # Host field in key export
        ui.control("list item", host["label"])
        navigate_picker()
        ui.key("Return")
        ui.wait("key export host selected", lambda: ui.find("button", "Advanced") and not ui.find("list box", "Select Host"))
        print("Key Export selected the saved host with the same Tab sequence.", flush=True)

        ui.click(100, 292)  # Vault → Scripts
        ui.control("entry", "Search snippets...")
        ui.click(350, 208)  # Open the saved snippet editor
        ui.control("entry", "Snippet description")
        ui.click(1164, 604)  # Targets → Hosts
        item_name = "Toggle " + host["label"]
        ui.control("list item", item_name)
        navigate_picker()
        ui.key("space")
        expect_state("list item", item_name, ui.atspi.StateType.SELECTED)
        ui.key("space")
        expect_state("list item", item_name, ui.atspi.StateType.SELECTED, False)
        ui.key("Escape")
        print("The snippet multi-select picker reached the same controls; Space selected and cleared the saved host.", flush=True)

    with native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.control("button", "AI Assistant")
        ui.key("ctrl+shift+t")
        ui.wait("live local terminal", lambda: len(ui.pty_masters()) == 1)
        log = ui.control("toggle button", "Start session log").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        y = log.y + log.height // 2

        def theme_open():
            if not ui.find("button", "Custom"):
                ui.click(1260, y)  # More → Terminal Theme
                time.sleep(.25)
                ui.click(1170, y + 38)
                time.sleep(.25)
            return ui.find("button", "Custom")

        ui.wait("theme sidebar", theme_open)
        ui.click_control("button", "Font")
        # The font samples are also tab stops. Shift+Tab from the first top-bar button
        # returns to the last control in the Font sidebar.
        for _ in range(100):
            ui.key("Tab")
            time.sleep(.06)
            header = ui.find("button", "Expand host list")
            if header and header.get_state_set().contains(ui.atspi.StateType.FOCUSED):
                break
        else:
            raise AssertionError("Font panel never handed Tab to the top bar")
        ui.key("shift+Tab")
        def weight():
            return json.loads(settings.read_text())["settings"].get("terminalSettings", {}).get("fontWeight", 400)
        for target in (500, 600):
            for key in ("Return", "Down", "Return"):
                ui.key(key)
            ui.wait(f"font weight saved as {target}", lambda: weight() == target)
            ui.key("shift+Tab")
            ui.key("Tab")
        print("Forward and reverse Tab reached font weight; the private profile saved 500 and 600.", flush=True)

        log = ui.control("toggle button", "Start session log").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(log.x + 38, log.y + log.height // 2)  # Scripts & Snippets
        for y in (152, 184, 216):
            ui.click(1000, y, 3)
            time.sleep(.25)
            if ui.find("menu item", "Run on all tabs (sequential)"):
                break
            ui.key("Escape")
        else:
            raise AssertionError("The saved automation script's context menu did not open")
        ui.click_control("menu item", "Edit")
        ui.control("combo box", "Manual run")
        ui.click(936, 271)  # Targets → Hosts inside the script editor
        ui.control("dialog", "Add targets")
        navigate_picker()
        ui.key("space")
        expect_state("list item", item_name, ui.atspi.StateType.SELECTED)
        print("The terminal script editor's Add targets dialog supported Tab and keyboard selection.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "Usage: picker-tab-order-x11.py /absolute/path/to/netcatty-gpui")
