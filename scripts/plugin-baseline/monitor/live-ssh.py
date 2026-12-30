#!/usr/bin/env python3
"""Real GPUI + unmodified Monitor + disposable, read-only SSH probe target.

Run on macOS from GPUI with python3 -B scripts/plugin-baseline/monitor/live-ssh.py.
Uses only the existing local image from scripts/test-lab/Dockerfile. Optionally
set NETCATTY_TEST_BINARY to an already built GPUI ui-tests executable.
"""
from pathlib import Path
import hashlib
import io
import os
import select
import shutil
import socket
import socketserver
import subprocess
import tarfile
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[3]
SDK = ROOT
REV = "d2fa46fc8c50318e1898b60d85cb168e7276d01b"
IMAGE = "netcatty-gpui-test-host:local"
TEST = "shell::plugin_settings_tests::source_monitor::live_ssh::original_monitor_live_ssh"


def output(*args, cwd=ROOT):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def prepare(work, fixture):
    src = work / "source"
    src.mkdir()
    tar = subprocess.check_output(["git", "-C", ROOT.parent / "netcatty-monitor-plugin",
                                   "archive", REV])
    with tarfile.open(fileobj=io.BytesIO(tar)) as files:
        files.extractall(src, filter="data")
        try:
            subprocess.run(["npm", "ci", "--offline", "--no-audit", "--no-fund",
                            "--ignore-scripts"], cwd=src, check=True)
            subprocess.run(["node", SDK / "packages/plugin-sdk/experiments/react-source/build.mjs",
                            src, fixture / "monitor.ncpkg"], check=True, cwd=ROOT)
            # Only permit the precise read-only commands the pinned version emits.
            # Neither the server nor the harness executes arbitrary plugin commands.
            hashes = output("node", "--import", "tsx", "--input-type=module", "-e", """
                import {createHash} from 'node:crypto';
                const m=await import(process.argv[1]);
                for (const f of [m.buildPrimaryStatsCommand,m.buildLinuxDiskCommand,m.buildGpuProbeCommand])
                    console.log(createHash("sha256").update(f()).digest("hex"));
            """, src / "src/domain/collectors.ts", cwd=SDK).splitlines()
            if len(hashes) != 3 or any(len(h) != 64 or not set(h) <= set("0123456789abcdef") for h in hashes):
                raise RuntimeError("Expected exactly three SHA-256 hashes")
            for file in files:
                if file.isfile() and files.extractfile(file).read() != (src / file.name).read_bytes():
                    raise RuntimeError("Original source changed: " + file.name)
        finally:
            shutil.rmtree(src / "node_modules", ignore_errors=True)
    (work / "revision").write_text(REV + "\n" + hashlib.sha256(
        (fixture / "monitor.ncpkg").read_bytes()).hexdigest() + "\n")
    return "\n".join(f"{digest}) kind={name};;" for digest, name in zip(
        hashes, ("primary", "disk", "gpu")))


# Run the original probes on a real Linux host, with no PTY, no forwarding,
# no host agent, no password login and no access to the user's filesystem.
BOOT = r"""
umask 077
ssh-keygen -q -t ed25519 -N '' -f /run/server
printf '%s\n' "$CLIENT" > /run/client.pub
chmod 644 /run/client.pub
mkdir -p /run/sshd
cat >/run/approved <<'SCRIPT'
#!/bin/sh
case "$(printf '%s' "$SSH_ORIGINAL_COMMAND" | sha256sum | cut -d' ' -f1)" in
COMMAND_HASHES
*) echo denied >>/audit/events; exit 126;;
esac
echo "$kind" >>/audit/events
if [ "$kind" = disk ] && [ -f /audit/hold ]; then
    trap '' HUP PIPE
    reply=$(/bin/sh -c "$SSH_ORIGINAL_COMMAND")
    echo waiting >>/audit/events
    for _ in $(seq 1 150); do
        [ ! -f /audit/release ] || break
        sleep 0.1
    done
    echo late >>/audit/events
    printf '%s\n' "$reply"
    exit 0
fi
exec /bin/sh -c "$SSH_ORIGINAL_COMMAND"
SCRIPT
chmod 755 /run/approved
exec /usr/sbin/sshd -D -e -f /dev/null -h /run/server \
  -o AllowUsers=testuser -o AuthenticationMethods=publickey \
  -o AuthorizedKeysFile=/run/client.pub -o PasswordAuthentication=no \
  -o DisableForwarding=yes -o PermitTTY=no -o ForceCommand=/run/approved
"""


class Relay(socketserver.BaseRequestHandler):
    """Loopback-only connection interruption, with no SSH decryption."""
    def handle(self):
        if self.server.offline.exists():
            return
        try:
            with socket.create_connection(("127.0.0.1", self.server.port), 2) as backend:
                client = self.request
                while not self.server.offline.exists():
                    for source in select.select([backend, client], [], [], .025)[0]:
                        data = source.recv(65536)
                        if not data:
                            return
                        (client if source is backend else backend).sendall(data)
        except OSError:
            return


def run(binary, work, fixture, server):
    offline = server.offline
    (fixture / "port").write_text(str(server.server_address[1]))
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        # Route profile, SSH config and temp files away from the user's home.
        home = fixture / "home"
        home.mkdir()
        env = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "LC_ALL", "TZ")}
        env.update(HOME=str(home), CFFIXED_USER_HOME=str(home), TMPDIR=str(home),
                   NETCATTY_MONITOR_LIVE=str(fixture))
        with (work / "native.log").open("w") as log:
            process = subprocess.run(
                [binary, "--exact", TEST, "--ignored", "--test-threads=1", "--nocapture"],
                cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=120,
            )
        if process.returncode or "test result: ok. 1 passed" not in (work / "native.log").read_text():
            raise RuntimeError("GPUI test failed")
        if offline.exists():
            raise RuntimeError("No network recovery")
    finally:
        server.shutdown()
        thread.join()
        if (work / "native.log").exists():
            print((work / "native.log").read_text(), flush=True)


def main():
    workroot = ROOT / "target/plugin-baseline"
    workroot.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(dir=workroot, prefix="monitor-ssh."))
    print("Results in", work, flush=True)
    binary = os.getenv("NETCATTY_TEST_BINARY") or output(
        "python3", "-B", "scripts/dev-macos.py", "test", "--offline",
        "--print-test-binary").splitlines()[-1]
    if TEST not in output(binary, "--list"):
        raise RuntimeError("Recompile the GPUI ui-tests executable")
    with tempfile.TemporaryDirectory(dir=work) as temp:
        fixture = Path(temp)
        commands = prepare(work, fixture)
        identity = fixture / "identity"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "",
                        "-C", "temporary", "-f", identity], check=True)
        audit = fixture / "audit"
        audit.mkdir()
        (audit / "events").touch()
        (audit / "events").chmod(0o666)
        audit.chmod(0o755)
        container = output("docker", "run", "--pull", "never", "--rm", "-d",
                           "--read-only", "--tmpfs", "/run:exec,nosuid,nodev,mode=755",
                           "--tmpfs", "/tmp:noexec,nosuid,nodev,mode=1777", "--hostname", "test-linux",
                           "--publish", "127.0.0.1::22", "-v", f"{audit}:/audit",
                           "--env", "CLIENT="+identity.with_suffix(".pub").read_text().strip(),
                           "--entrypoint", "/bin/sh", IMAGE, "-ec", BOOT.replace("COMMAND_HASHES", commands))
        try:
            port = int(output("docker", "port", container, "22/tcp").split(":")[-1])
            for _ in range(50):
                try:
                    with socket.create_connection(("127.0.0.1", port), .4) as conn:
                        if conn.recv(30).startswith(b"SSH-"):
                            break
                except OSError:
                    pass
                time.sleep(.1)
            else:
                raise RuntimeError("Isolated SSH fixture did not start")
            public = output("docker", "exec", container, "cat", "/run/server.pub")
            (fixture / "host.pub").write_text(public)
            with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Relay) as server:
                server.daemon_threads = True
                server.port = port
                server.offline = fixture / "offline"
                run(binary, work, fixture, server)
        finally:
            subprocess.run(["docker", "rm", "-f", container], check=True, stdout=subprocess.DEVNULL)
            shutil.copyfile(audit / "events", work / "events")
            print("Commands:", (work / "events").read_text().splitlines())


if __name__ == "__main__":
    main()
