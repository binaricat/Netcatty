"""Edit persisted shortcut slots with physical settings-window keys across PC and Mac schemes."""
import json
import time


def check_extras(ui, bindings, click_scrolled, focus_main, check_key, store):
    settings_id = ui.window
    add = "Add shortcut (Quick Switch)"
    record = "Additional shortcut 1 (Quick Switch)"
    remove = "Remove shortcut 1 (Quick Switch)"

    def focus_settings():
        ui.window = settings_id
        ui.xdo("windowraise", settings_id, "windowfocus", "--sync", settings_id)

    def extras():
        return bindings().get("quick-switch", {}).get("extra", [])

    def slots(expected):
        ui.wait("persisted slots " + str(expected), lambda: extras() == expected)

    def listen(control, chord):
        focus_settings()
        click_scrolled(control)
        ui.key(chord)

    def dispatch(chord, want):
        focus_main()
        check_key(chord, want)
        focus_settings()

    def terminal_search(quick_wins):
        focus_main()
        ui.click_control("page tab", "Extra search terminal")
        ui.wait("live local terminal", lambda: bool(ui.pty_masters()))
        ui.click(410, 300)
        ui.key("ctrl+f")
        if quick_wins:
            ui.control("dialog", "Quick Switcher")
            assert not ui.find("entry", "Search...")
        else:
            ui.control("entry", "Search...")
            assert not ui.find("dialog", "Quick Switcher")
        ui.key("Escape")
        ui.key("ctrl+1")
        ui.control("frame", "Vaults")
        focus_settings()

    def scheme(current, target, keys):
        click_scrolled(current, role="combo box")
        for chord in keys:
            ui.key(chord)
        ui.key("Return")
        ui.wait("stored scheme " + target,
                lambda: json.loads(store.read_text())["settings"].get("hotkeyScheme") == target)

    click_scrolled("Reset All")
    ui.wait("clean original profile", lambda: not bindings())
    listen(add, "Escape")
    ui.key("F8")
    time.sleep(.25)
    assert not bindings()
    click_scrolled(add)
    ui.click(280, 54)
    ui.key("F8")
    time.sleep(.25)
    assert not bindings()
    click_scrolled(add)
    focus_main()
    ui.key("F6")
    focus_settings()
    ui.key("ctrl+shift+F9")
    f9 = {"pc": "Ctrl + Shift + F9"}
    slots([f9])
    listen(add, "ctrl+shift+F9")
    slots([f9, f9])
    dispatch("ctrl+shift+F9", True)
    listen(record, "ctrl+f")
    cf = {"pc": "Ctrl + F"}
    slots([cf, f9])
    dispatch("ctrl+f", True)
    terminal_search(True)

    scheme("PC (Ctrl)", "mac", ["Home"])
    listen(record, "ctrl+shift+F10")
    ui.wait("PC slot acquired its Mac field", lambda: extras() and "F10" in extras()[0].get("mac", ""))
    combined = {"pc": "Ctrl + F", "mac": extras()[0]["mac"]}
    slots([combined, f9])
    dispatch("ctrl+shift+F10", True)
    listen(record, "Escape")
    slots([combined, f9])
    click_scrolled(remove)
    slots([f9])
    dispatch("ctrl+shift+F10", False)
    scheme("Mac (Cmd)", "pc", ["Home", "Down"])
    dispatch("ctrl+f", False)
    terminal_search(False)
    dispatch("ctrl+shift+F9", True)
    click_scrolled(remove)
    slots([])
    ui.wait("last extra pruned empty override", lambda: "quick-switch" not in bindings())
    dispatch("ctrl+shift+F9", False)
    listen(add, "ctrl+j")
    slots([{"pc": "Ctrl + J"}])
    dispatch("ctrl+j", True)
    click_scrolled(remove)
    slots([])
    dispatch("ctrl+j", True)
    listen(add, "ctrl+shift+F11")
    slots([{"pc": "Ctrl + Shift + F11"}])
    print("Two duplicate slots, cross-scheme editing/removal, cancelled listening and main-window dispatch passed.", flush=True)
