"""Run native shell/SFTP/forward idle and retry checks against disposable OpenSSH."""

import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time

LAB = Path(os.environ.get("NETCATTY_TEST_LAB", Path(__file__).resolve().parent))
sys.path.insert(0, str(LAB))
fixture = runpy.run_path(str(LAB / "remote-copy-x11.py"))
docker, openssh = fixture["docker"], fixture["openssh"]
PREFIX = "ssh::pool::live_channels::"


def cargo_binary():
    output = subprocess.check_output([
        "cargo", "+1.100.1", "test", "--locked", "-p", "netcatty-transport", "--lib", "--no-run",
        "--message-format=json-render-diagnostics",
    ], cwd=LAB.parent.parent, text=True)
    for line in output.splitlines():
        item = json.loads(line)
        if item.get("executable") and item.get("target", {}).get("name") == "netcatty_transport":
            return item["executable"]
    raise RuntimeError("Cargo did not emit the transport test executable")


def environment(port, password):
    return dict(os.environ, NETCATTY_TTL_TEST_PORT=str(port), NETCATTY_TTL_TEST_PASSWORD=password)


def authentications(container):
    log = docker("exec", container, "cat", "/tmp/remote-copy-sshd.log")
    return sum(line.startswith("Accepted password for nctclone ") for line in log.splitlines())


def restart_listener(container, policy):
    # Existing authenticated children retain the old policy until they disconnect.
    docker("exec", "-i", container, "sh", "-eu", input=f"""
kill "$(cat /run/sshd.pid)"
for i in $(seq 1 100); do [ ! -f /run/sshd.pid ] && break; sleep .01; done
/usr/sbin/sshd -E /tmp/remote-copy-sshd.log -p 22 -p 2222 -o AllowTcpForwarding={policy} -o PasswordAuthentication=yes -o LogLevel=VERBOSE
""")


def run(binary):
    with openssh() as (container, port, _, password):
        subprocess.run([
            binary, "--ignored", "--exact", PREFIX + "ssh_shell_files_and_forward_obey_idle_ttl",
        ], env=environment(port, password), check=True, timeout=165)
        assert authentications(container) == 2, "expected two ordinary logins only"

    with tempfile.TemporaryDirectory() as directory, openssh() as (container, port, _, password):
        restart_listener(container, "local")
        sync = Path(directory)
        env = environment(port, password)
        env["NETCATTY_TTL_TEST_SYNC"] = directory
        with subprocess.Popen([
            binary, "--ignored", "--exact", PREFIX + "retry_remote_bind_without_retrying_local_bind",
        ], env=env) as child:
            try:
                deadline = time.monotonic() + 15
                while not (sync / "ready").exists():
                    if child.poll() is not None or time.monotonic() > deadline:
                        raise AssertionError("The remote forwarding policy check did not start")
                    time.sleep(.03)
                assert authentications(container) == 1, "local bind failure triggered a new login"
                restart_listener(container, "yes")
                (sync / "resumed").touch()
                assert child.wait(timeout=25) == 0
                assert authentications(container) == 2, "expected one retry of the denied remote bind"
            finally:
                if child.poll() is None:
                    child.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("test_binary", nargs="?", type=Path)
    args = parser.parse_args()
    run(str(args.test_binary.resolve()) if args.test_binary else cargo_binary())
