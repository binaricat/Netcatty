"""Check the original SSH desktop channel, independent direct clones and credential stores."""

import json
import os
import secrets
import subprocess
import time

from native_x11 import native_window


def exercise_tunnel(binary, profile, service_relay):
    proto = os.environ["NETCATTY_DESKTOP_PROTOCOL"]
    internal = 5900 if proto == "vnc" else 3389
    container = os.environ["NETCATTY_RDP_FIXTURE"]
    desktop_port = int(os.environ[f"NETCATTY_{proto.upper()}_TEST_PORT"])
    ssh_port = int(os.environ["NETCATTY_DESKTOP_SSH_PORT"])
    desktop_password = os.environ[f"NETCATTY_{proto.upper()}_TEST_PASSWORD"]
    ssh_password = os.environ["NETCATTY_DESKTOP_SSH_PASSWORD"]
    desktop_user = "copyfixture" if proto == "rdp" else "vncfixture"

    def credential(account, value):
        subprocess.run(
            [
                "secret-tool",
                "store",
                "--label",
                "Disposable desktop tunnel",
                "service",
                "netcatty-gpui",
                "username",
                account,
            ],
            input=value,
            text=True,
            check=True,
            timeout=6,
        )

    def sshd_log():
        return subprocess.check_output(
            ["docker", "exec", container, "cat", "/tmp/desktop-ssh.log"], text=True
        )

    def desktop_established():
        # -H omits the table header. Count server-side desktop sessions only.
        out = subprocess.check_output(
            ["docker", "exec", container, "ss", "-Ht", "state", "established", f"sport = :{internal}"],
            text=True,
        )
        return len(out.splitlines())

    def input_key(ui, key, stream):
        def delivered():
            if proto == "vnc":
                return key in stream["keys"]
            data = subprocess.check_output(
                [
                    "docker",
                    "exec",
                    container,
                    "sh",
                    "-c",
                    "cat /home/copyfixture/events.* 2>/dev/null || true",
                ],
                text=True,
            )
            return any(line.startswith(key + " ") for line in data.splitlines())

        def send():
            if delivered():
                return True
            ui.click(620, 410)
            ui.key(key)
            time.sleep(0.15)

        ui.wait(f"real {proto} remote receives {key}", send)

    credential("host:password:desktop", ssh_password)
    credential("identity:password:desktop-login", desktop_password)
    with (
        service_relay(ssh_port) as (ssh_relay, ssh_streams),
        service_relay(desktop_port) as (direct_port, direct),
    ):
        identity = {
            "id": "desktop-login",
            "label": "Desktop Login",
            "username": desktop_user,
            "authMethod": "password",
            "gpuiIdentityPassword": True,
            "created": 0,
            "order": 0,
        }
        host = {
            "id": "desktop",
            "label": "Tunnel desktop",
            "username": "jumpfixture",
            "hostname": "127.0.0.1",
            "protocol": "ssh",
            "port": ssh_relay,
            "os": "linux",
            "authMethod": "password",
            "tags": [],
            proto + "Config": {
                "enabled": True,
                "port": direct_port,
                "identityId": "desktop-login",
                "viewOnly": False,
                "tunnelViaHostSsh": True,
                "tunnelTargetHost": "127.0.0.1",
                "ignoreCertErrors": True,
            },
        }
        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {
                        "hosts": [host],
                        "keys": [],
                        "identities": [identity],
                        "snippets": [],
                        "syncedAt": 0,
                    },
                }
            )
        )
        tab = {
            "tabId": "original",
            "selectedPort": internal,
            "title": "Tunnel desktop",
            "protocol": proto,
            "hostId": "desktop",
            "address": "127.0.0.1",
        }
        restore = profile / "session-restore.json"
        restore.write_text(
            json.dumps({"tabs": [tab], "activeTabId": "original", "workspaces": {}, "savedAtMs": 0})
        )

        def saved():
            return json.loads(restore.read_text())

        def dialog(ui, label):
            ui.open_menu(153, 22, label)
            ui.click_control("menu item", label)

        with native_window(binary) as ui:
            ui.control("frame", "Tunnel desktop")
            ui.click(153, 22)

            def source_ready():
                trust = ui.find("dialog", "Confirm this host key")
                if trust:
                    bounds = trust.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(bounds.x + bounds.width - 52, bounds.y + bounds.height - 32)
                    time.sleep(0.2)
                return (
                    len(ssh_streams) == 1
                    and ssh_streams[0]["open"]
                    and ssh_streams[0]["server"] > 7000
                    and desktop_established() == 1
                )

            try:
                ui.wait("source tunnels through SSH into desktop service", source_ready)
            except AssertionError:
                print(
                    "Source SSH streams",
                    ssh_streams,
                    "direct",
                    direct,
                    "server",
                    sshd_log(),
                    "accessibility",
                    [(e.get_role_name(), e.get_name()) for e in ui.elements() if e.get_name()][:40],
                    flush=True,
                )
                raise
            assert not direct and "Accepted password for jumpfixture" in sshd_log()
            print(proto, "separate host and desktop credentials established tunneled source", flush=True)
            dialog(ui, "Copy Tab")
            ui.wait(
                "copy receives direct desktop frame",
                lambda: len(direct) == 1 and direct[0]["open"] and direct[0]["server"] > 8000,
            )
            assert desktop_established() == 2 and len(ssh_streams) == 1 and ssh_streams[0]["open"]
            input_key(ui, "a", direct[0])
            copy = saved()["activeTabId"]
            assert copy != "original"
            dialog(ui, "Close")
            ui.wait(
                "only source SSH TCP and its forwarded desktop socket close",
                lambda: not ssh_streams[0]["open"] and desktop_established() == 1 and direct[0]["open"],
            )
            input_key(ui, "b", direct[0])
            assert [r["tabId"] for r in saved()["tabs"]] == [copy]
            print(
                proto,
                "source SSH and forwarded channel released, direct copy still receives input",
                flush=True,
            )
        # A direct restart must authenticate using the desktop's separate identity,
        # even though logging into the SSH host would now fail.
        credential("host:password:desktop", secrets.token_urlsafe(25))
        with native_window(binary) as ui:
            ui.control("frame", "Tunnel desktop")
            ui.click(153, 22)
            ui.wait(
                "reopened clone authenticates directly after SSH password rotation",
                lambda: len(direct) == 2 and direct[1]["open"] and direct[1]["server"] > 8000,
            )
            assert len(ssh_streams) == 1 and not ssh_streams[0]["open"] and desktop_established() == 1
            assert sshd_log().count("Accepted password for jumpfixture") == 1
            print(proto, "reopened direct with saved desktop identity; no second SSH login", flush=True)
