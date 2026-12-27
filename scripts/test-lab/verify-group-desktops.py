"""Verify group credentials against two disposable desktop services bound to loopback."""
import json
import os
import pathlib
import secrets
import socket
import subprocess
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
IMAGE = os.environ.get("NETCATTY_DESKTOP_TEST_IMAGE", "netcatty-vnc-test:local")


def run(*cmd, **kwargs):
    return subprocess.run(cmd, check=True, text=True, **kwargs)


def main():
    build = run("cargo", "+1.100.1", "test", "-p", "netcatty-gpui", "--features",
                "ui-tests", "--no-run", "--message-format=json", cwd=ROOT, capture_output=True)
    binary = next(a["executable"] for line in build.stdout.splitlines()
                  if (a := json.loads(line)).get("target", {}).get("name") == "netcatty-gpui"
                  and a.get("profile", {}).get("test") and a.get("executable"))
    cid = run("docker", "run", "--rm", "-d", "--entrypoint", "sleep", "-p", "127.0.0.1::3389",
              "-p", "127.0.0.1::5900", IMAGE, "900", capture_output=True).stdout.strip()
    try:
        def execute(*cmd, **kwargs):
            return run("docker", "exec", "-i", cid, *cmd, **kwargs)

        # Install RDP only in this temporary container when the VNC image lacks it.
        execute("sh", "-ec", "if ! command -v xrdp >/dev/null; then apt-get update -qq; "
                "DEBIAN_FRONTEND=noninteractive apt-get install -yq --no-install-recommends "
                "xrdp xorgxrdp xserver-xorg-core xterm >/dev/null; fi")
        execute("sh", "-ec", "useradd -m -s /bin/bash groupfixture; "
                "printf 'exec xterm\n' >/home/groupfixture/.xsession; chown groupfixture /home/groupfixture/.xsession; "
                "mkdir -p /run/xrdp/sockdir; chown -R xrdp:xrdp /run/xrdp; adduser xrdp ssl-cert >/dev/null")
        rdp_pw = secrets.token_urlsafe(24)
        vnc_pw = secrets.token_urlsafe(6)[:8]
        execute("chpasswd", input="groupfixture:" + rdp_pw + "\n")
        execute("sh", "-ec", "umask 077; tigervncpasswd -f >/tmp/group-vnc-password", input=vnc_pw + "\n")
        run("docker", "exec", "-d", cid, "Xtigervnc", ":33", "-geometry", "960x720", "-rfbport", "5900",
            "-localhost", "no", "-SecurityTypes", "VncAuth", "-PasswordFile", "/tmp/group-vnc-password")
        execute("/usr/sbin/xrdp-sesman")
        run("docker", "exec", "-d", cid, "/usr/sbin/xrdp", "--nodaemon")
        ports = {}
        for name, internal in [("RDP", "3389/tcp"), ("VNC", "5900/tcp")]:
            port = int(run("docker", "port", cid, internal, capture_output=True).stdout.strip().rsplit(":", 1)[1])
            ports["NETCATTY_" + name + "_TEST_PORT"] = str(port)
            end = time.monotonic() + 10
            while True:
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=1):
                        break
                except OSError:
                    if time.monotonic() > end:
                        raise
                    time.sleep(.1)
        with tempfile.TemporaryDirectory(prefix="nct-group-desktops-") as profile:
            run(binary, "group_desktop_form_identities_open_each_real_remote_desktop", "--ignored",
                "--nocapture", cwd=ROOT, env={**os.environ, **ports, "NETCATTY_RDP_TEST_USER": "groupfixture",
                    "NETCATTY_RDP_TEST_PASSWORD": rdp_pw, "NETCATTY_VNC_TEST_PASSWORD": vnc_pw,
                    "NETCATTY_DATA_DIR": profile})
    finally:
        run("docker", "stop", "-t", "0", cid, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
