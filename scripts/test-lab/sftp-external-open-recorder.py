#!/usr/bin/python3
"""A real external file application controlled by a disposable test profile."""

from pathlib import Path
import json
import os
import sys
import time

out = Path(sys.argv[0]).parent
document = Path(sys.argv[1])
receipt = out / f"started-{os.getpid()}.json"
with document.open() as stream:
    record = {"path": str(document), "pid": os.getpid(), "bytes": stream.readline(200)}
receipt.with_suffix(".new").write_text(json.dumps(record))
receipt.with_suffix(".new").replace(receipt)
command = out / f"write-{os.getpid()}"
until = time.monotonic() + 75
armed = out / f"armed-{os.getpid()}"
while out.exists() and document.exists() and time.monotonic() < until:
    if armed.exists():
        data = armed.read_bytes()
        armed.unlink()
        (out / f"ready-{os.getpid()}").touch()
        while (
            not (out / "save-together").exists()
            and out.exists()
            and time.monotonic() < until
        ):
            time.sleep(0.005)
        if not out.exists():
            break
        if (out / f"delay-{os.getpid()}").exists():
            # Let the shorter SSH writer get its real handle before the larger save starts.
            time.sleep(0.14)
        started = time.monotonic_ns()
        document.write_bytes(data)
        saved = out / f"saved-{os.getpid()}"
        saved.with_suffix(".new").write_text(str(started))
        saved.with_suffix(".new").replace(saved)
    if command.exists():
        document.write_bytes(command.read_bytes())
        command.unlink()
    time.sleep(0.04)
