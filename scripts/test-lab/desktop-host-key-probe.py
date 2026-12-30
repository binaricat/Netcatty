"""Exercise the attached VNC host editor's Test Connection through a real SSH tunnel."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import sys

from native_x11 import native_window, run_private

LAB = Path(__file__).resolve().parent
desktop_service = runpy.run_path(str(LAB / "verify-desktop-copy.py"))["desktop_service"]
forward_keys = runpy.run_path(str(LAB / "port-forward-hostkey-x11.py"))


def exercise(binary, profile):
    protocol = os.environ.get("NETCATTY_PROBE_PROTOCOL", "vnc")
    if protocol not in ("ssh", "vnc"):
        raise ValueError("NETCATTY_PROBE_PROTOCOL must be ssh or vnc")
    with desktop_service("vnc", tunnel=True) as service:
        cid = service["NETCATTY_RDP_FIXTURE"]
        ssh_port = int(service["NETCATTY_DESKTOP_SSH_PORT"])
        host = {"id": "desktop-probe", "label": "SSH with attached VNC", "hostname": "127.0.0.1",
                "protocol": "ssh", "username": "jumpfixture", "authMethod": "password", "port": ssh_port,
                "password": service["NETCATTY_DESKTOP_SSH_PASSWORD"], "tags": [],
                "vncConfig": {"enabled": True, "port": 15900, "tunnelViaHostSsh": True, "tunnelTargetHost": "127.0.0.1"}}
        vault = profile / "vault.json"
        vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {"terminalSettings": {"verifyHostKeys": True}}}))

        def remote(*args):
            return subprocess.check_output(["docker", "exec", cid, *args], text=True).strip()

        # Record the client and server RFB greetings on the forwarded port. The active
        # authentication and protocol implementations are OpenSSH and TigerVNC.
        relay = """import select,socket
from pathlib import Path
listener=socket.socket()
listener.bind(('127.0.0.1',15900))
listener.listen()
while True:
    client,_=listener.accept()
    with client,socket.create_connection(('127.0.0.1',5900)) as vnc:
        open_streams={client:(vnc,'client'),vnc:(client,'server')}
        while open_streams:
            for src in select.select(list(open_streams),[],[],10)[0]:
                data=src.recv(16384)
                if not data:
                    open_streams.clear()
                    break
                dst,kind=open_streams[src]
                if data.startswith(b'RFB '):
                    Path('/tmp/probe-'+kind).write_bytes(data[:12])
                dst.sendall(data)
"""
        subprocess.run(["docker", "exec", "-d", cid, "python3", "-c", relay], check=True)
        key = remote("ssh-keygen", "-lf", "/etc/ssh/ssh_host_ed25519_key.pub").split()[1]
        if binary is None:
            config = profile / "probe.json"
            config.touch(mode=0o600)
            config.write_text(json.dumps({"host": host, "container": cid, "fingerprint": key}))
            engine = LAB / "session-window-reference.cjs"
            subprocess.run(["xvfb-run","-a","-n","194","-s","-screen 0 1440x1000x24 -nolisten tcp","node",engine,*sys.argv[2:]],
                           env={**os.environ,"NETCATTY_DESKTOP_PROBE_SPEC":str(config)},check=True)
            return
        with native_window(binary) as ui:
            def open_editor():
                ui.key("ctrl+j")
                search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                ui.type_text(host["label"])
                ui.wait("single saved host in switcher", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
                results = ui.control(None, "Quick Switcher results").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.open_menu(results.x + results.width - 12, results.y + 49, "Edit host")
                ui.click_control("menu item", "Edit host")
                if protocol == "vnc":
                    ui.click_control("radio button", "VNC")
                ui.click_control("button", "Test Connection")

            ui.control("frame", "Vaults")
            open_editor()
            if protocol == "ssh":
                ui.control("button", "Continue")
                ui.key("Escape")
                ui.click_control("button", "Show logs")
                ui.key("Escape")
                ui.click_control("button", "Continue")
                ui.wait("explicit Continue authenticates the SSH-only test", lambda:
                        "Accepted password for jumpfixture" in remote("cat", "/tmp/desktop-ssh.log"))
                assert not remote("sh", "-c", "test -f /tmp/probe-client && echo yes || true")
                assert not json.loads(vault.read_text())["payload"].get("knownHosts")
                print("The inline SSH test retained the key across Escape and authenticated only after Continue.")
                return
            forward_keys["wait_for_key"](ui, {"port": ssh_port, "fingerprint": key})
            card = ui.control("dialog", "Confirm this host key").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(card.x - 20, card.y + card.height / 2)
            ui.key("Escape")
            # Cycling to the next button proves the same prompt still owns the
            # real window focus after the key event was dispatched.
            ui.key("Tab")
            forward_keys["wait_for_button"](ui, "Continue")
            ui.key("shift+Tab")
            forward_keys["wait_for_button"](ui, "Close")
            assert not remote("sh", "-c", "test -f /tmp/probe-client && echo yes || true")
            ui.key("Return")
            ui.wait("explicit Close rejects the host key", lambda: not ui.find("dialog", "Confirm this host key"))
            ui.wait("OpenSSH saw the pre-authentication connection close", lambda: "[preauth]" in remote("cat", "/tmp/desktop-ssh.log"))
            log = remote("cat", "/tmp/desktop-ssh.log")
            assert "Accepted password" not in log
            assert not remote("sh", "-c", "test -f /tmp/probe-client && echo yes || true")
            ui.click_control("button", "Close")
            ui.click_control("button", "Test Connection")
            forward_keys["wait_for_key"](ui, {"port": ssh_port, "fingerprint": key})
            ui.key("Tab")
            forward_keys["wait_for_button"](ui, "Continue")
            ui.key("space")
            ui.wait("server authenticated the saved SSH account", lambda: "Accepted password for jumpfixture" in remote("cat", "/tmp/desktop-ssh.log"))
            ui.wait("TigerVNC and the client negotiated RFB across the tunnel", lambda:
                    remote("sh","-c","test -f /tmp/probe-client && cat /tmp/probe-client || true").startswith("RFB 003.")
                    and remote("cat", "/tmp/probe-server").startswith("RFB 003."))
            ui.control("button", "Close")
            assert not json.loads(vault.read_text())["payload"].get("knownHosts")
            print("VNC Test Connection rejected the first SSH key, reopened and accepted once. The real desktop endpoint received an RFB greeting.")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--reference"] and len(sys.argv) in (3, 4):
        with tempfile.TemporaryDirectory() as folder:
            exercise(None, Path(folder))
    else:
        run_private(exercise, __doc__)
