"""Replay original Monitor compare in a private GPUI profile with loopback SSH."""

import contextlib
import importlib.util
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[5]
spec = importlib.util.spec_from_file_location(
    "live", ROOT / "scripts/plugin-baseline/monitor/live-ssh.py"
)
live = importlib.util.module_from_spec(spec)
spec.loader.exec_module(live)
TEST = "shell::plugin_settings_tests::source_monitor::compare::original_monitor_switches_comparison_pairs"

# Keep the pinned package, exact command allowlist and server hardening from
# live-ssh.py. Supply deterministic Linux replies instead of running commands.
REPLIES = r"""
case "$kind" in
    primary)
        if [ -f /audit/hold ]; then
            trap '' HUP PIPE
            echo waiting >>/audit/events
            for _ in $(seq 1 150); do
                [ -f /audit/release ] && break
                sleep .1
            done
            echo late >>/audit/events
        fi
        n=$(grep -c '^primary$' /audit/events)
        echo "OSFAM:linux|CPURAW:$((1500+n*100)) $((800+n*IDLE)) 4 0|CORES:4|MEMINFO:8388608 2097152 262144 1048576 1048576 1048576 2097152 524288 4194304|NET:eth0:$((n*75000)):$((n*9600))|DISKIO:$((100+n));sda:$((n*100)):$((n*20))|PARTITIONIO:|DISKMOUNTS:|HOST:LABEL|OS:Debian 12|KERNEL:6.1.0|UPTIME:$((5000+n))|LOAD:0.40 0.35 0.30"
        ;;
    disk) echo 'DISKS:/:40.0:100.0:40:fs=ext4:/dev/sda1';;
    gpu) exit 0;;
    *) exit 126;;
esac
"""


@contextlib.contextmanager
def endpoint(work, fixture, commands, label, cpu):
    base = fixture / label
    audit = base / "audit"
    audit.mkdir(parents=True)
    (audit / "events").touch()
    (audit / "events").chmod(0o666)
    audit.chmod(0o755)
    before, original = live.BOOT.split('if [ "$kind" = disk ]', 1)
    _, after = original.split("\nSCRIPT\n", 1)
    boot = (before.replace("COMMAND_HASHES", commands)
            + REPLIES.replace("LABEL", label).replace("IDLE", str(100 - cpu))
            + "SCRIPT\n" + after)
    if 'sh -c "$SSH_ORIGINAL_COMMAND"' in boot:
        raise RuntimeError("Unexpected command execution")
    container = live.output(
        "docker", "run", "--pull", "never", "--rm", "-d", "--read-only",
        "--tmpfs", "/run:exec,nosuid,nodev,mode=755", "--memory", "96m",
        "--publish", "127.0.0.1::22", "-v", f"{audit}:/audit",
        "--env", "CLIENT=" + (fixture / "identity.pub").read_text().strip(),
        "--entrypoint", "/bin/sh", live.IMAGE, "-ec", boot,
    )
    try:
        port = int(live.output("docker", "port", container, "22/tcp").split(":")[-1])
        for _ in range(50):
            try:
                with socket.create_connection(("127.0.0.1", port), .4) as conn:
                    if conn.recv(30).startswith(b"SSH-"):
                        break
            except OSError:
                pass
            time.sleep(.1)
        else:
            raise RuntimeError(f"Local SSH fixture did not start: {label}")
        (base / "port").write_text(str(port))
        (base / "host.pub").write_text(live.output("docker", "exec", container, "cat", "/run/server.pub"))
        yield
    finally:
        subprocess.run(["docker", "rm", "-f", container], check=True, stdout=subprocess.DEVNULL)
        shutil.copyfile(audit / "events", work / f"{label}.events")


def main():
    binary = os.getenv("NETCATTY_TEST_BINARY") or live.output(
        "python3", "-B", "scripts/dev-macos.py", "test", "--offline",
        "--print-test-binary").splitlines()[-1]
    if TEST not in live.output(binary, "--list"):
        raise RuntimeError("Recompile the GPUI test binary")
    out = ROOT / "target/plugin-baseline"
    out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(dir=out, prefix="monitor-compare."))
    print("Results in", work, flush=True)
    with tempfile.TemporaryDirectory(dir=work) as temp, contextlib.ExitStack() as stack:
        fixture = Path(temp)
        commands = live.prepare(work, fixture)
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "",
                        "-C", "temporary", "-f", fixture / "identity"], check=True)
        for label, cpu in [("Alpha", 21), ("Bravo", 47), ("Charlie", 69)]:
            stack.enter_context(endpoint(work, fixture, commands, label, cpu))
        home = fixture / "home"
        home.mkdir()
        env = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "LC_ALL", "TZ")}
        env.update(HOME=str(home), CFFIXED_USER_HOME=str(home), TMPDIR=str(home),
                   NETCATTY_MONITOR_COMPARE=str(fixture))
        timeout = 120
        expected = {"closed": 0, "continuous": 0}
        for name in ("NETCATTY_MONITOR_CYCLES", "NETCATTY_MONITOR_SOAK"):
            if name in os.environ:
                count = int(os.environ[name])
                limit = 2400 if name.endswith("SOAK") else 1000
                if not 1 <= count <= limit:
                    raise ValueError(name)
                env[name] = str(count)
                timeout += 15 * count
                expected["closed" if name.endswith("CYCLES") else "continuous"] = count
        command = [binary, "--exact", TEST, "--ignored", "--test-threads=1", "--nocapture"]
        leaks = os.getenv("NETCATTY_MONITOR_LEAKS") == "1"
        if leaks:
            command = ["leaks", "--atExit", "--", *command]
        log = work / "native.log"
        with log.open("w") as stream:
            result = subprocess.run(command, cwd=ROOT, env=env, stdout=stream,
                                    stderr=subprocess.STDOUT, timeout=timeout)
        report = log.read_text()
        print(report, flush=True)
        if result.returncode or "test result: ok. 1 passed" not in report:
            raise RuntimeError("GPUI comparison failed")
        if leaks and "0 leaks for 0 total leaked bytes" not in report:
            raise RuntimeError("Missing clean leaks report")
    if any(expected.values()):
        from stress_report import summarize
        summarize(work, expected)


if __name__ == "__main__":
    main()
