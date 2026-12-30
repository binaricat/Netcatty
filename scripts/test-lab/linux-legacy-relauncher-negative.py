#!/usr/bin/env python3
"""Run only as the disposable nonroot user in an isolated installed-package lab."""
import os
from pathlib import Path
import subprocess

if os.environ.get("NETCATTY_ISOLATED_PACKAGE_TEST") != "1" or os.getuid() == 0:
    raise SystemExit("This test requires an isolated installed-package lab user")
old = "/opt/Netcatty/netcatty"
helper = "/usr/lib/netcatty/netcatty-legacy-relauncher"
assert Path(old).is_symlink() and os.readlink(old) == helper
assert Path(helper).is_file()


def reject(args, match, **kwargs):
    proc = subprocess.run([old, *args], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          timeout=5, check=False, **kwargs)
    assert proc.returncode != 0, "malformed legacy helper invocation accepted"
    assert match in proc.stderr.decode(), proc.stderr.decode()


reject(["--type=relauncher", "--no-sandbox", "---", "/tmp/untrusted-command"],
       "unexpected Electron restart arguments")
# An exact-shaped argv without Electron's inherited acknowledgement pipe must
# not launch GPUI or acknowledge a random caller.
reject(["--type=relauncher", "--no-sandbox", "---", old],
       "restart acknowledgement pipe unavailable")

# An unrelated same-uid Python parent with a genuine write-only fd3 pipe still
# cannot impersonate the genuine old installed, removed Electron parent.
read_fd, write_fd = os.pipe()
read_copy = os.dup(read_fd)
if read_fd != 3:
    os.close(read_fd)
os.dup2(write_fd, 3)
try:
    reject(["--type=relauncher", "--no-sandbox", "---", old, "--arbitrary-untrusted-arg"],
           "unexpected original executable", pass_fds=(3,))
finally:
    os.close(3)
    if write_fd != 3:
        os.close(write_fd)
assert os.read(read_copy, 1) == b"", "unauthorized parent was acknowledged"
os.close(read_copy)
print("Legacy relay negative protocol/pipe/parent cases PASS")
