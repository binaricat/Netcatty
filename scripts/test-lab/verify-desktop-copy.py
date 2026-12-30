"""Exercise native desktop cloning with four real desktop connections and isolated GNOME Keyring.

Usage: /usr/bin/python3 scripts/test-lab/verify-desktop-copy.py target/debug/netcatty-gpui
Build scripts/test-lab/Dockerfile.desktop as netcatty-gpui-desktops:local, or set NETCATTY_DESKTOP_TEST_IMAGE to a local Debian image with Xtigervnc, xrdp, xorgxrdp,
Python, libX11 and xterm. Requires the native X11 test environment, gnome-keyring-daemon,
and secret-tool. The driver creates unique containers, loopback ports, profiles and keyrings.
"""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
IMAGE = os.environ.get("NETCATTY_DESKTOP_TEST_IMAGE", "netcatty-gpui-desktops:local")


def run(*args, **kwargs):
    return subprocess.run(args, check=True, text=True, **kwargs)


@contextmanager
def desktop_service(protocol, tunnel=False):
    internal = 3389 if protocol == "rdp" else 5900
    container = run(
        "docker",
        "run",
        "--rm",
        "-d",
        "--entrypoint",
        "sleep",
        "-p",
        f"127.0.0.1::{internal}",
        *(["-p", "127.0.0.1::22"] if tunnel else []),
        IMAGE,
        "600",
        capture_output=True,
    ).stdout.strip()
    try:

        def execute(*args, **kwargs):
            return run("docker", "exec", "-i", container, *args, **kwargs)

        password = secrets.token_urlsafe(24) if protocol == "rdp" else secrets.token_urlsafe(6)[:8]
        if protocol == "rdp":
            execute(
                "sh",
                "-ec",
                "useradd -m -s /bin/bash copyfixture; mkdir -p /run/xrdp/sockdir; "
                "chown -R xrdp:xrdp /run/xrdp; adduser xrdp ssl-cert >/dev/null; "
                "sed -i 's/^Policy=.*/Policy=Separate/' /etc/xrdp/sesman.ini",
            )
            execute("chpasswd", input="copyfixture:" + password + "\n")
            receiver = HERE / "fixtures" / "vnc-x11-key-receiver.py"
            execute(
                "sh",
                "-c",
                "cat > /tmp/copy-desktop-input.py",
                input=receiver.read_text(),
            )
            execute(
                "sh",
                "-c",
                "cat > /home/copyfixture/.xsession; chown copyfixture /home/copyfixture/.xsession",
                input='#!/bin/sh\nexec python3 -u /tmp/copy-desktop-input.py --desktop-copy > /home/copyfixture/events."$DISPLAY" 2>&1\n',
            )
            execute("/usr/sbin/xrdp-sesman")
            run("docker", "exec", "-d", container, "/usr/sbin/xrdp", "--nodaemon")
        else:
            execute(
                "sh",
                "-ec",
                "umask 077; tigervncpasswd -f >/tmp/vnc-test",
                input=password + "\n",
            )
            run(
                "docker",
                "exec",
                "-d",
                container,
                "Xtigervnc",
                ":33",
                "-geometry",
                "960x720",
                "-rfbport",
                "5900",
                "-localhost",
                "no",
                "-SecurityTypes",
                "VncAuth",
                "-PasswordFile",
                "/tmp/vnc-test",
            )
        port = int(
            run("docker", "port", container, f"{internal}/tcp", capture_output=True)
            .stdout.strip()
            .rsplit(":", 1)[1]
        )
        end = time.monotonic() + 10
        while time.monotonic() < end:
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=1):
                    break
            except OSError:
                time.sleep(0.15)
        else:
            raise RuntimeError(f"Disposable {protocol} service did not start")
        ssh_env = {}
        if tunnel:
            ssh_password = secrets.token_urlsafe(23)
            execute(
                "sh",
                "-ec",
                "useradd -m -s /bin/bash jumpfixture; mkdir -p /run/sshd; ssh-keygen -A >/dev/null",
            )
            execute("chpasswd", input="jumpfixture:" + ssh_password + "\n")
            execute(
                "/usr/sbin/sshd",
                "-E",
                "/tmp/desktop-ssh.log",
                "-o",
                "PasswordAuthentication=yes",
                "-o",
                "AllowTcpForwarding=yes",
                "-o",
                "LogLevel=VERBOSE",
            )
            ssh_port = (
                run("docker", "port", container, "22/tcp", capture_output=True)
                .stdout.strip()
                .rsplit(":", 1)[1]
            )
            ssh_env = {
                "NETCATTY_DESKTOP_SSH_TUNNEL": "1",
                "NETCATTY_DESKTOP_SSH_PORT": ssh_port,
                "NETCATTY_DESKTOP_SSH_PASSWORD": ssh_password,
            }
        yield {
            **ssh_env,
            f"NETCATTY_{protocol.upper()}_TEST_PORT": str(port),
            f"NETCATTY_{protocol.upper()}_TEST_PASSWORD": password,
            "NETCATTY_RDP_TEST_USER": "copyfixture",
            "NETCATTY_RDP_FIXTURE": container,
        }
    finally:
        run("docker", "stop", "-t", "0", container, stdout=subprocess.DEVNULL)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--protocol", choices=("vnc", "rdp"))
    parser.add_argument("--kind", choices=("standalone", "companion"))
    parser.add_argument(
        "--ssh-tunnel",
        action="store_true",
        help="Connect the source companion over OpenSSH, copy to a direct desktop, then close and reopen.",
    )
    args = parser.parse_args()
    for protocol in [args.protocol] if args.protocol else ["vnc", "rdp"]:
        for kind in [args.kind] if args.kind else ["standalone", "companion"]:
            companion = kind == "companion"
            if args.ssh_tunnel and not companion:
                continue
            with desktop_service(protocol, tunnel=args.ssh_tunnel) as fixture:
                env = {
                    **os.environ,
                    **fixture,
                    "NETCATTY_DESKTOP_PROTOCOL": protocol,
                    "NETCATTY_DESKTOP_COMPANION": str(int(companion)),
                    "NETCATTY_DESKTOP_EDIT": str(int(not companion)),
                    "NETCATTY_DESKTOP_KEYRING": "1",
                    "NETCATTY_DESKTOP_DOUBLE": ("copy" if protocol == "rdp" else "duplicate")
                    if companion
                    else "disabled",
                }
                result = subprocess.run(
                    [sys.executable, HERE / "desktop-copy-x11.py", args.binary.resolve()],
                    env=env, text=True, stderr=subprocess.PIPE,
                )
                sys.stderr.write(result.stderr)
                result.check_returncode()
                if " panicked at " in result.stderr:
                    raise AssertionError(f"{protocol} {kind} desktop worker panicked")


if __name__ == "__main__":
    main()
