"""Check which group a real Vault editor updates after browsing or opening another editor."""
import json
from native_x11 import native_window, run_private


def exercise(binary, profile):
    path = profile / "vault.json"
    settings = profile / "settings.json"

    def saved():
        return json.loads(path.read_text())["payload"]

    def seed(mode):
        groups = ["A-only", "B-only"]
        hosts = [
            {"id": name, "label": name + " member", "hostname": "localhost", "username": "",
             "tags": [], "os": "linux", "protocol": "local", "group": name}
            for name in groups
        ]
        path.write_text(json.dumps({"schemaVersion": 1, "payload": {
            "customGroups": groups, "hosts": hosts, "syncedAt": 0}}))
        settings.write_text(json.dumps({"settings": {}, "localUi": {"netcatty_vault_hosts_view_mode_v1": mode}}))

    for mode in ("grid", "list", "tree"):
        seed(mode)
        with native_window(binary) as ui:
            def extents(n):
                return n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def field(value):
                return next((n for n in ui.elements() if n.get_role_name() == "entry"
                             and ui.atspi.Text.get_text(n, 0, -1) == value), None)

            def edit(group, new_name, pencil):
                r = extents(ui.control("button", group))
                if pencil:
                    right_inset = 28 if mode == "grid" else 20
                    ui.click(r.x + r.width - right_inset, r.y + r.height // 2)
                else:
                    ui.click(r.x + r.width // 2, r.y + r.height // 2, 3)
                    ui.click_control("menu item", "Edit")
                n = ui.wait(f"{group} name in editor", lambda: field(group))
                r = extents(n)
                ui.click(r.x + r.width // 2, r.y + r.height // 2)
                ui.key("ctrl+a")
                ui.type_text(new_name)
                ui.wait(f"{group} edited name", lambda: field(new_name))

            def save(expected):
                ui.click(1070, 767)
                ui.wait(f"original group updated to {expected}",
                        lambda: set(saved()["customGroups"]) == set(expected.values()))
                assert {h["id"]: h["group"] for h in saved()["hosts"]} == expected
                print(mode, "stored groups and members", expected, flush=True)

            actual_height = extents(ui.control("button", "A-only")).height
            assert actual_height == {"grid": 68, "list": 56, "tree": 28}[mode], (mode, actual_height)
            edit("A-only", "A-renamed", pencil=False)
            # Merely opening group settings leaves the current Vault root visible.
            r = extents(ui.control("button", "B-only"))
            ui.xdo("mousemove", "--window", ui.window, r.x + r.width // 2, r.y + r.height // 2,
                   "click", *(("--repeat", 2, "--delay", 60) if mode != "tree" else ()), 1)
            ui.wait("B folder open", lambda: ui.find("button", "B-only member"))
            if mode != "tree":
                ui.wait("A card is outside the browsed B group", lambda: not ui.find("button", "A-only"))
            assert field("A-renamed")
            save({"A-only": "A-renamed", "B-only": "B-only"})
            if mode != "tree":
                ui.click(90, 132)
            edit("A-renamed", "discarded", pencil=True)
            edit("B-only", "B-renamed", pencil=True)
            save({"A-only": "A-renamed", "B-only": "B-renamed"})
            edit("A-renamed", "A-final", pencil=True)
            r = extents(ui.control("button", "B-renamed"))
            ui.click(r.x + r.width // 2, r.y + r.height // 2, 3)
            ui.click_control("menu item", "Rename")
            n = ui.wait("B rename field", lambda: field("B-renamed"))
            r = extents(n)
            ui.click(r.x + r.width // 2, r.y + r.height // 2)
            ui.key("ctrl+a")
            ui.type_text("B-other")
            ui.key("Return")
            ui.wait("renamed B on disk", lambda: "B-other" in saved()["customGroups"])
            assert field("A-final"), "Renaming a different group discarded A's open settings"
            save({"A-only": "A-final", "B-only": "B-other"})


if __name__ == "__main__":
    run_private(exercise, "group-save-target-x11.py BINARY")
