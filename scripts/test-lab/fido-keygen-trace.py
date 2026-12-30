#!/usr/bin/python3
"""Observe real OpenSSH enrollment arguments and outcome, without recording key material."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

args = sys.argv[1:]
trace = Path(os.environ["NETCATTY_FIDO_TRACE"])
if sys.platform != "linux" or list(Path("/dev").glob("hidraw*")):
    sys.exit("The no-device fixture requires Linux without an attached HID authenticator.")
assert not os.environ.get("SSH_SK_PROVIDER"), "The no-device fixture expects the default OpenSSH provider."
argument = lambda key: args[args.index(key) + 1]
record = {
    "algorithm": argument("-t"),
    "options": [args[i+1] for i, value in enumerate(args) if value == "-O"],
    "emptyPass": argument("-N") == "",
    "comment": argument("-C"),
}
if os.environ.get("NETCATTY_FIDO_PENDING") == "1":
    trace.with_suffix(".started").touch()
    deadline = time.monotonic() + 30
    while not trace.with_suffix(".release").exists():
        if time.monotonic() >= deadline:
            sys.exit("Timed out waiting for the enrollment fixture to release the real ssh-keygen.")
        time.sleep(.05)
result = subprocess.run([shutil.which("ssh-keygen"), *args], stderr=subprocess.PIPE)
sys.stderr.buffer.write(result.stderr)
record["deviceMissing"] = b"device not found" in result.stderr.lower()
record["exit"] = result.returncode
with trace.open("a", encoding="utf8") as file:
    print(json.dumps(record), file=file)
sys.exit(result.returncode)
