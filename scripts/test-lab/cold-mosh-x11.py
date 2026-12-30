"""Compare a restored Linux Mosh terminal with a loopback OpenSSH bootstrap and UDP server."""
from contextlib import contextmanager, ExitStack
import base64
import hashlib
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import time

from native_x11 import native_window, run_private


def docker(*args, **options):
    return subprocess.check_output(["docker", *args], text=True, **options).strip()


def free_port(kind):
    with socket.socket(socket.AF_INET, kind) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def official_client():
    return Path(os.environ["NETCATTY_TEST_MOSH_CLIENT"]).resolve(strict=True)


def running_client(pid, expected):
    expected_digest = hashlib.sha256(expected.read_bytes()).digest()
    for exe in Path("/proc").glob("[0-9]*/exe"):
        try:
            target = exe.readlink()
            if target.name != "mosh-client":
                continue
            parent = int(exe.parent.name)
            while parent > 1 and parent != pid:
                status = Path(f"/proc/{parent}/status").read_text()
                parent = int(next(line.split()[1] for line in status.splitlines() if line.startswith("PPid:")))
            if parent == pid and hashlib.sha256(exe.read_bytes()).digest() == expected_digest:
                return True
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            continue
    return False


@contextmanager
def mosh_service():
    port = free_port(socket.SOCK_STREAM)
    image = os.environ.get("NETCATTY_TEST_MOSH_IMAGE", "netcatty-gpui-mosh:cloud-debian")
    cid = docker("run", "--network=host", "-d", "--entrypoint", "sleep", image, "infinity")
    password = secrets.token_urlsafe(24)
    try:
        docker("exec", "-i", cid, "sh", "-eu", input=f"""
mkdir -p /run/sshd
ssh-keygen -A >/dev/null
useradd -m -s /bin/sh moshlab
echo 'moshlab:{password}' | chpasswd
echo 'test ! -t 0 || echo shell-ready > /tmp/netcatty-mosh-ready' >>/home/moshlab/.profile
cat >/usr/local/bin/netcatty-mosh-server <<'SERVER'
#!/bin/sh
set -eu
export LANG=C.UTF-8 LC_ALL=C.UTF-8
verb=$1
shift
exec /usr/bin/mosh-server "$verb" -i 127.0.0.1 "$@"
SERVER
chmod +x /usr/local/bin/netcatty-mosh-server
ln -s /usr/local/bin/netcatty-mosh-server /usr/local/bin/mosh-server
/usr/sbin/sshd -E /tmp/mosh-ssh.log -p {port} -o ListenAddress=127.0.0.1 -o PasswordAuthentication=yes -o LogLevel=VERBOSE
""")
        yield cid, {"id": "mosh", "label": "Mosh loopback", "hostname": "127.0.0.1",
                    "port": port, "protocol": "ssh", "moshEnabled": True,
                    "moshServerPath": "/usr/local/bin/netcatty-mosh-server", "username": "moshlab",
                    "password": password, "authMethod": "password", "os": "linux", "tags": []}
    finally:
        docker("rm", "-f", cid)


def reference(source, deleted, *, copy=False):
    with ExitStack() as cleanup:
        cid, host = cleanup.enter_context(mosh_service())
        actual = source / "resources/mosh/linux-x64/mosh-client"
        if actual.exists():
            assert hashlib.sha256(actual.read_bytes()).digest() == hashlib.sha256(official_client().read_bytes()).digest()
        else:
            actual.parent.mkdir(parents=True, exist_ok=True)
            actual.symlink_to(official_client())
            cleanup.callback(actual.unlink)
        env = dict(os.environ, NETCATTY_MOSH_LAB=cid, NETCATTY_CWD_FIXTURE=json.dumps([host]),
                   NETCATTY_MOSH_DELETED="1" if deleted else "0")
        runner = "restore-cwd-reference.cjs"
        if copy:
            runner = "remote-copy-reference.cjs"
            env["NETCATTY_MOSH_COPY"] = "1"
        subprocess.run(["xvfb-run", "-a", "node", Path(__file__).with_name(runner),
                        source], env=env, check=True)
        assert "Accepted password for moshlab" in docker("exec", cid, "cat", "/tmp/mosh-ssh.log")


def exercise(binary, profile):
    client = official_client()
    assert client.name == "mosh-client"
    os.environ["PATH"] = str(client.parent) + os.pathsep + os.environ["PATH"]
    archive = profile / "session-restore.json"
    settings = profile / "settings.json"
    with mosh_service() as (cid, host):
        def connections():
            return docker("exec", cid, "cat", "/tmp/mosh-ssh.log").count("Connection from 127.0.0.1")

        def authenticated():
            return docker("exec", cid, "cat", "/tmp/mosh-ssh.log").count("Accepted password for moshlab")

        def marker(path):
            return docker("exec", cid, "sh", "-c", 'test ! -f "$1" || cat "$1"', "marker", path)

        def activate(ui):
            ui.click_control("page tab", "Mosh loopback")
            ui.wait("active Mosh tab", lambda: json.loads(archive.read_text())["activeTabId"] == "mosh")
            ui.control("toggle button", "Compose Bar")

        def send_command(ui, label):
            path = "/tmp/netcatty-mosh-proof-" + label
            ui.click(870, 390)
            ui.type_text('{ id -un; tty; echo mosh-output; } >>' + path)
            ui.key("Return")
            proof = ui.wait("first command delivered over UDP", lambda: marker(path))
            user, tty, line = proof.splitlines()
            assert user == "moshlab" and tty.startswith("/dev/pts/") and line == "mosh-output", proof
            return tty

        layout = {"tabs": [{"tabId": "mosh", "title": "Mosh loopback", "protocol": "mosh", "hostId": "mosh",
                             "address": "moshlab@127.0.0.1", "selectedPort": host["port"]}],
                  "activeTabId": "vault", "savedAtMs": 0}
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        prefs = {"showSftpTab": False, "shellOnlyTabNumberShortcuts": True, "hotkeyScheme": "pc",
                 "systemPrefs": {"restorePreviousSession": False},
                 "terminalSettings": {"verifyHostKeys": False}}
        settings.write_text(json.dumps({"settings": prefs}))
        archive.write_text(json.dumps(layout))
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            time.sleep(.9)
            assert connections() == 0 and authenticated() == 0
            ui.request_close()
            ui.process.wait(timeout=10)

        phrase = "mosh-test-unlock"
        salt = os.urandom(32)
        key = hashlib.pbkdf2_hmac("sha256", phrase.encode(), salt, 10000)
        verifier = {"saltB64": base64.b64encode(salt).decode(), "iterations": 10000,
                    "verificationHashB64": base64.b64encode(hashlib.sha256(key).digest()).decode()}
        prefs.update({"systemPrefs": {"restorePreviousSession": True}, "appLockEnabled": True})
        settings.write_text(json.dumps({"settings": prefs, "appLockVerifier": verifier}))
        archive.write_text(json.dumps(layout))
        with native_window(binary) as ui:
            ui.control("password text", "Enter password to unlock")
            time.sleep(.9)
            assert connections() == 0 and authenticated() == 0
            ui.type_text(phrase)
            ui.key("Return")
            ui.control("frame", "Vaults")
            ui.wait("a real SSH password authentication on background Mosh restore", authenticated)
            ui.wait("UDP handshake reached the remote interactive login shell",
                    lambda: marker("/tmp/netcatty-mosh-ready") == "shell-ready")
            assert json.loads(archive.read_text())["activeTabId"] == "vault"
            ui.wait("pinned Mosh client is a descendant of the GPUI process", lambda: running_client(ui.process.pid, client))
            activate(ui)
            tty = send_command(ui, "saved")
            ui.request_close()
            ui.process.wait(timeout=10)
        print("Saved Mosh restored on Vault after unlock. Actual UDP terminal:", tty)

        saved = json.loads(archive.read_text())
        pane = next(iter(saved["workspaces"]["mosh"]["panes"].values()))
        target = {"hostname": host["hostname"], "username": host["username"], "port": host["port"]}
        assert pane["networkTarget"] == target, pane.get("networkTarget")
        assert host["password"] not in json.dumps(saved)
        # Exercise the legacy address+selectedPort form first, then reopen what the native writer produced.
        legacy = dict(layout["tabs"][0])
        archive.write_text(json.dumps({**layout, "tabs": [legacy]}))
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [], "keys": [], "snippets": [], "syncedAt": 0}}))
        prefs["appLockEnabled"] = False
        settings.write_text(json.dumps({"settings": prefs}))
        for label in ("legacy", "rewritten"):
            count = authenticated()
            attempts = connections()
            docker("exec", cid, "rm", "-f", "/tmp/netcatty-mosh-ready")
            with native_window(binary) as ui:
                ui.control("frame", "Vaults")
                ui.wait("deleted host reached the archived SSH server from Vault",
                        lambda: connections() > attempts)
                assert authenticated() == count
                activate(ui)
                ui.click_control(None, "Enter password")
                ui.type_text(host["password"])
                ui.key("Return")
                ui.wait("one fresh authentication for the deleted target", lambda: authenticated() == count + 1)
                ui.wait("authenticated UDP login shell", lambda: marker("/tmp/netcatty-mosh-ready") == "shell-ready")
                ui.wait("completed credential prompt", lambda: ui.find(None, "Enter password") is None)
                tty = send_command(ui, label)
                ui.request_close()
                ui.process.wait(timeout=10)
            saved = json.loads(archive.read_text())
            pane = next(iter(saved["workspaces"]["mosh"]["panes"].values()))
            assert pane["hostId"] == "mosh" and pane["networkTarget"] == target
            assert host["password"] not in json.dumps(saved)
            saved["activeTabId"] = "vault"
            archive.write_text(json.dumps(saved))
            print(label, "deleted Mosh host authenticated on its original port and reached its UDP PTY:", tty)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--reference":
        for deleted in (False, True):
            reference(Path(sys.argv[2]).resolve(strict=True), deleted)
    else:
        run_private(exercise, "cold-mosh-x11.py BINARY or --reference ELECTRON_CHECKOUT")
