"""Run with a GPUI binary, or --reference ELECTRON_CHECKOUT [VITE_DIST]."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import time

from native_x11 import native_window, run_private


def docker(*args, **kwargs):
    return subprocess.check_output(["docker", *args], text=True, **kwargs).strip()


@contextmanager
def server(tag):
    image = os.environ.get("NETCATTY_TEST_SSH_IMAGE", "netcatty-gpui-test-host:local")
    cid = docker("run", "-d", "--entrypoint", "sleep", "-p", "127.0.0.1::22", image, "infinity")
    try:
        password = secrets.token_urlsafe(24)
        docker("exec", "-i", cid, "sh", "-eu", input=f"""
mkdir -p /run/sshd
if command -v useradd >/dev/null; then useradd -m -s /bin/sh forwardtest; else adduser -D -s /bin/sh forwardtest; fi
echo 'forwardtest:{password}' | chpasswd
ssh-keygen -q -t ed25519 -N '' -f /tmp/forward_test_host
/usr/sbin/sshd -f /dev/null -h /tmp/forward_test_host -p 22 -E /tmp/sshd.log -o LogLevel=VERBOSE -o AllowTcpForwarding=yes -o PasswordAuthentication=yes
/usr/sbin/sshd -f /dev/null -h /tmp/forward_test_host -p 29001 -E /tmp/banner.log -o VersionAddendum={tag}
""")
        port = int(docker("port", cid, "22/tcp").rsplit(":", 1)[1])
        fingerprint = docker("exec", cid, "ssh-keygen", "-lf", "/tmp/forward_test_host.pub").split()[1]
        yield {"id": cid, "port": port, "fingerprint": fingerprint, "password": password}
    finally:
        subprocess.run(["docker", "unpause", cid], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        docker("rm", "-f", cid)


@contextmanager
def fixture(mode):
    with server("tunnel-A") as first, server("tunnel-B") as second:
        assert first["fingerprint"] != second["fingerprint"]
        # Reserve both ports at once so the kernel assigns distinct numbers.
        with socket.socket() as left, socket.socket() as right:
            for listener in (left, right):
                listener.bind(("127.0.0.1", 0))
            ports = [listener.getsockname()[1] for listener in (left, right)]
        hosts, rules = [], []
        for i, (host, port) in enumerate(zip((first, second), ports)):
            host_id = f"relay-{i}"
            hosts.append(dict(id=host_id, label=host_id, hostname="127.0.0.1", port=host["port"],
                              username="forwardtest", password=host["password"], authMethod="password",
                              protocol="ssh", tags=[]))
            rules.append(dict(id=f"rule-{i}", label=f"Private tunnel {i}", type="local", localPort=port,
                              bindAddress="127.0.0.1", remoteHost="127.0.0.1", remotePort=29001,
                              hostId=host_id, autoStart=mode == "auto", autoReconnect=False,
                              status="inactive", createdAt=1))
        yield {"hosts": hosts, "rules": rules, "servers": [first, second]}


def banner(port):
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=.6) as conn:
            return conn.makefile("rb").readline().decode("ascii").strip()
    except (OSError, UnicodeError):
        return ""


def wait_for_key(ui, host, focus="Close"):
    ui.control("dialog", "Confirm this host key")
    ui.control("label", f'127.0.0.1:{host["port"]}')
    fingerprint = host["fingerprint"].removeprefix("SHA256:")
    ui.wait("presented Ed25519 fingerprint matches the responding server",
            lambda: any(n.get_role_name() == "label" and n.get_name().removeprefix("SHA256:") == fingerprint
                        for n in ui.elements()))
    wait_for_button(ui, focus)
    for name in ("Close", "Continue", "Add and continue"):
        bounds = ui.control("button", name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        assert bounds.height == 28, (name, bounds.height)


def wait_for_button(ui, name):
    ui.wait(f"keyboard focus on {name}",
            lambda: ui.control("button", name).get_state_set().contains(ui.atspi.StateType.FOCUSED))


def native(binary, profile):
    mode = os.environ.get("NETCATTY_PF_CASE", "auto")
    with fixture(mode) as spec:
        hosts, rules, servers = (spec[key] for key in ("hosts", "rules", "servers"))
        first, second = servers
        ports = [r["localPort"] for r in rules]
        vault = profile / "vault.json"
        vault.write_text(json.dumps(dict(schemaVersion=1, payload=dict(
            hosts=hosts, portForwardingRules=rules, keys=[], snippets=[], syncedAt=0))))
        (profile / "settings.json").write_text(json.dumps({"settings": {"terminalSettings": {"verifyHostKeys": True}}}))

        def known():
            saved = json.loads(vault.read_text())["payload"].get("knownHosts", [])
            return [(h["port"], h["fingerprint"]) for h in saved]

        def second_handshake():
            return "Connection from" in docker("exec", second["id"], "cat", "/tmp/sshd.log")

        if mode in ("terminal", "sftp"):
            with native_window(binary) as ui:
                ui.control("frame", "Vaults")
                if mode == "terminal":
                    ui.key("ctrl+j")
                    search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                    ui.type_text(hosts[0]["label"])
                    ui.wait("host search text", lambda: ui.atspi.Text.get_text(search, 0, -1) == hosts[0]["label"])
                    ui.key("Return")
                    ui.control("button", "Continue")
                    ui.key("Escape")
                    time.sleep(.4)
                    ui.control("button", "Continue")
                    ui.click_control("button", "Close")
                    ui.wait("inline key verification rejected", lambda: not ui.find("button", "Continue"))
                else:
                    ui.open_menu(440, 220, "Open SFTP")
                    ui.click_control("menu item", "Open SFTP")
                    wait_for_key(ui, first)
                    ui.key("Escape")
                    ui.wait("SFTP key rejected", lambda: not ui.find("dialog", "Confirm this host key"))
                assert known() == []
            return

        if mode not in ("auto", "bulk"):
            raise ValueError("NETCATTY_PF_CASE must be auto, bulk, terminal or sftp")
        docker("pause", second["id"])
        only_second = [(second["port"], second["fingerprint"].removeprefix("SHA256:"))]
        with native_window(binary) as ui:
            if mode == "bulk":
                ui.click_control("button", "Port Forwarding")
                ui.click_control("button", "Start all")
            wait_for_key(ui, first)
            docker("unpause", second["id"])
            if mode == "auto":
                ui.wait("second OpenSSH transport connected while first decision is pending", second_handshake)
            else:
                time.sleep(.4)
                assert not second_handshake()
            assert not banner(ports[0]) and not banner(ports[1])
            ui.key("shift+Tab")
            wait_for_button(ui, "Add and continue")
            ui.key("Tab")
            wait_for_button(ui, "Close")
            if mode == "auto":
                ui.key("Tab")
                wait_for_button(ui, "Continue")
                ui.key("Return")
                ui.wait("A's tunnel delivered its own SSH banner", lambda: "tunnel-A" in banner(ports[0]))
            else:
                ui.key("Escape")
            wait_for_key(ui, second, "Continue" if mode == "auto" else "Close")
            assert not banner(ports[1]) and known() == []
            ui.key("Tab" if mode == "auto" else "shift+Tab")
            wait_for_button(ui, "Add and continue")
            ui.key("space")
            ui.wait("B's tunnel delivered its own SSH banner", lambda: "tunnel-B" in banner(ports[1]))
            ui.wait("only B's key is saved", lambda: known() == only_second)
            if mode == "bulk":
                assert not banner(ports[0])
                return

        with native_window(binary) as ui:
            wait_for_key(ui, first)
            ui.wait("B reconnects using its saved key", lambda: "tunnel-B" in banner(ports[1]))
            ui.key("Escape")
            ui.wait("A's key rejected", lambda: not ui.find("dialog", "Confirm this host key"))
            assert not banner(ports[0]) and "tunnel-B" in banner(ports[1])
            assert known() == only_second


def reference(args):
    script = Path(__file__).with_name("session-window-reference.cjs")
    with fixture(os.environ.get("NETCATTY_PF_CASE", "auto")) as spec, tempfile.TemporaryDirectory() as folder:
        config = Path(folder) / "forward.json"
        config.touch(mode=0o600)
        config.write_text(json.dumps(spec))
        subprocess.run(["xvfb-run", "-a", "-n", "193", "-s", "-screen 0 1440x1000x24 -nolisten tcp",
                        "node", script, *args], check=True, env={**os.environ, "NETCATTY_TEST_FORWARD_SPEC": str(config)})


if __name__ == "__main__":
    if sys.argv[1:2] == ["--reference"] and len(sys.argv) in (3, 4):
        reference(sys.argv[2:])
    else:
        run_private(native, __doc__)
