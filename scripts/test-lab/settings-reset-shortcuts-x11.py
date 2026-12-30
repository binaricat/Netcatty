"""Recheck Reset All on a secondary binding from an existing Netcatty profile."""
import json
import os
import subprocess
import time

from native_x11 import native_window, run_private


def verify_scheme(binary, profile, scheme_name):
    extra_editor = os.environ.get("NETCATTY_EXTRA_EDITOR") == "1"
    if extra_editor:
        tab = {"tabId": "extra-search", "title": "Extra search terminal", "protocol": "local",
               "address": "localhost", "localShell": "/bin/bash"}
        (profile / "session-restore.json").write_text(json.dumps(
            {"tabs": [tab], "activeTabId": "vault", "workspaces": {}, "savedAtMs": 0}))
    store = profile / "settings.json"
    store.write_text(json.dumps({"settings": {"hotkeyScheme": scheme_name, "customKeyBindings": {
        "quick-switch": {"pc": "Ctrl + Shift + F8", "mac": "Ctrl + Shift + F8",
                         "extra": [{"pc": "Ctrl + Shift + F9", "mac": "Ctrl + Shift + F9"}]},
        "search-terminal": {"pc": "Disabled", "mac": "Disabled"},
    }}}))
    def bindings():
        return json.loads(store.read_text())["settings"].get("customKeyBindings", {})
    with native_window(binary) as ui:
        search_name = "Find a host or ssh user@hostname / ssh -p 2222 user@hostname..."
        main = ui.window
        def focus_main():
            ui.window = main
            ui.xdo("windowraise",main,"windowfocus","--sync",main)
            ui.click_control("entry", search_name)
            time.sleep(.3)
        def check_key(key, want):
            ui.key(key)
            if want:
                ui.control("dialog", "Quick Switcher")
                ui.key("Escape")
                ui.wait("Quick Switch closed", lambda: not ui.find("dialog","Quick Switcher"))
            else:
                time.sleep(.45)
                assert not ui.find("dialog","Quick Switcher"), key
            print("main", key, "opened" if want else "inactive", flush=True)
        def ids():
            return subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid",
                                   str(ui.process.pid), "--name", "^netcatty Settings$"],
                                  capture_output=True, text=True).stdout.splitlines()
        def open_shortcuts():
            # The search result opens the page with the scheme selector at a repeatable position.
            ui.key("Escape")
            ui.click_control("button", "Open Settings")
            ui.window = ui.wait("Settings window", lambda: next(iter(ids()), None))
            ui.xdo("windowraise",ui.window,"windowfocus","--sync",ui.window)
            ui.control("frame","netcatty Settings")
            ui.click(83,84)
            field = ui.control("entry","Search settings…")
            ui.type_text("Custom Shortcuts")
            ui.wait("Custom Shortcuts search", lambda: ui.atspi.Text.get_text(field,0,-1)=="Custom Shortcuts")
            ui.key("Return")
            scheme = ui.control("combo box", "Mac (Cmd)" if scheme_name == "mac" else "PC (Ctrl)")
            return scheme.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

        def click_scrolled(label, role="button"):
            geometry = dict(line.split("=", 1) for line in
                            ui.xdo("getwindowgeometry", "--shell", ui.window).splitlines())
            height = int(geometry["HEIGHT"])

            def visible():
                node = ui.control(role, label)
                rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                if rect.width and 120 < rect.y and rect.y + rect.height < height - 8:
                    return rect
                direction = 5 if rect.y + rect.height >= height - 8 else 4
                ui.xdo("mousemove", "--window", ui.window, int(geometry["WIDTH"]) - 85,
                       height // 2, "click", "--repeat", 6, "--delay", 30, direction)

            rect = ui.wait(f"{label} visible in settings", visible)
            ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)
            print(label, (rect.width, rect.height), flush=True)

        ui.control("entry",search_name)
        focus_main()
        check_key("ctrl+shift+F9",True)
        focus_main()
        open_shortcuts()
        settings = ui.window
        if extra_editor:
            from settings_extra_keys import check_extras
            check_extras(ui, bindings, click_scrolled, focus_main, check_key, store)
        else:
            other_scheme = "pc" if scheme_name == "mac" else "mac"
            click_scrolled("Reset to default (Quick Switch)")
            ui.wait("active primary cleared", lambda: scheme_name not in bindings()["quick-switch"])
            assert bindings()["quick-switch"] == {other_scheme: "Ctrl + Shift + F8",
                                                   "extra": [{"pc": "Ctrl + Shift + F9", "mac": "Ctrl + Shift + F9"}]}
            focus_main()
            check_key("ctrl+shift+F8", False)
            check_key("ctrl+shift+F9", True)
            check_key("super+j" if scheme_name == "mac" else "ctrl+j", True)
            ui.window = settings
            ui.xdo("windowraise", settings, "windowfocus", "--sync", settings)
            click_scrolled("Reset to default (Open Terminal Search)")
            ui.wait("active disabled shortcut reset", lambda: bindings()["search-terminal"] == {other_scheme: "Disabled"})
            click_scrolled("Reset All")
            ui.wait("all shortcut overrides cleared", lambda: not bindings())
            print("Reset All stored",bindings(),flush=True)
            assert bindings() == {}
            focus_main()
            assert ids() == [settings]
            check_key("ctrl+shift+F9",False)
            check_key("ctrl+shift+F8",False)
            check_key("super+j" if scheme_name == "mac" else "ctrl+j",True)
            ui.window=settings;ui.xdo("windowraise",settings,"windowfocus","--sync",settings)
            ui.request_close();ui.wait("Settings closed",lambda:not ids())
            focus_main();open_shortcuts()
            print("reopened Settings stores",bindings(),flush=True)
            assert bindings() == {}
    with native_window(binary) as restarted:
        restarted.control("entry", search_name)
        restarted.click_control("entry", search_name)
        if extra_editor:
            restarted.key("ctrl+shift+F11")
            restarted.control("dialog", "Quick Switcher")
            assert bindings()["quick-switch"]["extra"] == [{"pc": "Ctrl + Shift + F11"}]
            print("Newly recorded extra survived a process restart", flush=True)
            return
        restarted.key("ctrl+shift+F9")
        time.sleep(.4)
        assert not restarted.find("dialog", "Quick Switcher")
        restarted.key("super+j" if scheme_name == "mac" else "ctrl+j")
        restarted.control("dialog", "Quick Switcher")
        assert bindings() == {}
        print(scheme_name, "fresh process loaded only defaults", flush=True)


def verify(binary, profile):
    for scheme_name in (("pc",) if os.environ.get("NETCATTY_EXTRA_EDITOR") == "1" else ("pc", "mac")):
        case = profile / scheme_name
        case.mkdir()
        os.environ["NETCATTY_UI_TEST_PROFILE"] = str(case)
        verify_scheme(binary, case, scheme_name)


if __name__ == "__main__":
    run_private(verify, __doc__)
