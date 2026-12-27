"""Verify ET terminal drops against an unprivileged loopback OpenSSH and etserver."""
from contextlib import contextmanager
import getpass
import json
import os
from pathlib import Path
import runpy
import shlex
import subprocess
import sys
import time

from et_loopback import free_port, official_client
from native_x11 import run_private

drop_paths = runpy.run_path(str(Path(__file__).with_name("terminal-drop-x11.py")))["drop_paths"]


@contextmanager
def process(args, log, env=None):
    with log.open("w+") as output:
        child = subprocess.Popen(args, stdout=output, stderr=output, env=env)
        try:
            yield child
        except Exception:
            output.seek(0)
            print(log.name, output.read()[-4500:], flush=True)
            raise
        finally:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


class Terminal:
    def __init__(self, child):
        self.child = child
        self.window = self.wait("native X11 window", lambda: self.xdo("search", "--onlyvisible", "--pid", child.pid))
        self.xdo("windowfocus", "--sync", self.window)

    @staticmethod
    def xdo(*args):
        return subprocess.run(["xdotool", *map(str, args)], capture_output=True,
                              text=True, check=args[0] != "search").stdout.strip()

    def wait(self, label, check):
        deadline = time.monotonic() + 20
        while self.child.poll() is None and time.monotonic() < deadline:
            if value := check():
                return value
            time.sleep(.12)
        raise AssertionError(f"{label} (application exit status {self.child.poll()})")

    def command(self, text):
        self.xdo("windowfocus", "--sync", self.window)
        self.xdo("mousemove", "--window", self.window, 540, 390, "click", 1)
        self.xdo("type", "--clearmodifiers", "--delay", 10, "--", text)
        self.xdo("key", "--clearmodifiers", "Return")


def exercise(binary, profile):
    kind = os.environ.get("NETCATTY_TEST_ET_DROP_CASE", "direct")
    assert kind in ("direct", "flagged")
    server_dir = Path(os.environ["NETCATTY_TEST_ET_SERVER_DIR"]).resolve(strict=True)
    client = official_client()
    rz = Path(os.environ["NETCATTY_TEST_RZ_CLIENT"]).resolve(strict=True)
    user = getpass.getuser()
    root = profile / "fixture"
    root.mkdir()
    key, host_key = root / "identity", root / "host"
    for dest in (key, host_key):
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", dest], check=True)
    identity = dict(id="test-key", label="Temporary test key", type="ED25519", source="imported",
                    privateKey=key.read_text(), publicKey=key.with_suffix(".pub").read_text(),
                    category="key", created=100)
    ssh_port, et_port = free_port(), free_port()
    wrappers = root / "bin"
    wrappers.mkdir()
    fifo = root / "et.sock"
    started = root / "etterminal-started"
    terminal = wrappers / "etterminal"
    terminal.write_text("#!/bin/sh\n: > " + shlex.quote(str(started)) + "\nexec "
                        + shlex.join([str(server_dir / "etterminal"), f"--serverfifo={fifo}", f"--logdir={root}"])
                        + ' "$@"\n')
    receiver = wrappers / "rz"
    receiver.write_text("#!/bin/sh\ntty > \"$PWD/rz-receipt\"\nexec " + shlex.quote(str(rz)) + ' "$@"\n')
    for program in (terminal, receiver):
        program.chmod(0o700)
    path = os.pathsep.join((str(wrappers), str(client.parent), os.environ["PATH"]))
    config = root / "sshd_config"
    config.write_text("\n".join([f"Port {ssh_port}", "ListenAddress 127.0.0.1", f"HostKey {host_key}",
                                 f"PidFile {root}/ssh.pid", f"AuthorizedKeysFile {key}.pub", "StrictModes no",
                                 "UsePAM no", "AuthenticationMethods publickey", "PasswordAuthentication no",
                                 "UseDNS no", "LogLevel VERBOSE", f"AllowUsers {user}", f"SetEnv PATH={path}",
                                 "Subsystem sftp internal-sftp", ""]))
    host = dict(id=kind, label=f"ET {kind}", hostname="127.0.0.1", protocol="et" if kind == "direct" else "ssh",
                port=ssh_port, etPort=et_port, username=user, authMethod="key", identityFileId=identity["id"],
                sftpFileProtocol="sftp", os="linux", tags=[])
    if kind == "flagged":
        host["etEnabled"] = True
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "keys": [identity], "snippets": []}}))
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "systemPrefs": {"restorePreviousSession": True}, "showSftpTab": False,
        "terminalSettings": {"verifyHostKeys": False, "autocompleteEnabled": False}}}))
    tab = dict(tabId=kind, hostId=kind, title=host["label"], address=host["hostname"], protocol="et", selectedPort=ssh_port)
    archive = profile / "session-restore.json"
    archive.write_text(json.dumps(dict(tabs=[tab], activeTabId=kind, savedAtMs=0)))

    original, changed = root / "reported", root / "unreported"
    original.mkdir()
    changed.mkdir()
    source = root / "first file.txt"
    source.write_text("independent external file contents")
    client_env = dict(os.environ, PATH=path, NO_AT_BRIDGE="1")
    ssh_args = ["/usr/sbin/sshd", "-D", "-e", "-f", str(config)]
    et_args = [str(server_dir / "etserver"), f"--port={et_port}", "--bindip=127.0.0.1",
               f"--serverfifo={fifo}", f"--logdir={root}", "--telemetry=false", "--logtostdout"]
    with (process(ssh_args, root / "sshd.log"), process(et_args, root / "etserver.log"),
          process([binary], root / "netcatty.log", client_env) as child):
        ui = Terminal(child)
        ui.wait("real etterminal started from SSH", started.exists)
        time.sleep(2)
        setup = f'sh(){{ PATH={shlex.quote(str(wrappers))}:"$PATH" /bin/sh -c "$2"; }}; '
        announce = r"""printf '\033]7;file://localhost%s\007' "$PWD" """
        ui.command(setup + "cd " + shlex.quote(str(original)) + " && " + announce + "&& tty > ready")
        ui.wait("ET shell received the command", (original / "ready").exists)
        tty = (original / "ready").read_text().strip()
        assert tty.startswith("/dev/pts/"), tty
        ui.wait("the native renderer recorded OSC 7", lambda: str(original) in archive.read_text())
        with drop_paths(ui, [source], 540, 390):
            if kind == "flagged":
                receipt = original / "rz-receipt"
                ui.wait("real rz ran in ET's PTY", lambda: receipt.is_file() and receipt.read_text().strip() == tty)
            output = original / source.name
            ui.wait("physical drop saved the file", lambda: output.is_file() and output.read_bytes() == source.read_bytes())
        if kind == "flagged":
            print("ET enabled on SSH received bytes via rz in", tty, flush=True)
            return
        assert not (original / "rz-receipt").exists()
        second_source = root / "second file.txt"
        second_source.write_text("independent bytes after changing directory")
        ui.command("cd " + shlex.quote(str(changed)) + " && tty > ready")
        ui.wait("ET changed directories without a new OSC 7", (changed / "ready").exists)
        assert (changed / "ready").read_text().strip() == tty
        connection_count = (root / "sshd.log").read_text().count("Starting session: subsystem 'sftp'")
        with drop_paths(ui, [second_source], 540, 390):
            time.sleep(4)
        assert not (original / second_source.name).exists()
        assert not (changed / second_source.name).exists()
        assert (root / "sshd.log").read_text().count("Starting session: subsystem 'sftp'") == connection_count
        ui.command(announce + "&& touch report-ready")
        ui.wait("ET emitted a new OSC 7", (changed / "report-ready").exists)
        output = changed / second_source.name
        with drop_paths(ui, [second_source], 540, 390):
            ui.wait("retried drop reached the new directory",
                    lambda: output.is_file() and output.read_bytes() == second_source.read_bytes())
        assert not (original / second_source.name).exists()
        assert (root / "sshd.log").read_text().count("Starting session: subsystem 'sftp'") > connection_count
        print("Declared ET used SFTP, rejected the stale directory and retried in the newly reported directory", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__, accessibility=False)
