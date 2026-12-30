"""Compare keyboard and top-bar Settings ownership before and after its source window closes."""
import json
import os
import subprocess
import time

from native_x11 import native_window, run_private


def verify_case(binary, profile, close_primary):
    tab = {"tabId": "primary-local", "title": "Primary shell", "protocol": "local",
           "address": "localhost", "localShell": "/bin/bash"}
    (profile / "session-restore.json").write_text(json.dumps({
        "tabs": [tab], "activeTabId": "primary-local", "workspaces": {}, "savedAtMs": 0}))
    open_settings = {"extra": [{"pc": "F9"}]}
    if not close_primary:
        open_settings["pc"] = "F10"
    store = profile / "settings.json"
    store.write_text(json.dumps({"settings": {
        "hotkeyScheme": "pc", "customKeyBindings": {"open-settings": open_settings},
    }}))
    with native_window(binary) as ui:
        main = ui.window
        ui.wait("original Bash PTY", lambda: len(ui.pty_masters()) == 1)

        def xids(title=".*"):
            process = subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid",
                                      str(ui.process.pid), "--name", title], capture_output=True, text=True)
            return process.stdout.split()

        def focus(window):
            ui.window = window
            ui.xdo("windowraise", window, "windowfocus", "--sync", window)

        def settings():
            return xids("^netcatty Settings$")

        def peer_gear(peer):
            focus(peer)
            ui.key("ctrl+1")
            ui.wait("peer Vault", lambda: ui.xdo("getwindowname", peer) == "Vaults")

            def peer_settings_button():
                for node in ui.elements():
                    if node.get_name() != "Open Settings" or node.get_role_name() != "button":
                        continue
                    frame = node.get_parent()
                    while frame and frame.get_role_name() != "frame":
                        frame = frame.get_parent()
                    if frame and frame.get_name() == "Vaults":
                        return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            button = ui.wait("peer Settings button in Vault", peer_settings_button)
            assert (button.width, button.height) == (28, 28)
            ui.click(button.x + button.width // 2, button.y + button.height // 2)

        def settings_reopened(expected):
            actual = ui.wait("visible Settings after opening", lambda: settings())
            time.sleep(.4)
            assert settings() == [expected], (expected, actual, settings())
            ui.wait("Settings receives input focus", lambda: ui.xdo("getwindowfocus") == expected)

        ui.click(410, 330)
        if not close_primary:
            ui.key("ctrl+comma")
            time.sleep(.35)
            assert not settings(), "A replaced default chord should be inactive"
        ui.key("ctrl+comma" if close_primary else "F10")
        first = ui.wait("original Settings", lambda: next(iter(settings()), None))
        geometry = ui.xdo("getwindowgeometry", "--shell", first).splitlines()
        assert "WIDTH=980" in geometry and "HEIGHT=720" in geometry, geometry
        focus(main)
        tab = ui.control("page tab", "Primary shell").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.open_menu(tab.x + 12, tab.y + tab.height // 2, "Copy Tab to New Window")
        ui.click_control("menu item", "Copy Tab to New Window")
        peer = ui.wait("independent full window", lambda: next((x for x in xids() if x not in (main, first)), None))
        ui.wait("independent Bash PTY", lambda: len(ui.pty_masters()) == 2)
        focus(peer)
        ui.click(410, 330)
        ui.key("F9")
        settings_reopened(first)
        focus(peer)
        ui.key("ctrl+1")
        ui.wait("peer Vault", lambda: ui.xdo("getwindowname", peer) == "Vaults")
        ui.click_control("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
        ui.key("F9")
        time.sleep(.35)
        assert ui.xdo("getwindowfocus") == peer, "The focused Vault field should keep its input"
        peer_gear(peer)
        settings_reopened(first)
        print("Global Settings XID", first, "after source shortcut, peer terminal chord and peer toolbar", flush=True)
        closing = main if close_primary else peer
        survivor = peer if close_primary else main
        focus(closing)
        ui.request_close()
        ui.wait("one live PTY after the selected window closes",
                lambda: closing not in xids() and survivor in xids() and len(ui.pty_masters()) == 1)
        if close_primary:
            ui.wait("Settings hidden when the primary closes", lambda: not settings())
            peer_gear(peer)
            opened = ui.wait("surviving peer reopened Settings", lambda: settings())
            assert len(opened) == 1, opened
            active = opened[0]
        else:
            assert settings() == [first]
            active = first
        focus(active)
        ui.control("frame", "netcatty Settings")
        ui.click_control("button", "Search settings…")
        search = ui.control("entry", "Search settings…")
        ui.type_text("Custom Shortcuts")
        ui.wait("Settings accepts input after source closed", lambda: ui.atspi.Text.get_text(search, 0, -1) == "Custom Shortcuts")
        ui.key("Return")
        ui.click_control("combo box", "PC (Ctrl)")
        ui.key("Home")
        ui.key("Return")
        ui.wait("Settings after close saved Mac scheme", lambda:
                json.loads(store.read_text())["settings"]["hotkeyScheme"] == "mac")
        print("Closed", "primary" if close_primary else "secondary",
              "surviving session", survivor, "saved scheme from Settings", active, flush=True)


def verify(binary, profile):
    # GPUI requests activation through EWMH. Xvfb alone cannot receive that request.
    manager = subprocess.Popen(["xfwm4", "--compositor=off", "--sm-client-disable"])
    try:
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            check = subprocess.run(["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"],
                                   capture_output=True, text=True, check=True)
            if "window id #" in check.stdout:
                break
            assert manager.poll() is None, "xfwm4 exited during startup"
            time.sleep(.05)
        else:
            raise AssertionError("xfwm4 did not claim X11 window management")
        for label in ("primary", "secondary"):
            case = profile / label
            case.mkdir()
            os.environ["NETCATTY_UI_TEST_PROFILE"] = str(case)
            verify_case(binary, case, close_primary=label == "primary")
    finally:
        manager.terminate()
        manager.wait(timeout=5)


if __name__ == "__main__":
    run_private(verify, __doc__)
