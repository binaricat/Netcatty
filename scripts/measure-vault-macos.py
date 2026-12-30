#!/usr/bin/env python3
"""Read a running Netcatty GPUI process's footprint without changing its state.

Leave the app on Vault at a fixed size. For a two-hour run after a session:
    python3 scripts/measure-vault-macos.py PID --minutes 120 > vault.csv

The window size, scale, lock state and workload must be recorded separately.
The high-water mark covers the process lifetime, including active sessions.
"""

import argparse
import csv
import datetime
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import time


def read(*args):
    return subprocess.check_output(args, text=True, env={**os.environ, "LC_ALL": "C"})


def identity(pid):
    result = read("/bin/ps", "-p", pid, "-o", "lstart=,comm=").strip()
    # ps lstart contains five whitespace-separated date/time fields; the
    # remaining comm field can be an app path containing spaces.
    fields = result.split(maxsplit=5)
    if len(fields) != 6:
        raise ValueError("expected a running Netcatty process")
    exe = Path(fields[5])
    if exe.name == "netcatty-gpui":
        # Preserve the development binary/older local preview measurement.
        return result
    if exe.parts[-3:] == ("Contents", "MacOS", "Netcatty"):
        try:
            info = plistlib.loads((exe.parent.parent / "Info.plist").read_bytes())
        except (OSError, ValueError, plistlib.InvalidFileException):
            info = {}
        if info.get("NetcattyNativeRuntime") == "gpui" and info.get("CFBundleExecutable") == "Netcatty":
            return result
    raise ValueError("expected a running native Netcatty process")


def measurements(report):
    def counter(name):
        match = re.search(rf"^\s*{name}:\s+(\d+) B\s*$", report, re.MULTILINE)
        if not match:
            raise ValueError(f"footprint did not report {name} in bytes")
        return int(match[1])

    surfaces = graphics = heap = 0
    for line in report.splitlines():
        fields = line.split(maxsplit=7)
        if len(fields) != 8 or fields[1] != "B" or not fields[0].isdigit():
            continue
        category = fields[7].strip()
        size = int(fields[0])
        if category == "IOSurface":
            surfaces += size
        elif category.endswith("(graphics)"):
            graphics += size
        elif category.startswith("Malloc "):
            heap += size
    return [round(n / 1048576, 3) for n in (
        counter("phys_footprint"), surfaces, graphics, heap, counter("phys_footprint_peak")
    )]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--minutes", type=int, default=0)
    args = parser.parse_args()
    if sys.platform != "darwin" or args.pid <= 0 or args.minutes < 0:
        parser.error("requires macOS, a positive PID and a non-negative duration")
    pid = str(args.pid)
    writer = csv.writer(sys.stdout)
    original = identity(pid)
    writer.writerow(["local_time", "elapsed_s", "total_MiB", "surfaces_MiB",
                     "graphics_MiB", "malloc_MiB", "lifetime_peak_MiB"])
    start = time.monotonic()
    for minute in range(args.minutes + 1):
        time.sleep(max(0, start + minute * 60 - time.monotonic()))
        if identity(pid) != original:
            raise ValueError("process restarted")
        values = measurements(read("/usr/bin/footprint", "-f", "bytes", pid))
        writer.writerow([datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
                         round(time.monotonic() - start, 2), *values])
        sys.stdout.flush()


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        sys.exit(str(error))
