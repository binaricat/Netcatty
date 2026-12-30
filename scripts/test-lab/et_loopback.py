"""A disposable Linux SSH + Eternal Terminal server and independently counted loopback routes."""

from contextlib import contextmanager, ExitStack
import hashlib
import json
import os
from pathlib import Path
import secrets
import select
import socket
import socketserver
import subprocess
import tempfile
import threading
import time


def docker(*args, **options):
    return subprocess.check_output(["docker", *args], text=True, **options).strip()


def official_client():
    client = Path(os.environ["NETCATTY_TEST_ET_CLIENT"]).resolve(strict=True)
    assert client.name == "et"
    assert (
        hashlib.sha256(client.read_bytes()).hexdigest()
        == "2f1b3a4fdda433246783b46669d8099707808a27b74f661acf80af24ec4d7d6d"
    )
    return client


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


@contextmanager
def relay(port, path, listen=0):
    sessions = set()
    lock = threading.Lock()
    count = 0

    class Forward(socketserver.BaseRequestHandler):
        def handle(self):
            nonlocal count
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=2) as upstream:
                    pair = self.request, upstream
                    with lock:
                        sessions.add(pair)
                        count += 1
                        temporary = path.with_suffix(".tmp")
                        temporary.write_text(str(count))
                        temporary.replace(path)
                    try:
                        while True:
                            for source in select.select(pair, [], [], 1)[0]:
                                data = source.recv(65536)
                                if not data:
                                    return
                                (upstream if source is self.request else self.request).sendall(data)
                    finally:
                        with lock:
                            sessions.discard(pair)
            except OSError:
                pass

    class Server(socketserver.ThreadingTCPServer):
        allow_reuse_address = True
        daemon_threads = True

    with Server(("127.0.0.1", listen), Forward) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()

        def drop():
            with lock:
                for pair in sessions:
                    for sock in pair:
                        try:
                            sock.shutdown(socket.SHUT_RDWR)
                        except OSError:
                            pass

        stop = threading.Event()

        def monitor():
            trigger = path.with_suffix(".drop")
            while not stop.wait(0.08):
                if trigger.exists():
                    trigger.unlink()
                    drop()

        watcher = threading.Thread(target=monitor, daemon=True)
        watcher.start()
        try:
            yield server.server_address[1], drop
        finally:
            stop.set()
            watcher.join()
            drop()
            server.shutdown()
            thread.join()


@contextmanager
def service(*, check_copy=False):
    with ExitStack() as cleanup:
        home = Path(cleanup.enter_context(tempfile.TemporaryDirectory(prefix="netcatty-et-")))
        ssh_port, server_port = free_port(), free_port()
        et_port, drop = cleanup.enter_context(relay(server_port, home / "primary.count"))
        image = os.environ.get("NETCATTY_TEST_ET_IMAGE", "netcatty-gpui-et:v6-repeatable")
        cid = docker("run", "--network=host", "-d", "--entrypoint", "sleep", image, "infinity")
        cleanup.callback(docker, "rm", "-f", cid)
        password = secrets.token_urlsafe(24)
        docker(
            "exec",
            "-i",
            cid,
            "sh",
            "-eu",
            input=f"""
mkdir -p /run/sshd
ssh-keygen -A >/dev/null
useradd -m -s /bin/bash etlab
echo 'etlab:{password}' | chpasswd
cat >>/home/etlab/.bashrc <<'BASH'
if test -n "$ET_VERSION"; then printf '%s %s\\n' "$$" "$(tty)" > /tmp/et-shell-ready; fi
BASH
/usr/sbin/sshd -E /tmp/et-sshd -p {ssh_port} -o ListenAddress=127.0.0.1 -o PasswordAuthentication=yes -o LogLevel=VERBOSE
""",
        )
        docker(
            "exec",
            "-d",
            cid,
            "/usr/local/bin/etserver",
            "--bindip=127.0.0.1",
            "--port=" + str(server_port),
            "--telemetry=false",
            "--logdir=/tmp",
        )
        for attempt in range(100):
            rows = docker("exec", cid, "cat", "/proc/net/tcp")
            if any(f"0100007F:{server_port:04X}" in row and " 0A " in row for row in rows.splitlines()):
                break
            time.sleep(0.08)
        else:
            raise RuntimeError("ET server did not start listening")
        host = {
            "id": "etcase",
            "label": "ET loopback",
            "hostname": "127.0.0.1",
            "protocol": "ssh",
            "etEnabled": True,
            "port": ssh_port,
            "etPort": et_port,
            "username": "etlab",
            "password": password,
            "authMethod": "password",
            "os": "linux",
            "tags": [],
        }
        if check_copy:
            second, _ = cleanup.enter_context(relay(server_port, home / "edited.count"))
            default, _ = cleanup.enter_context(relay(server_port, home / "default.count", 2022))
            alternate, _ = cleanup.enter_context(relay(ssh_port, home / "different-ssh.count"))
            (home / "ports.json").write_text(
                json.dumps({"second": second, "default": default, "altssh": alternate})
            )
        yield cid, host, home, drop


def reference(source, *, copy, deleted=False):
    with ExitStack() as cleanup:
        cid, host, home, _ = cleanup.enter_context(service(check_copy=copy or deleted))
        binary = official_client()
        actual = source / "resources/et/linux-x64/et"
        if actual.exists():
            assert (
                hashlib.sha256(actual.read_bytes()).digest() == hashlib.sha256(binary.read_bytes()).digest()
            )
        else:
            actual.parent.mkdir(exist_ok=True, parents=True)
            actual.symlink_to(binary)
            cleanup.callback(actual.unlink)
        env = dict(
            os.environ,
            NETCATTY_ET_LAB=cid,
            NETCATTY_ET_DIR=str(home),
            NETCATTY_CWD_FIXTURE=json.dumps([host]),
        )
        env["NETCATTY_ET_DELETED"] = "1" if deleted else "0"
        runner = "restore-cwd-reference.cjs"
        if copy:
            env["NETCATTY_ET_COPY"] = "1"
            runner = "remote-copy-reference.cjs"
        subprocess.run(
            ["xvfb-run", "-a", "node", Path(__file__).with_name(runner), source], env=env, check=True
        )
