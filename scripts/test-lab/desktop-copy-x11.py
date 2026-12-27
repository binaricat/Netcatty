"""Exercise desktop tab copies over real connections to a local VNC or RDP test server."""

from contextlib import contextmanager
import json
import os
from pathlib import Path
import select
import socket
import socketserver
import struct
import subprocess
import threading
import time

from native_x11 import native_window, run_private


@contextmanager
def service_relay(destination):
    sockets = []

    class Relay(socketserver.BaseRequestHandler):
        def handle(self):
            with socket.create_connection(("127.0.0.1", destination), timeout=8) as backend:
                counters = {"open": True, "client": 0, "server": 0, "keys": []}
                tail = b""
                sockets.append(counters)
                front = self.request
                try:
                    while True:
                        for src in select.select([front, backend], [], [], 15)[0]:
                            data = src.recv(65536)
                            if not data:
                                return
                            (backend if src == front else front).sendall(data)
                            counters["client" if src == front else "server"] += len(data)
                            if src == front:
                                stream = tail + data
                                for key in ("a", "b"):
                                    if struct.pack("!BBHI", 4, 1, 0, ord(key)) in stream:
                                        counters["keys"].append(key)
                                tail = stream[-7:]
                except OSError:
                    pass
                finally:
                    counters["open"] = False

    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Relay) as server:
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield server.server_address[1], sockets
        finally:
            server.shutdown()


def edit_saved_port(ui, profile, proto, port, latest_port, source_sockets, copies, password):
    ui.open_menu(153, 22, "Edit host")
    ui.click_control("menu item", "Edit host")

    def port_editor():
        return next(
            (
                n
                for n in ui.elements()
                if n.get_role_name() == "entry"
                and n.get_text_iface()
                and ui.atspi.Text.get_text(n, 0, -1) == str(port)
            ),
            None,
        )

    field = ui.wait("saved desktop port field", port_editor)
    bounds = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(bounds.x + 8, bounds.y + bounds.height // 2)
    ui.key("ctrl+a")
    ui.type_text(str(latest_port))
    ui.click(1068, 770)

    def catalog():
        return json.loads((profile / "vault.json").read_text())["payload"]["hosts"][0]

    ui.wait(
        "saved new desktop endpoint",
        lambda: catalog().get(proto + "Config", {}).get("port") == latest_port,
    )
    assert len(source_sockets) == 1 and source_sockets[0]["open"] and not copies
    if os.environ.get("NETCATTY_DESKTOP_KEYRING") == "1":
        credential = subprocess.check_output(
            [
                "secret-tool",
                "lookup",
                "service",
                "netcatty-gpui",
                "username",
                "host:password:desktop",
            ],
            text=True,
            timeout=5,
        ).rstrip("\n")
        assert credential == password and not catalog().get("password")
    print(
        "Edited and saved new port while original socket stayed connected",
        flush=True,
    )


def delete_saved_vnc_host(reopened, profile, source_sockets, copies):
    reopened.click(16, 22)
    reopened.control("frame", "Vaults")
    reopened.open_menu(440, 220, "Delete")
    reopened.click_control("menu item", "Delete")
    dialog = reopened.wait(
        "delete saved desktop confirmation",
        lambda: next(
            (
                n
                for n in reopened.elements()
                if n.get_role_name() == "dialog" and "Delete Host" in n.get_name()
            ),
            None,
        ),
    )
    bounds = dialog.get_component_iface().get_extents(reopened.atspi.CoordType.WINDOW)
    reopened.click(bounds.x + bounds.width - 42, bounds.y + bounds.height - 35)
    reopened.wait(
        "desktop catalog entry removed",
        lambda: not json.loads((profile / "vault.json").read_text())["payload"]["hosts"],
    )
    reopened.open_menu(303, 22, "Copy Tab")
    reopened.click_control("menu item", "Copy Tab")
    reopened.wait(
        "deleted host clone contacts original endpoint without old password",
        lambda: (
            len(source_sockets) == 2
            and not source_sockets[-1]["open"]
            and source_sockets[-1]["server"] > 15
        ),
    )
    assert source_sockets[-1]["server"] < 1500, source_sockets[-1]
    assert copies[-1]["open"]
    print(
        "Removed Vault host; copy contacts original port without reusing old credentials",
        flush=True,
    )


def exercise(binary, profile):
    if os.environ.get("NETCATTY_DESKTOP_KEYRING") == "1":
        from desktop_copy_keyring import isolated_keyring

        os.environ.pop("NETCATTY_UI_TEST_PROFILE", None)
        production = Path(os.environ["XDG_DATA_HOME"]) / "netcatty-gpui"
        production.mkdir(mode=0o700, exist_ok=True)
        with isolated_keyring():
            return exercise_profile(binary, production)
    return exercise_profile(binary, profile)


def exercise_profile(binary, profile):
    if os.environ.get("NETCATTY_DESKTOP_SSH_TUNNEL") == "1":
        from desktop_tunnel import exercise_tunnel

        return exercise_tunnel(binary, profile, service_relay)
    proto = os.environ.get("NETCATTY_DESKTOP_PROTOCOL", "vnc")
    dst = int(os.environ[f"NETCATTY_{proto.upper()}_TEST_PORT"])
    password = os.environ[f"NETCATTY_{proto.upper()}_TEST_PASSWORD"]
    username = os.environ.get("NETCATTY_RDP_TEST_USER", "lab") if proto == "rdp" else "lab"
    companion = os.environ.get("NETCATTY_DESKTOP_COMPANION") == "1"
    mode = os.environ.get("NETCATTY_DESKTOP_DOUBLE", "duplicate")
    edit = os.environ.get("NETCATTY_DESKTOP_EDIT") == "1"

    def remote_input(key):
        fixture = os.environ.get("NETCATTY_RDP_FIXTURE")
        if not fixture:
            return []
        data = subprocess.check_output(
            [
                "docker",
                "exec",
                fixture,
                "sh",
                "-c",
                "cat /home/copyfixture/events.* 2>/dev/null || true",
            ],
            text=True,
        )
        return [line.split()[1] for line in data.splitlines() if line.startswith(key + " ")]

    label = "Fixture desktop"
    restore = profile / "session-restore.json"

    with (
        service_relay(dst) as (port, source_sockets),
        service_relay(dst) as (latest_port, copies),
    ):
        record = {
            "id": "desktop",
            "label": label,
            "hostname": "127.0.0.1",
            "username": username,
            "tags": [],
            "os": "linux",
            "protocol": "ssh" if companion else proto,
            "port": 22 if companion else port,
            "password": password,
            "authMethod": "password",
            proto + "Config": {
                "port": port if edit else latest_port,
                "enabled": True,
                "viewOnly": False,
                "useHostCredentials": True,
                "tunnelViaHostSsh": False,
            },
        }
        if proto == "rdp":
            # Each disposable xrdp container uses its own self-signed certificate.
            record["rdpConfig"]["ignoreCertErrors"] = True
        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {
                        "hosts": [record],
                        "keys": [],
                        "snippets": [],
                        "syncedAt": 0,
                    },
                }
            )
        )
        (profile / "settings.json").write_text(
            json.dumps({"settings": {"terminalSettings": {"tabDoubleClickBehavior": mode}}})
        )
        tab = {
            "tabId": "original",
            "selectedPort": port,
            "title": label,
            "protocol": proto,
            "address": "127.0.0.1",
            "hostId": "desktop",
        }
        restore.write_text(
            json.dumps(
                {
                    "activeTabId": "original",
                    "tabs": [tab],
                    "workspaces": {},
                    "savedAtMs": 0,
                }
            )
        )

        def saved():
            return json.loads(restore.read_text())

        with native_window(binary) as ui:
            ui.control("frame", label)

            def live(count):
                def ready():
                    if proto == "rdp" and ui.find("button", "Trust Always"):
                        ui.click_control("button", "Trust Always")
                    return (
                        len(source_sockets) == 1
                        and len(copies) == count - 1
                        and all(
                            c["open"]
                            and c["client"] > 50
                            and c["server"] > (8000 if proto == "rdp" else 1500)
                            for c in source_sockets + copies
                        )
                    )

                ui.wait(f"{count} independently streaming desktop channels", ready)

            ui.click(153, 22)
            live(1)
            print(
                proto,
                "companion" if companion else "standalone",
                "original connected",
                flush=True,
            )

            if os.environ.get("NETCATTY_CONTEXT_MENU_KEYS") == "1":
                if proto == "rdp":
                    ui.wait("dedicated RDP desktop owns input", lambda: "READY" in subprocess.check_output(
                        ["docker", "exec", os.environ["NETCATTY_RDP_FIXTURE"], "sh", "-c",
                         "cat /home/copyfixture/events.* 2>/dev/null || true"], text=True))
                def presses(key):
                    if proto == "vnc":
                        return source_sockets[0]["keys"].count(key)
                    return len(remote_input(key))

                ui.click(400, 260)
                ui.key("a")
                ui.wait("remote desktop received the first key", lambda: presses("a") == 1)
                ui.open_menu(153, 22, "Copy Tab")
                ui.key("Down")
                ui.wait("desktop menu focus", lambda: ui.control("menu item", "Copy Tab")
                        .get_state_set().contains(ui.atspi.StateType.FOCUSED))
                ui.key("a")
                ui.key("Escape")
                ui.wait("Escape closed the desktop menu", lambda: not ui.find("menu", ""))
                ui.key("a")
                ui.click(400, 260)
                ui.key("b")
                ui.wait("refocused remote desktop received input", lambda: presses("b") == 1)
                assert presses("a") == 1
                print(proto, "desktop menu captured its keys and returned pointer-opened focus to the shell.", flush=True)
                return

            def menu(label):
                ui.open_menu(153, 22, label)
                ui.click_control("menu item", label)

            if edit:
                edit_saved_port(ui, profile, proto, port, latest_port, source_sockets, copies, password)

            def new_tab(i, fresh):
                ui.wait(
                    "copy activated and saved next to its source",
                    lambda: (
                        len(saved()["tabs"]) == i and saved()["tabs"][1]["tabId"] == saved()["activeTabId"]
                    ),
                )
                rows = saved()["tabs"]
                assert all(row["protocol"] == proto for row in rows), rows
                assert rows[1].get("requireFreshConnection", False) == fresh
                assert rows[1]["networkTarget"]["port"] == port
                assert rows[0]["tabId"] == "original" and len(set(row["tabId"] for row in rows)) == i
                live(i)

            for i, action in enumerate(("Copy Tab", "Duplicate Session"), 2):
                menu(action)
                new_tab(i, action == "Duplicate Session")
                print(action, "new connected channel", i, flush=True)
            ui.xdo(
                "mousemove",
                "--window",
                ui.window,
                153,
                22,
                "click",
                "--repeat",
                "2",
                "1",
            )
            if mode == "disabled":
                time.sleep(0.8)
                assert len(saved()["tabs"]) == 3 and len(copies) == 2 and len(source_sockets) == 1
            else:
                new_tab(4, mode == "duplicate")
            count = len(saved()["tabs"])
            menu("Copy Tab to New Window")

            def popup_id():
                ids = ui.xdo(
                    "search",
                    "--all",
                    "--onlyvisible",
                    "--pid",
                    ui.process.pid,
                    "--name",
                    ".*",
                ).split()
                return next((x for x in ids if x != ui.window), None)

            popup = ui.wait("independent desktop window", popup_id)
            live(count + 1)
            assert len(saved()["tabs"]) == count
            main = ui.window
            ui.window = popup
            ui.xdo("windowfocus", "--sync", popup)
            # Handshake alone is insufficient. Verify this window sends live desktop input
            # while the source session stays open and no other tab sees the click.
            connections = source_sockets + copies

            def routed_key(key, x, y, connection):
                def delivered():
                    evidence = (key in connection["keys"]) if proto == "vnc" else remote_input(key)
                    if not evidence:
                        ui.click(x, y)
                        ui.key(key)
                        time.sleep(0.15)
                    return evidence

                return ui.wait(f"{key} delivered to the expected {proto} desktop", delivered)

            popup_screen = routed_key("a", 400, 260, connections[-1])
            if proto == "vnc":
                assert all("a" not in c["keys"] for c in connections[:-1])
            else:
                assert len(set(popup_screen)) == 1
            ui.request_close()
            ui.window = main
            ui.xdo("windowfocus", "--sync", main)
            ui.wait(
                "only popup socket closed",
                lambda: not connections[-1]["open"] and all(c["open"] for c in connections[:-1]),
            )
            ui.click(153, 22)
            ui.wait("original tab selected", lambda: saved()["activeTabId"] == "original")
            original_screen = routed_key("b", 620, 410, connections[0])
            if proto == "vnc":
                assert all("b" not in c["keys"] for c in connections[1:])
            else:
                assert len(set(original_screen)) == 1 and original_screen[0] != popup_screen[0]
            # Close the adjacent newest main-window copy, retaining the original
            # and the other independent streams.
            ui.open_menu(303, 22, "Close")
            ui.click_control("menu item", "Close")
            ui.wait(
                "only the selected main copy closed",
                lambda: (
                    len(saved()["tabs"]) == count - 1
                    and not connections[-2]["open"]
                    and all(c["open"] for c in connections[:-2])
                ),
            )
            print(
                mode,
                "double-click; popup input and selective close; original input; adjacent clone close",
                flush=True,
            )
            # The remaining first copy should resolve the saved desktop on restart,
            # including when its Vault host is an SSH companion.
            ui.click(303, 22)
            selected = ui.wait(
                "remaining copy selected",
                lambda: (
                    saved()["activeTabId"]
                    if saved()["activeTabId"] == saved()["tabs"][1]["tabId"]
                    else None
                ),
            )
            record = next(row for row in saved()["tabs"] if row["tabId"] == selected)
            assert record["networkTarget"] == {
                "hostname": "127.0.0.1",
                "username": username,
                "port": port,
            }, record
            before_restore = len(copies)
        with native_window(binary) as reopened:
            reopened.control("frame", label)
            reopened.click(303, 22)
            reopened.wait(
                "restored clone connected to saved endpoint",
                lambda: (
                    len(copies) == before_restore + 1
                    and copies[-1]["open"]
                    and copies[-1]["server"] > (8000 if proto == "rdp" else 1500)
                ),
            )
            assert len(source_sockets) == 1
            print(
                "Reopened selected desktop clone on the saved endpoint; original fallback port preserved",
                flush=True,
            )

            if proto == "vnc":
                delete_saved_vnc_host(reopened, profile, source_sockets, copies)


if __name__ == "__main__":
    run_private(exercise, __doc__)
