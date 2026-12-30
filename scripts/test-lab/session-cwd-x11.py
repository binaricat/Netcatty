"""Verify cwd persistence with a native Linux X11 window, two local shells and a disposable OpenSSH server.

Usage: python3 scripts/test-lab/session-cwd-x11.py target/debug/netcatty-gpui
Requires native_x11.py dependencies, xlsatoms, libxcb and the test-lab Docker image.
Set NETCATTY_TEST_SSH_IMAGE to use a different locally available OpenSSH test image.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
from shlex import quote
import subprocess
import time

from native_x11 import native_window, run_private


def docker(*args, **kwargs):
    return subprocess.check_output(["docker", *args], text=True, **kwargs).strip()


@contextmanager
def openssh():
    image = os.environ.get("NETCATTY_TEST_SSH_IMAGE", "netcatty-gpui-test-host:local")
    container = docker("run", "-d", "--entrypoint", "sleep", "-p", "127.0.0.1::22", image, "infinity")
    try:
        password = secrets.token_urlsafe(24)
        docker("exec", "-i", container, "/bin/sh", "-eu", input=f"""
mkdir -p /run/sshd /srv/workdir
ssh-keygen -A >/dev/null
if command -v useradd >/dev/null; then useradd -m -s /bin/sh cwdtest; else adduser -D -s /bin/sh cwdtest; fi
echo 'cwdtest:{password}' | chpasswd
/usr/sbin/sshd -o PasswordAuthentication=yes
""")
        port = int(docker("port", container, "22").rsplit(":", 1)[1])
        yield container, port, password
    finally:
        docker("rm", "-f", container)


def open_host(ui, name):
    ui.key("ctrl+j")
    search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
    ui.type_text(name)
    ui.wait("filtered saved host", lambda: ui.atspi.Text.get_text(search, 0, -1) == name)
    ui.key("Return")
    ui.control("frame", name)
    ui.control("toggle button", "Compose Bar")


def enter(ui, x, command):
    ui.click(x, 410)
    ui.type_text(command)
    ui.key("Return")


OSC = r"""printf '\033]7;file://localhost%s\007' "$PWD" """


def record(ui, x, directory, marker, *, osc=False, slow=False):
    command = ("sleep 1 && " if slow else "") + "cd " + quote(str(directory))
    if osc:
        command += " && " + OSC
    enter(ui, x, command + " && pwd -P > " + quote(str(marker)))
    ui.wait("shell acknowledged cwd", lambda: marker.is_file() and marker.read_text().strip() == str(directory))


def exercise(binary, profile):
    restore = profile / "session-restore.json"
    first, second, third = [profile / name for name in ("first", "second", "third")]
    for directory in (first, second, third):
        directory.mkdir()
    settings = {"settings": {"terminalSettings": {"verifyHostKeys": False},
                             "systemPrefs": {"restoreTerminalCwd": True, "closeToTray": False}}}
    (profile / "settings.json").write_text(json.dumps(settings))
    host = {"id":"cwd-local", "protocol":"local", "label":"Local cwd", "hostname":"localhost", "username":"",
            "tags":[], "os":"linux", "localShell":"/bin/bash", "localShellArgs":["--noprofile", "--norc"],
            "localStartDir":str(first)}

    def save_hosts(hosts):
        (profile / "vault.json").write_text(json.dumps({"schemaVersion":1, "payload":{
            "hosts":hosts, "keys":[], "snippets":[], "syncedAt":0}}))

    def directories():
        if not restore.exists():
            return {}
        state = json.loads(restore.read_text())
        return {sid: pane.get("lastCwd") for workspace in state.get("workspaces", {}).values()
                for sid, pane in workspace["panes"].items()}

    save_hosts([host])
    with native_window(binary) as ui:
        ui.control("frame", "Vaults")
        open_host(ui, "Local cwd")
        record(ui, 640, second, profile / "plain")
        ui.wait("Bare cd without OSC 7 persisted", lambda: str(second) in directories().values())
        enter(ui, 640, OSC)
        left = ui.wait("OSC 7 persisted on an ordinary session", lambda: next(
            (sid for sid, cwd in directories().items() if cwd == str(second)), None))
        print("Explicit OSC 7 persisted", directories(), flush=True)
        ui.key("ctrl+shift+d")
        ui.wait("two independent PTYs", lambda: len(ui.pty_masters()) == 2)
        record(ui, 960, third, profile / "slow", slow=True)
        ui.wait("Slow cd without OSC 7 persisted", lambda: str(third) in directories().values())
        enter(ui, 960, OSC)
        right = ui.wait("second pane persisted its OSC 7 directory", lambda: next(
            (sid for sid, cwd in directories().items() if sid != left and cwd == str(third)), None))
        record(ui, 350, first, profile / "osc", osc=True)
        ui.wait("both panes persisted", lambda: directories() == {left: str(first), right: str(third)})
        stamp = restore.stat().st_mtime_ns
        record(ui, 350, first, profile / "same", osc=True)
        time.sleep(.65)
        assert restore.stat().st_mtime_ns == stamp, "unchanged directory or ordinary output rewrote session restore"
        print("Both panes and unchanged-cwd write suppression", directories(), flush=True)
        # Initiate a native main-window close while the debounced OSC 7 save is pending.
        record(ui, 350, second, profile / "close-pending", osc=True)
        # Allow a rendered frame to consume the shell output while the save timer is pending.
        time.sleep(.09)
        assert directories()[left] == str(first), "close fixture missed the debounced save interval"
        ui.request_close()
        ui.process.wait(timeout=10)
        assert directories() == {left: str(second), right: str(third)}, directories()

    with native_window(binary) as ui:
        ui.wait("both restored local shells", lambda: len(ui.pty_masters()) == 2)
        def live_directories():
            procs = subprocess.check_output(["ps", "-eo", "ppid=,pid=,comm="], text=True).splitlines()
            pids = [pid for ppid, pid, comm in (row.split(None, 2) for row in procs)
                    if ppid == str(ui.process.pid) and comm == "bash"]
            return {Path(f"/proc/{pid}/cwd").resolve() for pid in pids}
        ui.wait("both child processes consumed their one-time restore cd", lambda: live_directories() == {second, third})
        for x, expected, name in [(350, second, "left"), (960, third, "right")]:
            marker = profile / ("restored-" + name)
            enter(ui, x, "pwd -P > " + quote(str(marker)))
            ui.wait("restored real cwd " + name, lambda: marker.exists() and marker.read_text().strip() == str(expected))
        # Leave a delayed change while closing the workspace. A pending save must use live membership.
        marker = profile / "close-tab"
        enter(ui, 350, "sleep .6; cd " + quote(str(first)) + "; " + OSC + "; touch " + quote(str(marker)))
        ui.open_menu(153, 22, "Close")
        ui.wait("closing pane sent OSC 7", marker.exists)
        ui.click_control("menu item", "Close")
        ui.wait("closed tab removed", lambda: not directories())
        time.sleep(.65)
        assert not directories()
        print("Reopened both true working directories and closed the workspace without reviving either pane.", flush=True)

    with openssh() as (container, port, password):
        # Confirm the terminal consumed the remote login shell's output before typing its first command.
        docker("exec", "-i", container, "sh", "-eu", input=r"""
mkdir -p /srv/input-ready
cat >> /home/cwdtest/.profile <<'PROFILE'
cd /srv/input-ready
printf '\033]7;file://localhost%s\007' "$PWD"
PROFILE
""")
        save_hosts([{"id":"cwd-ssh", "protocol":"ssh", "label":"SSH cwd", "hostname":"127.0.0.1",
                     "port":port, "username":"cwdtest", "password":password, "authMethod":"password",
                     "tags":[], "os":"linux"}])
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            open_host(ui, "SSH cwd")
            ui.wait("remote login shell announced its cwd through this terminal", lambda: "/srv/input-ready" in directories().values())
            print("Received remote shell readiness OSC 7 via the GPUI event stream", directories(), flush=True)
            enter(ui, 640, "cd /srv/workdir && " + OSC + " && pwd -P > /tmp/reported")
            ui.wait("real remote shell wrote its directory", lambda: docker("exec", container, "sh", "-c",
                    "test -f /tmp/reported && cat /tmp/reported || true") == "/srv/workdir")
            ui.wait("SSH cwd persisted", lambda: "/srv/workdir" in directories().values())
            print("Real OpenSSH PTY and saved cwd", directories(), flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
