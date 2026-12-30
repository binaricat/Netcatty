"""Verify no-device security-key enrollment in the native window with the real system ssh-keygen."""
import json
import os
import time
from pathlib import Path
import subprocess

from native_x11 import native_window, run_private


def exercise(binary, profile):
    vault = profile / "vault.json"
    vault.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [], "snippets": [], "keys": [], "syncedAt": 0,
    }}))
    trace = profile / "ssh-keygen.jsonl"
    os.environ["NETCATTY_FIDO_TRACE"] = str(trace)
    os.environ["NETCATTY_SSH_KEYGEN_PATH"] = str(Path(__file__).with_name("fido-keygen-trace.py"))
    with native_window(binary) as ui:
        for action in ["Keychain", "New key options", "Generate Key"]:
            ui.click_control("button", action)
        ui.click_control("entry", "e.g. id_ed25519")
        ui.type_text("Token fixture")
        def checked(name):
            return ui.control("toggle button", name).get_state_set().contains(ui.atspi.StateType.PRESSED)
        def saved_keys():
            return json.loads(vault.read_text())["payload"]["keys"]
        def waiting_error_toast():
            for node in ui.elements():
                if "device not found" not in (node.get_name() or "").lower():
                    continue
                component = node.get_component_iface()
                if component and component.get_extents(ui.atspi.CoordType.WINDOW).width == 384:
                    return True
            return False
        if os.environ.get("NETCATTY_FIDO_PENDING") == "1":
            ui.click_control("button", "ED25519-SK")
            ui.click_control("button", "Generate & Save")
            ui.wait("pending key enrollment", lambda: trace.with_suffix(".started").exists())
            ui.key("Escape")
            time.sleep(.2)
            assert ui.atspi.Text.get_text(ui.control("entry","e.g. id_ed25519"),0,-1) == "Token fixture"
            ui.click_control("button", "New Identity")
            fields = [("e.g. Admin Identity", "Separate identity"), ("e.g. user", "independent-user")]
            for name, value in fields:
                ui.click_control("entry", name)
                ui.type_text(value)
            trace.with_suffix(".release").touch()
            ui.wait("OpenSSH device not found", lambda: trace.exists() and json.loads(trace.read_text())["deviceMissing"])
            ui.wait("window received device error", waiting_error_toast)
            for name, value in fields:
                assert ui.atspi.Text.get_text(ui.control("entry", name), 0, -1) == value
            ui.wait("toast no longer covers the identity Save button", lambda: not waiting_error_toast())
            ui.click_control("button", "Save Identity")
            identity, = ui.wait("independent identity written", lambda: json.loads(vault.read_text())["payload"].get("identities"))
            assert identity["label"] == "Separate identity" and identity["username"] == "independent-user"
            assert not saved_keys()
            print("Pending enrollment kept its form on Escape, allowed a separate identity edit and committed only that identity.")
            return
        for index, (algorithm, options) in enumerate([
            ("ED25519-SK", []), ("ECDSA-SK", ["resident","verify-required"]),
        ]):
            ui.click_control("button", algorithm)
            if index == 0:
                for role, name in (("toggle button", "Resident key"), ("toggle button", "Verify required"),
                                   ("button", "Generate & Save")):
                    rect = ui.control(role, name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    print(name, (rect.width, rect.height), flush=True)
            if options:
                for label in ("Resident key", "Verify required"):
                    ui.click_control("toggle button", label)
                    ui.wait(label + " checked", lambda: checked(label))
            assert not ui.find("password text", "Optional passphrase")
            ui.click_control("button", "Generate & Save")
            ui.wait("new system ssh-keygen result", lambda: trace.exists() and len(trace.read_text().splitlines()) == index + 1)
            arg = json.loads(trace.read_text().splitlines()[-1])
            assert arg["deviceMissing"] and arg["exit"] != 0, arg
            assert (arg["algorithm"], arg["options"], arg["emptyPass"], arg["comment"]) == (algorithm.lower(),options,True,"Token fixture@netcatty"), arg
            ui.wait("visible FIDO device error", lambda: any(
                "device not found" in (n.get_name() or "").lower() for n in ui.elements()))
            assert ui.atspi.Text.get_text(ui.control("entry", "e.g. id_ed25519"), 0, -1) == "Token fixture"
            assert saved_keys() == []
            print(algorithm, options, "real system enrollment failed without a token, draft retained and no key saved", flush=True)
            ui.wait("FIDO error toast cleared from the footer", lambda: not waiting_error_toast())
        ui.key("Escape")
        for action in ["New key options", "Generate Key"]:
            ui.click_control("button", action)
        ui.control("password text", "Optional passphrase")
        ui.click_control("button","ED25519-SK")
        assert not checked("Resident key") and not checked("Verify required")
        for algorithm, size_label, size in (("RSA", "2048 bits", 2048), ("ECDSA", "P-384", 384)):
            ui.click_control("button", algorithm)
            ui.click_control("button", size_label)
            ui.click_control("entry", "e.g. id_ed25519")
            ui.key("ctrl+a")
            label = algorithm + " size fixture"
            ui.type_text(label)
            ui.click_control("button", "Generate & Save")
            saved = ui.wait("generated key stored", lambda: next((k for k in saved_keys() if k["label"] == label), None))
            public_file = profile / (algorithm + ".pub")
            public_file.write_text(saved["publicKey"] + "\n")
            inspected = subprocess.check_output(["ssh-keygen", "-l", "-f", str(public_file)], text=True)
            assert saved["type"] == algorithm and int(inspected.split()[0]) == saved["keySize"] == size
            print(algorithm, size, "bits matched the actual generated public key and Vault metadata", flush=True)
            if algorithm == "RSA":
                for action in ("New key options", "Generate Key"):
                    ui.click_control("button", action)
    with native_window(binary) as ui:
        ui.click_control("button", "Keychain")
        assert not ui.find("button", "Token fixture")
        assert {k["label"] for k in saved_keys()} == {"RSA size fixture", "ECDSA size fixture"}


if __name__ == "__main__":
    run_private(exercise, __doc__)
