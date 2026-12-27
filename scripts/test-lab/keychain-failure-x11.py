"""Retry transactions through an actual Keychain window and examine the disposable vault on disk."""
from contextlib import contextmanager
import json
import os
import subprocess
import time

from native_x11 import native_window, run_private


@contextmanager
def write_failure(profile):
    # Only the test profile's ordinary write lock becomes inaccessible. Reads and
    # the distinct credential lock still work, including the rollback on errors.
    lock = profile / "vault.lock"
    held = profile / "vault.lock.held"
    if lock.exists():
        lock.rename(held)
    lock.mkdir()
    try:
        yield
    finally:
        lock.rmdir()
        if held.exists():
            held.rename(lock)


def exercise(binary, profile):
    surface = os.getenv("NETCATTY_KEY_FAILURE", "import")
    remember = os.getenv("NETCATTY_GENERATE_REMEMBER", "0") == "1"
    assert surface in ("import", "generate", "identity", "edit", "reference", "certificate", "delete", "group")
    file = profile / "vault.json"
    priv = profile / "example"
    ca = profile / "ca"
    for item in (priv, ca):
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(item)], check=True)
    subprocess.run(["ssh-keygen", "-q", "-s", str(ca), "-I", "fixture", "-n", "fixture", str(priv) + ".pub"], check=True)
    material = priv.read_text().strip()
    public = priv.with_suffix(".pub").read_text().strip()
    certificate = (profile / "example-cert.pub").read_text().strip()
    original = {"id":"fixture-key", "label":"Existing key", "type":"ED25519", "source":"imported",
                "privateKey":material, "publicKey":public, "category":"key", "created":100, "order":7}
    if surface == "reference":
        original.update(source="reference", privateKey="", filePath=str(priv))
    seeded = surface in ("edit", "reference", "delete")
    payload = {"hosts":[], "keys":[original] if seeded else [], "snippets":[], "syncedAt":0}
    if surface == "delete":
        payload.update(hosts=[{"id":"host","label":"Owner","username":"fixture","hostname":"localhost","tags":[],"identityFileId":"fixture-key"}],
                       identities=[{"id":"identity","label":"Owner","username":"fixture","created":1,"authMethod":"key","keyId":"fixture-key"}])
    if surface == "group":
        payload.update(customGroups=["Profile"], groupConfigs=[{
            "path": "Profile", "vncConfig": {"enabled": True, "useHostCredentials": False}
        }], hosts=[{"id": "member", "label": "Profile member", "hostname": "localhost", "username": "",
                    "tags": [], "protocol": "local", "os": "linux", "group": "Profile"}])
    file.write_text(json.dumps({"schemaVersion":1, "payload":payload}))
    def saved(): return json.loads(file.read_text())["payload"]
    with native_window(binary) as ui:
        def field(name, value, role="entry"):
            node = ui.control(role, name)
            r = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(r.x + min(r.width // 2, 30), r.y + min(r.height // 2, 10))
            ui.key("ctrl+a")
            # Use the actual clipboard even for multiline OpenSSH text.
            subprocess.run(["xclip", "-selection", "clipboard", "-in"], input=value.encode(), check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            ui.key("ctrl+v")
        def text(name):
            return ui.atspi.Text.get_text(ui.control("entry", name), 0, -1)
        def menu(label):
            r = ui.control("button", "Existing key").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.open_menu(r.x + min(45, r.width // 2), r.y + r.height // 2, label)
            ui.click_control("menu item", label)
        def submit():
            # Certificate import also has a header button with the same label.
            matches = [n for n in ui.elements() if n.get_role_name() == "button" and n.get_name() == save_label]
            assert matches, save_label
            rects = [n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW) for n in matches]
            rect = max(rects, key=lambda r: r.y)
            ui.click(rect.x + min(50, rect.width // 2), rect.y + rect.height // 2)
        def write_error():
            return next((node for node in ui.elements()
                         if "open vault lock" in (node.get_name() or "").lower()), None)
        def remember_switch():
            return ui.control("toggle button", "Save passphrase")
        if surface == "group":
            group = ui.control("button", "Profile").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(group.x + group.width // 2, group.y + group.height // 2, 3)
            ui.click_control("menu item", "Edit")
            ui.click_control("radio button", "VNC")
        else:
            ui.click_control("button", "Keychain")
            ui.control("entry", "Search keys, certs, identities...")
        if surface == "group":
            name, save_label = "Username", "Save"
            field(name, "fixture-user")
            field("Password", "fixture-password", "password text")
        elif surface == "identity":
            ui.click_control("button", "New Identity")
            name, save_label = "e.g. Admin Identity", "Save Identity"
            field(name, "Draft")
            field("e.g. user", "fixture-user")
            field("Enter password", "fixture-password", "password text")
        elif surface in ("import", "generate"):
            if surface == "generate":
                ui.click_control("button", "New key options")
                ui.click_control("button", "Generate Key")
                save_label = "Generate & Save"
            else:
                ui.click_control("button", "New Key")
                save_label = "Save Key"
            name = "e.g. id_ed25519"
            field(name, "Draft")
            if surface == "import":
                field("-----BEGIN OPENSSH PRIVATE KEY-----", material)
            else:
                field("Optional passphrase", "fixture-password", "password text")
                switch = remember_switch()
                assert not switch.get_state_set().contains(ui.atspi.StateType.PRESSED)
                if remember:
                    bounds = switch.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
                    def checked():
                        switch.clear_cache()
                        return switch.get_state_set().contains(ui.atspi.StateType.PRESSED)
                    ui.wait("save passphrase became checked", checked)
        elif surface == "certificate":
            ui.click_control("button", "Import Certificate")
            name, save_label = "e.g. SSH User Cert", "Import Certificate"
            field(name, "Draft")
            field("ssh-ed25519-cert-v01@openssh.com AAAA...", certificate)
        elif surface == "delete":
            menu("Delete")
            ui.control("dialog", "Delete SSH Key")
            save_label = "Delete"
        else:
            menu("Edit")
            name, save_label = "Key label", "Save Changes"
            field(name, "Draft")
            if surface == "edit":
                assert text("-----BEGIN OPENSSH PRIVATE KEY-----").strip() == material
            else:
                assert ui.find("entry", "-----BEGIN OPENSSH PRIVATE KEY-----") is None
        before = saved()
        with write_failure(profile):
            submit()
            error = ui.wait("window reported the failed Vault write", write_error)
            component = error.get_component_iface()
            if component:
                bounds = component.get_extents(ui.atspi.CoordType.WINDOW)
                print(surface, "failure status", (bounds.width, bounds.height), flush=True)
            assert saved() == before
            if surface == "delete":
                ui.control("dialog", "Delete SSH Key")
            elif surface == "group":
                assert text(name) == "fixture-user"
                ui.click_control("button", "Show password")
                assert text("Password") == "fixture-password"
            else:
                assert text(name) == "Draft", f"{surface} lost its draft label"
                if surface == "import":
                    assert text("-----BEGIN OPENSSH PRIVATE KEY-----").strip() == material
                if surface == "identity":
                    assert text("e.g. user") == "fixture-user"
                    ui.click_control("button", "Show password")
                    assert text("Enter password") == "fixture-password"
        time.sleep(5.2)  # Wait for the transient error toast to stop covering the footer.
        submit()
        if surface == "delete":
            ui.wait("key removed after explicit retry", lambda: saved()["keys"] == [])
            assert not saved()["hosts"][0].get("identityFileId") and not saved()["identities"][0].get("keyId")
        elif surface in ("identity", "group"):
            records = ui.wait("retried protected identity", lambda: saved().get("identities"))
            assert len(records) == 1 and records[0].get("gpuiIdentityPassword") and not records[0].get("password")
            if surface == "group":
                assert saved()["groupConfigs"][0]["vncConfig"]["identityId"] == records[0]["id"]
        else:
            ui.wait("retried key stored", lambda: any(k["label"] == "Draft" for k in saved()["keys"]))
            key, = saved()["keys"]
            if surface in ("edit", "reference"):
                assert (key["id"], key.get("order"), key["source"]) == ("fixture-key", 7, original["source"])
                assert key["privateKey"] == original["privateKey"] and key["publicKey"] == public
            if surface == "reference":
                assert key["filePath"] == str(priv)
            if surface == "certificate":
                assert key["category"] == "certificate" and key["certificate"] == certificate
            if surface == "generate":
                assert key.get("savePassphrase") == remember and not key.get("passphrase")
                generated = profile / "generated"
                generated.write_text(key["privateKey"])
                generated.chmod(0o600)
                def unlock(passphrase):
                    return subprocess.run(["ssh-keygen", "-y", "-P", passphrase, "-f", str(generated)],
                                          capture_output=True, check=False).returncode == 0
                assert not unlock("") and unlock("fixture-password")
                ui.click_control("button", "New key options")
                ui.click_control("button", "Generate Key")
                assert not remember_switch().get_state_set().contains(ui.atspi.StateType.PRESSED)
                ui.key("Escape")
            if surface == "import":
                assert key["privateKey"] == material
                ui.click_control("button", "New Key")
                field(name, "Cancelled import")
                field("-----BEGIN OPENSSH PRIVATE KEY-----", material)
                with write_failure(profile):
                    submit()
                    ui.wait("window reported the cancelled import's write error", write_error)
                ui.key("Escape")
                ui.click_control("button","Notes")
                ui.click_control("button","New Note")
                ui.wait("unrelated note was committed", lambda: saved().get("notes"))
                assert [k["label"] for k in saved()["keys"]] == ["Draft"]
    with native_window(binary) as ui:
        ui.click_control("button", "Keychain")
        ui.control("entry", "Search keys, certs, identities...")
        if surface == "group":
            ui.control("button", "Profile VNC")
        elif surface == "identity":
            ui.click_control("button", "Draft")
            field("e.g. Admin Identity", "Updated metadata")
            ui.click_control("button", "Update Identity")
            ui.wait("cold-window metadata edit retained the password reference", lambda:
                    saved()["identities"][0]["label"] == "Updated metadata"
                    and saved()["identities"][0].get("gpuiIdentityPassword"))
        elif surface != "delete":
            ui.control("button", "Draft")
        else:
            assert not ui.find("button", "Existing key")
    print(surface, "failed write kept disk and draft; explicit retry persisted across a cold reopen", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
