"""Exercise actual transfer or publish failure, cleanup, and saving again from the same editor."""

import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys

wait = runpy.run_path(str(Path(__file__).with_name("sftp-external-same-save.py")))[
    "wait"
]


def verify(profile, container, show_error=lambda: None, show_success=lambda: None):
    mode = os.environ["NETCATTY_SFTP_SIDEBAR_CASE"]
    sticky = mode == "external-save-permission"
    target_change = mode == "external-save-target-change"
    reference = "NETCATTY_SFTP_SIDEBAR_SPEC" in os.environ
    directory = "/home/nctclone"
    target = directory + "/opens-probe.txt"
    log = "/tmp/netcatty-sftp-requests.log"

    def server(*args):
        return subprocess.check_output(
            ["docker", "exec", container, *args], text=True
        ).strip()

    def files():
        return set(server("ls", "-A", directory).splitlines())

    record = json.loads(next(profile.glob("started-*.json")).read_text())
    assert record["bytes"] == "one\n" and Path(record["path"]).read_bytes() == b"one\n"
    original = server("sha256sum", target)
    initial_files = files()
    offset = len(server("cat", log).splitlines())

    def requests():
        return server("cat", log).splitlines()[offset:]

    def save(contents):
        command = profile / f"write-{record['pid']}"
        incoming = command.with_suffix(".new")
        incoming.write_bytes(contents)
        incoming.replace(command)
        wait("same external program saved its temp", lambda: not command.exists())

    def set_limits(size):
        # Also cover already-connected transfer workers. A newly started worker inherits
        # the same limit in sftp-sidebar-read-gate.py while netcatty-limit-active exists.
        script = """
import resource,sys
try:
    pid=int(sys.argv[1])
    _,hard=resource.prlimit(pid,resource.RLIMIT_FSIZE)
    resource.prlimit(pid,resource.RLIMIT_FSIZE,(int(sys.argv[2]),hard))
except ProcessLookupError:
    pass
"""
        for worker in server("sh", "-c", "ps -C sftp-server -o pid= || true").split():
            subprocess.run(
                [
                    "docker",
                    "exec",
                    "-u",
                    "nctclone",
                    container,
                    "python3",
                    "-c",
                    script,
                    worker,
                    str(size),
                ],
                check=True,
            )

    save(b"X" * (8 * 1024 * 1024))
    held = wait(
        "first remote file opened for write",
        lambda: server(
            "sh", "-c", "test ! -f /tmp/stalled-transfer || cat /tmp/stalled-transfer"
        ),
    )
    try:
        opened = next(
            line
            for line in requests()
            if re.search(r'open ".+" flags (?:WRITE|READ,WRITE)', line)
        )
        if target_change:
            assert '.part" flags' in opened, opened
            # A different process edits the same inode while the app's upload is parked.
            # SFTP v3 exposes no ctime; restore the timestamps down to nanoseconds.
            fingerprint = "%i %s %y %a %u %g"
            before = server("stat", "-c", fingerprint, target)
            server(
                "python3",
                "-c",
                "import os,sys; from pathlib import Path; p=Path(sys.argv[1]); "
                "s=p.stat(); assert p.read_bytes()==b'one\\n'; p.write_bytes(b'two\\n'); "
                "os.utime(p,ns=(s.st_atime_ns,s.st_mtime_ns))",
                target,
            )
            assert server("stat", "-c", fingerprint, target) == before
            updated = server("sha256sum", target)
            assert updated != original
            print(
                "Metadata unchanged (inode, size, mtime, mode, uid, gid):",
                before,
                "SHA-256 before/after:",
                original.split()[0],
                updated.split()[0],
                flush=True,
            )
        elif sticky:
            # The target belongs to root. Sticky permits removing the editor's stage but
            # denies replacing the existing target, despite its ordinary write permissions.
            server("chmod", "1777", directory)
        else:
            server("touch", "/tmp/netcatty-limit-active")
            set_limits(1024 * 1024)
    finally:
        server("kill", "-CONT", held)
    if opened.startswith(f'open "{target}"'):
        wait(
            "direct writer closed",
            lambda: any(
                re.search(r'close ".+" bytes read 0 written [1-9]', line)
                for line in requests()
            ),
        )
    else:
        if target_change:
            wait(
                "server received the complete 8 MiB staging file",
                lambda: any(
                    '.part" bytes read 0 written 8388608' in line for line in requests()
                ),
            )
        else:
            error = "Permission denied" if sticky else "Failure"
            wait(
                "OpenSSH rejected the operation",
                lambda: any("sent status " + error in line for line in requests()),
            )
        wait(
            "server removed the failed stage",
            lambda: any(
                'remove name "' in line and '.part"' in line for line in requests()
            ),
        )
    observed = list(
        dict.fromkeys(
            s
            for s in requests()
            if any(
                word in s
                for word in (
                    "open ",
                    "rename old",
                    "sent status",
                    "remove name",
                    "written ",
                )
            )
        )
    )
    print(
        "Failed save requests",
        observed,
        "left",
        sorted(files() - initial_files),
        flush=True,
    )
    assert server("sha256sum", target) == (updated if target_change else original), (
        "failed save changed the remote target"
    )
    if target_change:
        assert not any("rename old" in line for line in requests()), requests()
        if not reference:
            # Verify the original was read on each side of the paused upload.
            assert requests().count(f'close "{target}" bytes read 4 written 0') >= 2, (
                requests()
            )
    surviving = files() - initial_files
    if sticky and reference:
        # OpenSSH's v3 rename fallback can create the hard link before sticky rejects
        # removing the old directory entry. The release leaves this reference behind.
        assert len(surviving) == 1 and next(iter(surviving)).startswith(
            ".netcatty-backup-"
        ), surviving
        backup = directory + "/" + next(iter(surviving))
        assert server("stat", "-c", "%i", target) == server("stat", "-c", "%i", backup)
    else:
        assert not surviving, surviving
    show_error()
    if sticky:
        server("chmod", "0777", directory)
    elif not target_change:
        server("rm", "/tmp/netcatty-limit-active")
        set_limits(-1)
    save(b"saved-after-retry")
    wait(
        "fresh contents from the original editor reached remote disk",
        lambda: server(
            "sh",
            "-c",
            'test "$(wc -c < "$1")" -eq 17 && cat "$1" || true',
            "sh",
            target,
        )
        == "saved-after-retry",
    )
    wait(
        "retry cleaned its own stage and backup",
        lambda: files() == initial_files,
    )
    assert len(list(profile.glob("started-*.json"))) == 1
    show_success()
    print(
        "The expected destination survived and the same external application saved again; additional files after retry:",
        sorted(files() - initial_files),
        flush=True,
    )


if __name__ == "__main__":
    verify(Path(sys.argv[1]), sys.argv[2])
