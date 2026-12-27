"""Verify native menu focus and navigation against a live loopback Telnet terminal.

Run python3 scripts/test-lab/context-menu-keyboard-x11.py target/debug/netcatty-gpui
with the native_x11.py dependencies and a build with --features ui-tests.
"""
from contextlib import closing
import json
from pathlib import Path
import runpy

from native_x11 import native_window, run_private


lab = Path(__file__).resolve().parent
Device = runpy.run_path(str(lab / "protocol-login-x11.py"))["Device"]
open_host = runpy.run_path(str(lab / "session-cwd-x11.py"))["open_host"]


def exercise(binary, profile):
    with closing(Device("telnet", "menu-test", {})) as peer:
        peer.host.pop("startupCommand")
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [peer.host], "snippets": [], "syncedAt": 0,
            "keys": [{"id": "key", "label": "Window key", "type": "ED25519", "privateKey": "fixture",
                      "source": "imported", "category": "key", "created": 1}],
            "proxyProfiles": [{"id": "proxy", "label": "Window proxy", "createdAt": 1,
                               "config": {"type": "socks5", "host": "127.0.0.1", "port": 1080}}],
        }}))
        with native_window(binary) as ui:
            def focused(role, name):
                return any(el.get_role_name() == role and el.get_name() == name and
                           el.get_state_set().contains(ui.atspi.StateType.FOCUSED) for el in ui.elements())

            def expect(role, name):
                ui.wait(f"focus on {role} {name}", lambda: focused(role, name))

            def dismiss():
                ui.key("Escape")
                ui.wait("menu dismissed", lambda: not ui.find("menu", ""))

            def terminal_text(text):
                ui.type_text(text)
                ui.key("Return")
                ui.wait(f"peer received {text}", lambda: text.encode() + b"\r\n" in peer.received)

            ui.control("frame", "Vaults")
            # The default Vault navigation starts Hosts, Keychain, Proxies. Each card
            # has one fixture row and shares its page's existing dismissal backdrop.
            for nav_y, row_y, item in ((176, 199, "Key Export"), (220, 157, "Edit")):
                ui.click(90, nav_y)
                ui.open_menu(360, row_y, item)
                ui.key("Down")
                expect("menu item", item)
                dismiss()
            print("Keychain and proxy menus focused the first enabled item and closed with Escape.", flush=True)
            open_host(ui, peer.label)
            ui.wait("real Telnet socket", peer.ready.is_set)
            ui.click(640, 400)
            terminal_text("before")
            mark = len(peer.received)
            ui.open_menu(153, 22, "Reconnect")
            for name in ("Copy Tab", "Copy Tab to New Window", "Duplicate Session"):
                row = ui.control("menu item", name)
                rect = row.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                assert rect.height == 32, (name, rect.height)
            ui.key("Down")
            expect("menu item", "Copy Tab")
            ui.key("End")
            expect("menu item", "Close All")
            ui.key("Up")
            expect("menu item", "Close")  # The three bulk-close actions are disabled for a lone tab.
            ui.key("Tab")
            expect("menu item", "Close")
            ui.key("Home")
            expect("menu item", "Copy Tab")
            ui.type_text("dup")
            expect("menu item", "Duplicate Session")
            dismiss()
            ui.type_text("neutral")
            ui.click(640, 400)
            terminal_text("restored")
            assert peer.received[mark:] == b"restored\r\n", bytes(peer.received[mark:])
            print("Pointer tab menu skipped disabled actions and returned focus to the shell.", flush=True)

            for opener in ("mouse", "keyboard"):
                mark = len(peer.received)
                if opener == "mouse":
                    ui.click(640, 410, 3)
                    ui.control("menu item", "Paste")
                    ui.key("Down")
                else:
                    ui.key("shift+F10")
                expect("menu item", "Paste")
                ui.key("Down")
                expect("menu item", "Select All")
                dismiss()
                terminal_text(opener)
                assert peer.received[mark:] == opener.encode() + b"\r\n", bytes(peer.received[mark:])
                print("Canvas menu opened by", opener, "and the peer received only the post-dismissal line.", flush=True)

            mark = len(peer.received)
            toolbar = ui.control("button", "More actions").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.open_menu(toolbar.x + toolbar.width // 2, toolbar.y + toolbar.height // 2, "Keyword Highlight")
            ui.key("Down")
            expect("menu item", "Keyword Highlight")
            ui.key("ctrl+c")
            dismiss()
            terminal_text("toolbar")
            assert peer.received[mark:] == b"toolbar\r\n", bytes(peer.received[mark:])
            print("Terminal toolbar customization retained Ctrl+C and restored live input.", flush=True)

            ui.click_control("button", "Expand host list")
            ui.click(830, 410)
            mark = len(peer.received)
            # One ungrouped saved host directly under the 36px toolbar.
            ui.open_menu(95, 85, "Connect")
            ui.key("Down")
            expect("menu item", "Connect")
            dismiss()
            terminal_text("sidebar")
            assert peer.received[mark:] == b"sidebar\r\n", bytes(peer.received[mark:])
            mark = len(peer.received)
            ui.click(55, 54, 3)
            ui.wait("toolbar customization menu", lambda: ui.find("menu", ""))
            ui.key("Down")
            def current_item():
                return next((el.get_name() for el in ui.elements() if el.get_role_name() == "menu item"
                             and el.get_state_set().contains(ui.atspi.StateType.FOCUSED)), None)
            trigger = ui.wait("first toolbar submenu", current_item)
            ui.key("Right")
            ui.wait("first item in submenu", lambda: current_item() not in (None, trigger))
            ui.key("Left")
            expect("menu item", trigger)
            dismiss()
            terminal_text("back")
            assert peer.received[mark:] == b"back\r\n", bytes(peer.received[mark:])
            print("Sidebar and nested toolbar menus consumed their own keys and restored the terminal.", flush=True)

            # This button, a descendant of the draggable tab, is the native tab stop in Chromium.
            close = ui.control("button", "Close session")
            assert close.get_component_iface().grab_focus()
            expect("button", "Close session")
            for key in ("shift+F10", "Menu"):
                ui.key(key)
                expect("menu item", "Copy Tab")
                dismiss()
                expect("button", "Close session")

            mark = len(peer.received)
            tab = ui.control("page tab", peer.label).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.open_menu(tab.x + 20, tab.y + 14, "Reconnect")
            ui.type_text("conv")
            expect("menu item", "Convert to Workspace")
            ui.key("space")
            ui.wait("conversion closed the menu", lambda: not ui.find("menu", ""))
            ui.open_menu(tab.x + 20, tab.y + 14, "Add Session to Workspace")
            ui.type_text("add")
            expect("menu item", "Add Session to Workspace")
            ui.key("Return")
            ui.wait("workspace picker owns keyboard focus", lambda: any(el.get_role_name() == "entry" and
                    el.get_state_set().contains(ui.atspi.StateType.FOCUSED) for el in ui.elements()))
            assert not peer.received[mark:], bytes(peer.received[mark:])
            print("Both keyboard context-menu triggers restored the opener and Add Session focused the picker.", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
