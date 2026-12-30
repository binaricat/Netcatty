"""Check how SSH, companion Telnet and group editors mount their nested panels."""
import json
import time

from native_x11 import native_window, run_private


WIDTH_KEY = "netcatty_vault_host_panel_width_v1"
NOTES_HINT = "Supports Markdown. Do not store passwords or private keys here."
STARTUP_HINT = "This command will be executed automatically after SSH connection is established."


def exercise(binary, profile):
    host = {"id": "ssh", "label": "SSH settings", "hostname": "localhost", "protocol": "ssh",
            "username": "test", "tags": [], "os": "linux", "telnetEnabled": True, "telnetPort": 23}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "customGroups": ["Nested"],
        "groupConfigs": [{"path": "Nested", "username": "fixture"}], "syncedAt": 0}}))
    settings = profile / "settings.json"

    def saved():
        return json.loads(settings.read_text()).get("localUi", {}).get(WIDTH_KEY)

    for scope, initial in [("SSH", None), ("Group", None), ("Telnet", None), ("Group", 440), ("Telnet", 440)]:
        local = {} if initial is None else {WIDTH_KEY: initial}
        settings.write_text(json.dumps({"settings": {}, "localUi": local}))
        with native_window(binary) as ui:
            def rect(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def click(node, button=1):
                r = rect(node)
                ui.click(r.x + r.width // 2, r.y + r.height // 2, button)

            def edge():
                r = rect(ui.control("separator", "Resize panel width"))
                return r.x + r.width // 2

            def width():
                # The 1280px window has a 10px right inset around the Vault.
                return 1280 - 10 - edge()

            def scroll_bottom():
                ui.xdo("mousemove", "--window", ui.window, 1060, 620, "click", "--repeat", 100, "--delay", 10, 5)
                time.sleep(.2)

            def drag(delta):
                x = edge()
                before = saved()
                ui.xdo("mousemove", "--window", ui.window, x, 410, "mousedown", 1,
                       "mousemove", "--window", ui.window, x - delta, 410)
                ui.wait("drag previews requested width", lambda: edge() == x - delta)
                assert saved() == before
                ui.xdo("mouseup", 1)
                ui.wait("released width saved", lambda: saved() == width())

            def visible_hint(name):
                n = ui.find("button", name)
                return rect(n) if n and 100 < rect(n).y < 465 else None

            def open_theme():
                # Notes immediately precedes Appearance on both protocol tabs.
                for _ in range(90):
                    hint = visible_hint(NOTES_HINT)
                    if hint:
                        ui.click(1020, hint.y + 195)
                        return
                    ui.xdo("click", 4)
                    time.sleep(.10)
                raise AssertionError("Notes before Appearance did not scroll into view")

            def group_env():
                ui.xdo("click", "--repeat", 10, "--delay", 25, 4)
                time.sleep(.3)
                advanced = next(n for n in ui.elements()
                                if n.get_role_name() == "button" and n.get_name().startswith("Advanced algorithm"))
                ui.click(952, rect(advanced).y - 189)
                ui.control("entry", "KEY")
                ui.control("entry", "VALUE")

            row = "Nested" if scope == "Group" else "SSH settings"
            click(ui.control("button", row), 3)
            ui.click_control("menu item", "Edit")
            ui.wait("mounted parent width", lambda: width() == (initial or 420))
            if scope == "Telnet":
                click(ui.control("radio button", "Telnet"))
            actions = {"SSH": ["Chain", "Proxy", "Env", "Theme"],
                       "Group": ["Env"], "Telnet": ["Theme"]}[scope]
            for current in ([None, 440] if scope == "SSH" else [initial]):
                for name in actions:
                    scroll_bottom()
                    if scope == "Group":
                        group_env()
                    elif name == "Theme":
                        open_theme()
                    else:
                        startup = rect(ui.control("button", STARTUP_HINT))
                        # Three link rows immediately precede Startup Command.
                        ui.click(1085, startup.y - {"Chain": 302, "Proxy": 189, "Env": 79}[name])
                    if name == "Env":
                        ui.control("entry", "KEY")
                    elif name == "Chain":
                        ui.control("entry", "bastion@jump.example.com:22")
                    else:
                        ui.wait("parent protocol tabs unmounted", lambda: not ui.find("radio button", "Telnet"))
                    ui.wait("nested width", lambda: width() == (current or 380))
                    assert saved() == current
                    if scope == "SSH" and current == 440 and name == "Theme":
                        drag(20)
                    child_width = width()
                    ui.click(edge() + 32, 74)
                    if scope == "Group":
                        ui.wait("group environment editor unmounted", lambda: not ui.find("entry", "KEY"))
                    else:
                        ui.control("radio button", "Telnet")
                    ui.wait("parent width reloaded", lambda: width() == (saved() or 420))
                    print(scope, name, "child", current or 380, "released", child_width,
                          "returned parent", width(), "saved", saved(), flush=True)
                if scope == "SSH" and current is None:
                    drag(20)
            if scope == "SSH":
                ui.xdo("mousemove", "--window", ui.window, 1060, 620, "click", "--repeat", 70, "--delay", 10, 4)
                group = ui.control("entry", "Parent Group")
                click(group)
                ui.type_text("NestedFixture")
                ui.key("Down")
                ui.key("Return")
                ui.wait("group created by the parent form", lambda:
                        "NestedFixture" in json.loads((profile / "vault.json").read_text())["payload"].get("customGroups", []))
                assert ui.find("button", "Test Connection") and width() == 460
                print("Inline Create Group kept the current 460px host form", flush=True)


if __name__ == "__main__":
    run_private(exercise, "nested-editor-width-x11.py BINARY")
