"""Save and remove the first login in a partial Vault using the real Keychain or VNC group form."""
import json
import os

from native_x11 import native_window, run_private


def exercise(binary, profile):
    surface = os.environ.get("NETCATTY_FIRST_IDENTITY", "peer")
    assert surface in ("keychain", "peer", "group")
    file = profile / "vault.json"
    payload = {"hosts": [], "keys": [], "snippets": [], "syncedAt": 0}
    if surface == "group":
        payload.update(customGroups=["Profile"], groupConfigs=[{
            "path": "Profile", "vncConfig": {"enabled": True, "useHostCredentials": False}
        }], hosts=[{"id":"member", "label":"Profile member", "hostname":"localhost", "username":"",
                    "tags":[], "protocol":"local", "os":"linux", "group":"Profile"}])
    file.write_text(json.dumps({"schemaVersion": 1, "payload": payload}))

    def saved():
        return json.loads(file.read_text())["payload"]

    def bounds(ui, role, name):
        return ui.control(role, name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

    def click(ui, role, name, button=1):
        rect = bounds(ui, role, name)
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2, button)

    def enter(ui, role, name, value):
        click(ui, role, name)
        ui.type_text(value)

    def measure(ui, role, name):
        rect = bounds(ui, role, name)
        print(surface, name, (rect.width, rect.height), flush=True)

    def keychain(ui):
        ui.click_control("button", "Keychain")
        ui.control("entry", "Search keys, certs, identities...")

    with native_window(binary) as ui:
        ui.control("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
        if surface == "group":
            click(ui, "button", "Profile", 3)
            ui.click_control("menu item", "Edit")
            ui.click_control("radio button", "VNC")
            enter(ui, "entry", "Username", "identity-test-user")
            enter(ui, "password text", "Password", "loopback-test-only")
            measure(ui, "button", "Save")
            ui.click_control("button", "Save")
        else:
            keychain(ui)
            measure(ui, "button", "New Identity")
            ui.click_control("button", "New Identity")
            ui.click_control("button", "Save Identity")
            ui.control("entry", "e.g. Admin Identity")
            assert "identities" not in saved()
            enter(ui, "entry", "e.g. Admin Identity", "Identity storage proof")
            enter(ui, "entry", "e.g. user", "identity-test-user")
            enter(ui, "password text", "Enter password", "loopback-test-only")
            measure(ui, "button", "Save Identity")
            if surface == "peer":
                with native_window(binary) as peer:
                    peer.control("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
                    peer.click_control("button", "Notes")
                    peer.click_control("button", "New Note")
                    peer.wait("second window saved its note", lambda: saved().get("notes"))
                    assert "identities" not in saved()
                    ui.xdo("windowraise", ui.window, "windowfocus", "--sync", ui.window)
                    ui.click_control("button", "Save Identity")
                    ui.wait("identity Save closed the first window's form", lambda: not ui.find("entry", "e.g. Admin Identity"))
            else:
                ui.click_control("button", "Save Identity")
        rows = ui.wait("created identity on disk", lambda: saved().get("identities"))
        assert len(rows) == 1
        identity = rows[0]
        assert identity["username"] == "identity-test-user"
        assert identity.get("gpuiIdentityPassword") is True and not identity.get("password")
        if surface == "group":
            assert identity["id"] == saved()["groupConfigs"][0]["vncConfig"]["identityId"]
            keychain(ui)
        if surface == "peer":
            assert len(saved()["notes"]) == 1
        # Open the first and only row, and check its real saved credentials.
        click(ui, "button", identity["label"])
        user = ui.control("entry", "e.g. user")
        assert ui.atspi.Text.get_text(user, 0, -1) == identity["username"]
        ui.click_control("button", "Show password")
        password = ui.control("entry", "Enter password")
        assert ui.atspi.Text.get_text(password, 0, -1) == "loopback-test-only"
        updated_label = "Edited first login"
        click(ui, "entry", "e.g. Admin Identity")
        ui.key("ctrl+a")
        ui.type_text(updated_label)
        enter(ui, "entry", "Optional domain (e.g. CORP)", "CORP")
        ui.click_control("button", "Update Identity")
        ui.wait("updated label and domain on the same stored identity", lambda:
                saved()["identities"][0]["id"] == identity["id"]
                and saved()["identities"][0]["label"] == updated_label
                and saved()["identities"][0].get("domain") == "CORP")
    with native_window(binary) as ui:
        ui.control("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
        keychain(ui)
        # The UI test executable uses one in-memory secret store per process.
        # The new process can verify the durable reference, metadata and card.
        reopened = saved()["identities"][0]
        assert reopened["id"] == identity["id"] and reopened["domain"] == "CORP"
        assert reopened.get("gpuiIdentityPassword") is True and not reopened.get("password")
        click(ui, "button", updated_label, 3)
        ui.click_control("menu item", "Delete")
        measure(ui, "dialog", "Delete Identity")
        ui.click_control("button", "Delete")
        ui.wait("confirmed deletion wrote an explicit empty array", lambda: saved().get("identities") == [])
    with native_window(binary) as ui:
        ui.control("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
        keychain(ui)
        assert saved()["identities"] == []
        if surface == "peer":
            assert len(saved()["notes"]) == 1
    print(surface, "saved a protected login, reopened it in Keychain, removed it and cold-reopened the empty collection", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
