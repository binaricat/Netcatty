"""Verify background SSH authentication after restoring a locked native window."""
import base64
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import time

from native_x11 import native_window, run_private


def fixture():
    spec = importlib.util.spec_from_file_location("remote_restore", Path(__file__).with_name("remote-copy-restore-x11.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.load_fixture("remote-copy-x11")


def verify_retry_policy(binary, profile, ssh, server, port, host, record, accepted, starts):
    from contextlib import contextmanager
    import select
    import socket
    import socketserver
    import threading

    @contextmanager
    def relay(refuse=False):
        clients = set()
        mutex = threading.Lock()
        attempts = []

        class Handler(socketserver.BaseRequestHandler):
            def handle(self):
                with mutex:
                    attempts.append(time.monotonic())
                if refuse:
                    return
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=2) as peer:
                        pair = (self.request, peer)
                        with mutex:
                            clients.add(pair)
                        try:
                            while True:
                                readable, _, _ = select.select(pair, [], [], 1)
                                for source in readable:
                                    chunk = source.recv(65536)
                                    if not chunk:
                                        return
                                    other = peer if source is self.request else self.request
                                    other.sendall(chunk)
                        finally:
                            with mutex:
                                clients.discard(pair)
                except OSError:
                    pass

        class Server(socketserver.ThreadingTCPServer):
            daemon_threads = True
            allow_reuse_address = True

        def cut():
            with mutex:
                for pair in clients:
                    for sock in pair:
                        try:
                            sock.shutdown(socket.SHUT_RDWR)
                        except OSError:
                            pass

        with Server(("127.0.0.1", 0), Handler) as middle:
            thread = threading.Thread(target=middle.serve_forever, daemon=True)
            thread.start()
            try:
                yield middle.server_address[1], attempts, cut
            finally:
                cut()
                middle.shutdown()
                thread.join()

    with relay() as (remote_port, _, cut), relay(True) as (failed_port, failures, _):
        saved = {**host, "port": remote_port}
        failed = {**host, "id": "broken", "label": "Unreachable", "port": failed_port}
        failed.pop("startupCommand")
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [saved,failed], "keys": [], "snippets": [], "syncedAt": 0}}))
        tabs = [{**record("solo"), "selectedPort": remote_port},
                {**record("failed"), "selectedPort": failed_port, "hostId": "broken"}]
        layout = {"tabs": tabs, "savedAtMs": 0, "activeTabId": "solo"}
        for enabled in (True, False):
            (profile/"settings.json").write_text(json.dumps({"settings": {"systemPrefs": {"restorePreviousSession": True},
                "terminalSettings": {"sshAutoReconnectEnabled": enabled, "sshAutoReconnectInterval": 5,
                                     "verifyHostKeys": False, "startupCommandDelayMs": 0}}}))
            (profile/"session-restore.json").write_text(json.dumps(layout))
            auth_count, startup_count, failure_count = len(accepted()), len(starts()), len(failures)
            with native_window(binary) as ui:
                ui.control("toggle button", "Compose Bar")
                ui.wait("initial saved SSH login on relay", lambda: len(accepted()) == auth_count+1)
                ui.wait("startup typed on first transport", lambda: len(starts()) == startup_count+1)
                ui.wait("one unsuccessful initial handshake", lambda: len(failures) == failure_count+1)
                time.sleep(6.2)
                assert len(failures) == failure_count+1
                cut()
                if enabled:
                    ui.wait("new authenticated login after network loss", lambda: len(accepted()) == auth_count+2)
                    time.sleep(.6)
                    ui.click(360,360)
                    ui.type_text("echo exit-ok >/tmp/netcatty-policy-exit; exit 0")
                    ui.key("Return")
                    ui.wait("exit command executed by reconnected shell", lambda: ssh.docker(
                        "exec",server,"sh","-c","test ! -f /tmp/netcatty-policy-exit || cat /tmp/netcatty-policy-exit") == "exit-ok")
                time.sleep(6.2)
                assert len(accepted()) == auth_count+(2 if enabled else 1)
                assert len(starts()) == startup_count+1
                assert len(failures) == failure_count+1
                ui.request_close()
                ui.process.wait(timeout=10)
        print("A first failed handshake made one attempt. A connected TCP drop retried only with the setting "
              "enabled and did not replay startup. An explicit shell exit left the connection closed.")


def exercise(binary, profile):
    ssh = fixture()
    with ssh.openssh() as (server, port, _, password):
        settings = profile / "settings.json"
        archive = profile / "session-restore.json"
        host = {"id": "project", "label": "Saved project", "protocol": "ssh", "hostname": "127.0.0.1",
                "username": "nctclone", "port": port, "authMethod": "password", "password": password,
                "startupCommand": 'echo "$SSH_CONNECTION $(tty)" >>/tmp/netcatty-cold-starts',
                "os": "linux", "tags": []}
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))

        def record(sid):
            return {"tabId": sid, "protocol": "ssh", "hostId": host["id"], "title": sid,
                    "address": "nctclone@127.0.0.1", "selectedPort": port}

        def workspace(name, mode):
            ids = [name+"-1", name+"-2"]
            leaves = [{"type": "pane", "id": "leaf-"+sid, "sessionId": sid} for sid in ids]
            return {"root": {"type": "split", "id": name+"-layout", "direction": "vertical",
                             "sizes": [.5,.5], "children": leaves},
                    "viewMode": mode, "explicitWorkspace": True, "focusedSessionId": ids[0],
                    "panes": {sid: record(sid) for sid in ids}}

        tabs = [record("solo"), {**record("duplicate"), "requireFreshConnection": True},
                record("focused"), record("tiled")]
        layout = {"tabs": tabs, "savedAtMs": 0, "activeTabId": "vault",
                  "workspaces": {"focused": workspace("focused", "focus"), "tiled": workspace("tiled", "split")}}

        def accepted():
            lines = ssh.docker("exec", server, "cat", "/tmp/remote-copy-sshd.log").splitlines()
            return [line for line in lines if "Accepted password for nctclone" in line]

        def starts():
            return ssh.docker("exec", server, "sh", "-c",
                              "test ! -f /tmp/netcatty-cold-starts || cat /tmp/netcatty-cold-starts").splitlines()

        prefs = {"systemPrefs": {"restorePreviousSession": False},
                 "terminalSettings": {"verifyHostKeys": False, "startupCommandDelayMs": 0}}
        settings.write_text(json.dumps({"settings": prefs}))
        archive.write_text(json.dumps(layout))
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            time.sleep(1)
            assert not accepted()
            ui.request_close()
            ui.process.wait(timeout=10)

        phrase = "test-lock-431"
        salt = os.urandom(32)
        key = hashlib.pbkdf2_hmac("sha256", phrase.encode(), salt, 10000)
        verifier = {"saltB64": base64.b64encode(salt).decode(), "iterations": 10000,
                    "verificationHashB64": base64.b64encode(hashlib.sha256(key).digest()).decode()}
        prefs.update({"systemPrefs": {"restorePreviousSession": True}, "appLockEnabled": True})
        settings.write_text(json.dumps({"settings": prefs, "appLockVerifier": verifier}))
        archive.write_text(json.dumps(layout))
        with native_window(binary) as ui:
            ui.control("dialog", "Netcatty is locked")
            ui.control("password text", "Enter password to unlock")
            time.sleep(1)
            assert not accepted()
            ui.type_text(phrase)
            ui.key("Return")
            ui.control("frame", "Vaults")
            ui.wait("six independent authenticated TCP sessions", lambda: len(accepted()) == 6)
            rows = ui.wait("six saved startup commands", lambda: starts() if len(starts()) == 6 else None)
            tuples = [row.split() for row in rows]
            assert len({row[1] for row in tuples}) == 6 and len({row[4] for row in tuples}) == 6, rows
            assert all(row[4].startswith("/dev/pts/") for row in tuples)
            assert json.loads(archive.read_text())["activeTabId"] == "vault"
            ui.request_close()
            ui.process.wait(timeout=10)
        print("Restore disabled and App Lock blocked initial SSH. Unlock authenticated both standalone "
              "sessions and all four panes without leaving Vault. The six shells used distinct TCP connections and TTYs.")


        verify_retry_policy(binary, profile, ssh, server, port, host, record, accepted, starts)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--reference":
        subprocess.run([sys.executable, str(Path(__file__).with_name("remote-copy-restore-x11.py")),
                        "--reference", sys.argv[2]], env=dict(os.environ, NETCATTY_COLD_SSH="1"), check=True)
    else:
        run_private(exercise, "cold-ssh-x11.py BINARY or --reference ELECTRON_CHECKOUT")
