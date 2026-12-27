"""Verify localized confirmation button names and their real effects on Vault records."""
import json
from native_x11 import native_window, run_private


def exercise(binary, profile):
    vault = profile / "vault.json"
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": [], "snippets": [], "syncedAt": 0,
        "keys": [{"id":"key", "label":"Window key", "type":"ED25519", "privateKey":"fixture",
                  "source":"imported", "category":"key", "created":1}],
        "proxyProfiles": [{"id":"proxy", "label":"Window proxy", "createdAt":1,
                           "config":{"type":"socks5", "host":"127.0.0.1", "port":1080}}]}}))

    def ids(field):
        return [row["id"] for row in json.loads(vault.read_text())["payload"][field]]

    with native_window(binary) as ui:
        ui.control("frame", "Vaults")
        for nav_y, row_y, field, original in ((176, 199, "keys", "key"), (220, 157, "proxyProfiles", "proxy")):
            ui.click(90, nav_y)
            for name in ("Cancel", "Delete"):
                ui.open_menu(360, row_y, "Delete")
                ui.click_control("menu item", "Delete")
                ui.control("dialog", "Delete SSH Key" if field == "keys" else "Delete Proxy Profile")
                ui.control("button", "Delete")
                ui.click_control("button", name)
                ui.wait("confirmation dismissed", lambda: ui.find("button", "Cancel") is None)
                ui.wait("saved " + field, lambda: ids(field) == ([original] if name == "Cancel" else []))
            print(field, "Cancel preserved the record; Delete removed its ID.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "confirm-actions-x11.py BINARY")
