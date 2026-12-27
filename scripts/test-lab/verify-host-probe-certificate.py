#!/usr/bin/env python3
"""Test a signed login from the host editor against a disposable OpenSSH CA."""

import argparse
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[2]
TEST = "shell::host_probe::login::tests::live_host_test_chooses_signed_user_certificate_and_unlocks_key_without_saving"


def test_binary():
    build = subprocess.run(
        ["cargo", "+1.100.1", "test", "-p", "netcatty-gpui", "--features", "ui-tests",
         "--no-run", "--message-format=json"],
        cwd=ROOT, check=True, text=True, stdout=subprocess.PIPE,
    )
    for line in build.stdout.splitlines():
        message = json.loads(line)
        if (message["reason"] == "compiler-artifact" and message["profile"]["test"]
                and message["target"]["name"] == "netcatty-gpui" and message.get("executable")):
            return message["executable"]
    raise RuntimeError("Cargo did not produce the application test binary")


def run(image):
    binary = test_binary()
    with tempfile.TemporaryDirectory(prefix="netcatty-test-ca-") as directory:
        root = Path(directory)
        key, ca = root / "user", root / "ca"
        phrase = secrets.token_urlsafe(32)
        for private_key, password in [(key, phrase), (ca, "")]:
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", password,
                            "-f", private_key], check=True)
        subprocess.run(["ssh-keygen", "-q", "-s", ca, "-I", "netcatty-host-test",
                        "-n", "testuser", "-V", "-1m:+10m", key.with_suffix(".pub")], check=True)
        container = subprocess.check_output(
            ["docker", "run", "--rm", "-d", "--publish", "127.0.0.1::22", "--volume",
             f"{ca}.pub:/etc/ssh/netcatty_test_ca.pub:ro", "--entrypoint", "/bin/sh",
             image, "-ec", "ssh-keygen -A && exec /usr/sbin/sshd -D -e "
             "-o TrustedUserCAKeys=/etc/ssh/netcatty_test_ca.pub -o AuthorizedKeysFile=none "
             "-o PasswordAuthentication=no -o KbdInteractiveAuthentication=no"],
            text=True,
        ).strip()
        try:
            endpoint = subprocess.check_output(["docker", "port", container, "22/tcp"], text=True)
            port = int(endpoint.strip().rsplit(":", 1)[1])
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=1) as connection:
                        if connection.recv(255).startswith(b"SSH-"):
                            break
                except OSError:
                    pass
                time.sleep(0.1)
            else:
                raise RuntimeError("The isolated SSH server did not start")

            env = dict(os.environ, NETCATTY_PROBE_CERT_PORT=str(port),
                       NETCATTY_PROBE_CERT_KEY=str(key), NETCATTY_PROBE_CERT_PHRASE=phrase,
                       NETCATTY_PROBE_CERT_FILE=str(root / "user-cert.pub"))
            result = subprocess.run([binary, "--exact", TEST, "--ignored", "--nocapture"],
                                    cwd=ROOT, env=env, text=True, stdout=subprocess.PIPE)
            print(result.stdout, end="")
            result.check_returncode()
            if "1 passed; 0 failed;" not in result.stdout:
                raise RuntimeError("The signed-certificate window test did not run")
        finally:
            subprocess.run(["docker", "rm", "-f", container], stdout=subprocess.DEVNULL, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", default="netcatty-gpui-test-host:local")
    run(parser.parse_args().image)
