"""Forced command in an isolated xrdp fixture. Probe only synthetic files."""
import mmap
import os
import time
from pathlib import Path

command = os.environ.get("SSH_ORIGINAL_COMMAND")
if command == "tone":
    os.execv("/usr/bin/python3", ["python3", "/tone.py"])
if command not in {"drive-ro", "drive-rw", "drive-hold"}:
    raise SystemExit("unsupported fixture action")

root = Path.home() / "thinclient_drives"
target = "NCRO" if command == "drive-ro" else "NCRW"
for _ in range(100):
    try:
        names = os.listdir(root)
    except OSError as exc:
        names = []
        issue = str(exc)
    else:
        issue = None
        if target in names:
            break
    time.sleep(0.1)
else:
    print("mount", root.is_mount(), names, issue)
    for log in Path.home().rglob("xrdp-chansrv*.log"):
        for line in log.read_text(errors="replace").splitlines()[-60:]:
            if any(word in line.lower() for word in ("drive","fuse","error","rdpdr")):
                print(line)
    raise SystemExit("unexpected drive list")

folder = root / target
source = folder / "source.txt"
assert source.read_bytes() == b"local fixture"
assert source.stat().st_mtime == 1_700_000_000, source.stat().st_mtime
if command == "drive-ro":
    for operation in (
        lambda: (folder / "denied-dir").mkdir(),
        lambda: source.open("r+b"),
        lambda: (folder / "denied.txt").write_bytes(b"unexpected"),
        lambda: source.write_bytes(b"unexpected"),
        source.unlink,
    ):
        try:
            operation()
        except PermissionError:
            continue
        raise AssertionError("read-only mount allowed modification")
elif command == "drive-hold":
    # Avoid cached pages satisfying the read after revocation.
    fd = os.open(source, os.O_RDONLY | os.O_DIRECT)
    with mmap.mmap(-1, 4096) as buf:
        assert os.preadv(fd, [buf], 0) == 13 and buf[:13] == b"local fixture"
        print("held-direct", flush=True)
        assert input() == "check"
        for _ in range(100):
            if not any(n.startswith(("NCRO", "NCRW")) for n in os.listdir(root)):
                break
            time.sleep(0.05)
        else:
            raise AssertionError("drive still listed")
        try:
            os.preadv(fd, [buf], 0)
        except OSError:
            pass
        else:
            raise AssertionError("old handle still readable")
        finally:
            os.close(fd)
        try:
            source.read_bytes()
        except OSError:
            pass
        else:
            raise AssertionError("new open still readable")
        print("revoked", flush=True)
else:
    reply = folder / "reply.txt"
    reply.write_bytes(b"guest fixture")
    assert reply.read_bytes() == b"guest fixture"
    with reply.open("r+b") as file:
        file.seek(6)
        file.write(b"FIXTURE")
    assert reply.read_bytes() == b"guest FIXTURE"
    sub = folder / "测试目录"
    sub.mkdir()
    nested = sub / "示例.txt"
    nested.write_bytes(b"nested")
    assert nested.read_bytes() == b"nested"
    try:
        with nested.open("xb"):
            raise AssertionError("exclusive create replaced an existing file")
    except FileExistsError:
        pass
    assert nested.read_bytes() == b"nested"
    # Send an explicit end-of-file request. xrdp 0.10.3 opens O_TRUNC
    # as FILE_OPEN without notifying the client of the truncation.
    with nested.open("r+b") as output:
        output.truncate(0)
        output.write(b"new")
    actual = nested.read_bytes()
    assert actual == b"new", (actual, nested.stat().st_size)
    with nested.open("ab") as output:
        output.write(b"-data")
    assert nested.read_bytes() == b"new-data"
    nested.unlink()
    sub.rmdir()
    assert not sub.exists()
    os.utime(reply, (1701000000, 1702000000))
