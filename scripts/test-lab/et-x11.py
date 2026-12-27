"""Check saved ET sessions and edited/deleted host copies using a real Linux PTY."""

import base64
import hashlib
import json
import os
from pathlib import Path
import sys
import time

from et_loopback import docker, official_client, reference, service
from native_x11 import native_window, run_private

ROUTES = ("primary", "edited", "default", "different-ssh")


class Endpoint:
    def __init__(self, cid, home):
        self.cid = cid
        self.home = home

    def read(self, name):
        return docker("exec", self.cid, "sh", "-c", 'test ! -e "$1" || cat "$1"', "_", name)

    def counts(self):
        counts = {}
        for name in ROUTES:
            path = self.home / (name + ".count")
            counts[name] = int(path.read_text()) if path.exists() else 0
        return counts

    def auth(self):
        return self.read("/tmp/et-sshd").count("Accepted password for etlab")

    def shell(self):
        return self.read("/tmp/et-shell-ready")

    def report(self, ui, label):
        target = "/tmp/netcatty-et-" + label
        ui.click(870, 390)
        # Submit once. Reading a partially written report must not trigger another command.
        ui.type_text("{ echo $$; tty; id -un; echo " + label + "; } >>" + target)
        ui.key("Return")

        def finished():
            lines = self.read(target).splitlines()
            return lines if lines[-1:] == [label] else None

        proof = ui.wait(label + " command on remote ET shell", finished)
        assert len(proof) == 4 and proof[2:] == ["etlab", label] and proof[1].startswith("/dev/pts/"), proof
        return tuple(proof[:2])


def credentials(ui, password):
    ui.click_control(None, "Enter password")
    ui.type_text(password)
    ui.key("Return")
    ui.wait("credential prompt dismissed", lambda: ui.find(None, "Enter password") is None)


def connected(ui):
    def available():
        items = [
            n
            for n in ui.elements()
            if n.get_role_name() == "button" and n.get_name() in ("Reconnect", "Disconnect")
        ]
        return len(items) == 2 and all(n.get_state_set().contains(ui.atspi.StateType.ENABLED) for n in items)

    ui.wait("ET terminal ready for input", available)


def seed(profile, host, *, active):
    vault = profile / "vault.json"
    vault.write_text(
        json.dumps(
            {"schemaVersion": 1, "payload": {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}
        )
    )
    archive = profile / "session-restore.json"
    layout = {
        "tabs": [
            {
                "tabId": "etcase",
                "title": "ET loopback",
                "protocol": "et",
                "hostId": "etcase",
                "address": "etlab@127.0.0.1",
                "selectedPort": host["etPort"],
            }
        ],
        "activeTabId": active,
        "savedAtMs": 0,
    }
    archive.write_text(json.dumps(layout))
    prefs = {
        "systemPrefs": {"restorePreviousSession": True},
        "terminalSettings": {"verifyHostKeys": False},
        "showSftpTab": False,
        "hotkeyScheme": "pc",
    }
    settings = profile / "settings.json"
    settings.write_text(json.dumps({"settings": prefs}))
    return vault, archive, layout, settings, prefs


def close(ui):
    ui.request_close()
    ui.process.wait(timeout=10)


def cold(binary, profile):
    with service(check_copy=True) as (cid, host, home, drop):
        endpoint = Endpoint(cid, home)
        vault, archive, layout, settings, prefs = seed(profile, host, active="vault")
        prefs["systemPrefs"]["restorePreviousSession"] = False
        settings.write_text(json.dumps({"settings": prefs}))

        def idle(ui):
            time.sleep(0.8)
            assert not any(endpoint.counts().values()) and "Connection from" not in endpoint.read(
                "/tmp/et-sshd"
            )

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            idle(ui)
            close(ui)
        phrase = "et-fixture-unlock"
        salt = os.urandom(32)
        key = hashlib.pbkdf2_hmac("sha256", phrase.encode(), salt, 10000)
        verifier = {
            "saltB64": base64.b64encode(salt).decode(),
            "iterations": 10000,
            "verificationHashB64": base64.b64encode(hashlib.sha256(key).digest()).decode(),
        }
        prefs["systemPrefs"]["restorePreviousSession"] = True
        prefs["appLockEnabled"] = True
        settings.write_text(json.dumps({"settings": prefs, "appLockVerifier": verifier}))
        archive.write_text(json.dumps(layout))
        with native_window(binary) as ui:
            ui.control("password text", "Enter password to unlock")
            idle(ui)
            ui.type_text(phrase)
            ui.key("Return")
            ui.control("frame", "Vaults")
            ui.wait("background ET shell after unlock", endpoint.shell)
            assert json.loads(archive.read_text())["activeTabId"] == "vault"
            ui.click_control("page tab", "ET loopback")
            connected(ui)
            first = endpoint.report(ui, "connected")
            before = endpoint.counts()["primary"]
            auth = endpoint.auth()
            drop()
            ui.wait(
                "new socket to the same ET service after network loss",
                lambda: endpoint.counts()["primary"] > before,
            )
            assert endpoint.report(ui, "resumed") == first and endpoint.auth() == auth
            print("ET resumed after TCP loss on the same remote shell and TTY", first, flush=True)
            close(ui)

        saved = json.loads(archive.read_text())
        target = {"hostname": host["hostname"], "username": host["username"], "port": host["port"]}
        pane = next(iter(saved["workspaces"]["etcase"]["panes"].values()))
        assert (
            saved["tabs"][0]["networkTarget"] == pane["networkTarget"] == target
            and host["password"] not in archive.read_text()
        )
        saved["activeTabId"] = "vault"
        archive.write_text(json.dumps(saved))
        data = json.loads(vault.read_text())
        data["payload"]["hosts"] = []
        vault.write_text(json.dumps(data))
        prefs["appLockEnabled"] = False
        settings.write_text(json.dumps({"settings": prefs}))
        previous = endpoint.shell()
        auth = endpoint.auth()
        routes = endpoint.counts()
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.click_control("page tab", "ET loopback")
            ui.control(None, "Enter password")
            assert endpoint.auth() == auth
            credentials(ui, host["password"])
            ui.wait(
                "orphaned ET session on default 2022",
                lambda: endpoint.counts()["default"] > routes["default"] and endpoint.shell() != previous,
            )
            connected(ui)
            child = endpoint.report(ui, "orphaned")
            assert endpoint.counts()["primary"] == routes["primary"]
            print(
                "Reopened ET without a Vault record. One entered login reached the archived SSH port and ET 2022",
                child,
                flush=True,
            )
            close(ui)
        assert host["password"] not in archive.read_text() and host["password"] not in vault.read_text()


def copy_tabs(binary, profile):
    with service(check_copy=True) as (cid, host, home, _):
        endpoint = Endpoint(cid, home)
        vault, _, _, _, _ = seed(profile, host, active="etcase")
        ports = json.loads((home / "ports.json").read_text())
        with native_window(binary) as ui:
            ui.control("toggle button", "Compose Bar")
            ui.wait("restored source ET shell", endpoint.shell)
            connected(ui)
            seen = [endpoint.report(ui, "source")]

            def menu(item):
                ui.click(152, 22)
                ui.control("toggle button", "Compose Bar")
                ui.open_menu(152, 22, item)
                ui.click_control("menu item", item)

            def bounds(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            menu("Edit host")
            footer = bounds(ui.control("button", "Test Connection"))

            def set_port(label, old, new):
                def matching_field():
                    for node in ui.elements():
                        if node.get_role_name() == "entry" and ui.atspi.Text.get_text(node, 0, -1) == str(old):
                            return node

                field = ui.wait("current port value " + label, matching_field)

                def visible():
                    rect = bounds(field)
                    if rect.x > 0 and 100 < rect.y < 690:
                        return rect
                    distance = abs(rect.y - 400)
                    steps = max(1, min(10, distance // 130))
                    ui.xdo("mousemove", "--window", ui.window, footer.x, 560, "click",
                           "--repeat", steps, "--delay", 22, 5 if rect.y >= 690 else 4)

                rect = ui.wait("visible port field " + label, visible)
                ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)
                ui.key("ctrl+a")
                ui.type_text(str(new))
                ui.wait("updated port " + label, lambda: ui.atspi.Text.get_text(field, 0, -1) == str(new))

            set_port("22", host["port"], ports["altssh"])
            set_port("2022", host["etPort"], ports["second"])
            ui.click(footer.x + footer.width + 18, footer.y + footer.height / 2)

            def edited():
                row = json.loads(vault.read_text())["payload"]["hosts"][0]
                return (row["port"], row["etPort"]) == (ports["altssh"], ports["second"])

            ui.wait("both edited ports persisted", edited)

            for mode in ("edited", "deleted"):
                if mode == "deleted":
                    ui.click(16, 22)
                    ui.control("frame", "Vaults")
                    ui.open_menu(440, 220, "Delete")
                    ui.click_control("menu item", "Delete")
                    dialog = ui.wait(
                        "Delete Host confirmation",
                        lambda: next(
                            (
                                n
                                for n in ui.elements()
                                if n.get_role_name() == "dialog" and "Delete Host" in n.get_name()
                            ),
                            None,
                        ),
                    )
                    rect = bounds(dialog)
                    ui.click(rect.x + rect.width - 42, rect.y + rect.height - 35)
                    ui.wait(
                        "removed ET profile", lambda: not json.loads(vault.read_text())["payload"]["hosts"]
                    )

                previous, auth, before = endpoint.shell(), endpoint.auth(), endpoint.counts()
                menu("Copy Tab")
                route = "edited" if mode == "edited" else "default"
                if mode == "deleted":
                    ui.control(None, "Enter password")
                    assert endpoint.auth() == auth and endpoint.shell() == previous
                    credentials(ui, host["password"])
                ui.wait(
                    "new ET shell on " + route,
                    lambda: endpoint.counts()[route] > before[route] and endpoint.shell() != previous,
                )
                connected(ui)
                clone = endpoint.report(ui, mode)
                assert all(clone[0] != pid and clone[1] != tty for pid, tty in seen)
                seen.append(clone)
                counts = endpoint.counts()
                assert {key: counts[key] for key in ROUTES if key != route} == {
                    key: before[key] for key in ROUTES if key != route
                }
                print(
                    mode,
                    "ET copied through the original SSH port and the expected ET service",
                    route,
                    clone,
                    flush=True,
                )
            close(ui)


def exercise(binary, profile):
    os.environ["PATH"] = str(official_client().parent) + os.pathsep + os.environ["PATH"]
    if os.environ.get("NETCATTY_TEST_ET_COPY") == "1":
        copy_tabs(binary, profile)
    else:
        cold(binary, profile)


if __name__ == "__main__":
    if len(sys.argv) >= 2 and sys.argv[1] == "--copy":
        os.environ["NETCATTY_TEST_ET_COPY"] = "1"
        sys.argv.pop(1)
    if len(sys.argv) == 3 and sys.argv[1] == "--reference":
        source = Path(sys.argv[2]).resolve(strict=True)
        copy = os.environ.get("NETCATTY_TEST_ET_COPY") == "1"
        reference(source, copy=copy)
        if not copy:
            reference(source, copy=False, deleted=True)
    else:
        run_private(exercise, "et-x11.py [--copy] BINARY or [--copy] --reference ELECTRON_CHECKOUT")
