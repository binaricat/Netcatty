"""Release two live external editors together and verify both real OpenSSH writes."""

import hashlib
import os
import json
from pathlib import Path
import re
import subprocess
import sys
import time


def wait(description, check):
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        val = check()
        if val:
            return val
        time.sleep(0.05)
    raise AssertionError("Timed out waiting for " + description)


def verify(profile, container):
    def server(*args):
        return subprocess.check_output(
            ["docker", "exec", container, *args], text=True
        ).strip()

    receipts = [
        json.loads(f.read_text()) for f in sorted(profile.glob("started-*.json"))
    ]
    assert len(receipts) == 2 and len({r["path"] for r in receipts}) == 2
    cross_source = (
        os.environ.get("NETCATTY_SFTP_SIDEBAR_CASE") == "external-cross-source"
    )
    if cross_source:
        auth = server("cat", "/tmp/remote-copy-sshd.log")
        terminals = re.findall(r"Starting session: shell.* from \S+ port (\d+)", auth)
        endpoints = re.findall(r"Connection from \S+ port \d+ on \S+ port (\d+)", auth)
        same_port = os.environ.get("NETCATTY_SFTP_CROSS_PORT") == "same"
        expected_ports = {"22"} if same_port else {"22", "2222"}
        assert len(set(terminals)) >= 2 and set(endpoints) == expected_ports, (
            terminals,
            endpoints,
        )
        assert len(re.findall(r"Accepted password for nctclone from ", auth)) >= 2
        print(
            "Separate authenticated SSH TCP sources",
            terminals,
            "remote listener ports",
            endpoints,
            flush=True,
        )
        monitor = Path(__file__).with_name("sftp-external-publish-events.py")
        subprocess.run(
            ["docker", "cp", str(monitor), container + ":/tmp/observe-publish.py"],
            check=True,
        )
        subprocess.run(
            ["docker", "exec", "-d", container, "python3", "/tmp/observe-publish.py"],
            check=True,
        )
        wait(
            "watching actual remote directory moves",
            lambda: server(
                "sh", "-c", "test ! -f /tmp/netcatty-publish-events || echo ready"
            ),
        )
    log = "/tmp/netcatty-sftp-requests.log"
    before = server("cat", log).splitlines()
    hashes = {}
    sizes = (
        (8 * 1024 * 1024, 12 * 1024 * 1024)
        if cross_source
        else (12 * 1024 * 1024, 8 * 1024 * 1024)
    )
    if cross_source:
        (profile / f"delay-{receipts[1]['pid']}").touch()
    for record, size, pattern in zip(receipts, sizes, (b"A", b"B"), strict=True):
        data = pattern * size
        armed = profile / f"armed-{record['pid']}"
        armed.with_suffix(".new").write_bytes(data)
        armed.with_suffix(".new").replace(armed)
        hashes[size] = hashlib.sha256(data).hexdigest()
    # Neither watcher sees a change until the two separate editor processes have read their inputs.
    wait(
        "both editors ready",
        lambda: all((profile / f"ready-{r['pid']}").exists() for r in receipts),
    )
    (profile / "save-together").touch()
    wait(
        "two distinct external saves",
        lambda: all((profile / f"saved-{r['pid']}").exists() for r in receipts),
    )
    started = [int((profile / f"saved-{r['pid']}").read_text()) for r in receipts]
    delta_ms = abs(started[0] - started[1]) / 1_000_000
    assert delta_ms < 300, delta_ms
    assert {
        hashlib.sha256(Path(r["path"]).read_bytes()).hexdigest() for r in receipts
    } == set(hashes.values())
    # The first real write handle has opened. Give the other watcher time to queue its upload.
    held = wait(
        "first real OpenSSH write",
        lambda: server(
            "sh", "-c", "test ! -f /tmp/stalled-transfer || cat /tmp/stalled-transfer"
        ),
    )
    try:
        time.sleep(1.3)
    finally:
        server("kill", "-CONT", held)

    def completed():
        lines = server("cat", log).splitlines()[len(before) :]
        cmds = [
            s
            for s in lines
            if re.search(
                r'(?:open "[^"]+" flags (?:WRITE|READ,WRITE)|close "[^"]+" bytes read \d+ written [1-9]\d*)',
                s,
            )
        ]
        writes = [
            int(m[1]) for s in cmds if (m := re.search(r"close .* written (\d+)", s))
        ]
        return cmds if set(hashes).issubset(writes) else None

    commands = wait("server closed separate writes of 12 MiB and 8 MiB", completed)
    # The release uploads to one staging path per editor, then publishes each result.
    # Direct writers finish at the two CLOSE requests above.
    staging_files = {
        m[1]
        for line in commands
        if (m := re.search(r'close "([^"]+\.part)" bytes read \d+ written [1-9]', line))
    }
    if staging_files:
        assert len(staging_files) == 2, staging_files
        wait(
            "server finished both staged uploads",
            lambda: server(
                "sh",
                "-c",
                'for file do test ! -e "$file" || exit 0; done; echo published',
                "sh",
                *staging_files,
            )
            == "published",
        )
    if cross_source:
        lines = [
            json.loads(line)
            for line in server("cat", "/tmp/netcatty-publish-events").splitlines()
        ]
        starts = {cookie: name for kind, cookie, name in lines if kind & 0x40}
        published = [
            starts[cookie]
            for kind, cookie, name in lines
            if kind & 0x80 and name == "opens-probe.txt" and cookie in starts
        ]
        deleted = [
            name for kind, _, name in lines if kind & 0x200 and name.endswith(".part")
        ]
        expected = {Path(p).name for p in staging_files}
        print(
            "Remote filesystem moved stages onto the destination:",
            published,
            "deleted stages:",
            deleted,
            flush=True,
        )
        assert expected and set(published) | set(deleted) == expected
        assert published and not set(published) & set(deleted)
        assert len(published) == 1 and len(deleted) == 1, (
            "overlapping uploads of the same original must not silently replace one another"
        )
    actual = server("sha256sum", "/home/nctclone/opens-probe.txt").split()[0]
    print(
        "External saves %.1f ms apart. OpenSSH recorded %s. Remote SHA-256 %s; expected %s."
        % (delta_ms, commands, actual, hashes),
        flush=True,
    )
    assert actual in hashes.values(), (
        "remote file contains neither complete external edit"
    )
    return True


if __name__ == "__main__":
    verify(Path(sys.argv[1]), sys.argv[2])
