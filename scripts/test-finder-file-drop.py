#!/usr/bin/env python3
"""Copy a disposable file from a real GPUI SFTP window into Finder and verify its bytes."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    if sys.platform != "darwin":
        raise SystemExit("This test needs a macOS desktop and Finder.")
    root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=root / "target/debug/netcatty-gpui",
                        help="Application built with --features ui-tests")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="netcatty-finder-drop-") as temp:
        temp = Path(temp)
        app = temp / "Netcatty GPUI.app"
        driver = temp / "finder-drop"
        subprocess.run(["swiftc", root / "scripts/test-finder-file-drop.swift", "-o", driver], check=True)
        subprocess.run([sys.executable, root / "scripts/stage-native-app.py", "--binary",
                        args.binary.resolve(), "--output", app], check=True)
        profile = temp / "isolated-profile"
        source = profile / "drag-source"
        destination = profile / "drag-destination"
        source.mkdir(parents=True)
        destination.mkdir()
        receipt = source / "drag-receipt.txt"
        receipt.write_bytes(b"Netcatty native Finder drag\n")
        env = dict(os.environ, NETCATTY_UI_TEST_PROFILE=str(profile), NETCATTY_UI_TEST_FINDER_DRAG="1")
        application = subprocess.Popen([app / "Contents/MacOS/netcatty-gpui"], cwd=temp, env=env)
        try:
            subprocess.run([driver, str(application.pid), profile], check=True, timeout=60)
            assert receipt.read_bytes() == (destination / receipt.name).read_bytes()
        finally:
            if application.poll() is None:
                application.terminate()
                application.wait(timeout=8)


if __name__ == "__main__":
    main()
