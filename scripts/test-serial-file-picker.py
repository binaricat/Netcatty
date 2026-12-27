#!/usr/bin/env python3
"""Verify the actual macOS send dialog opens in the serial transfer's remembered folder."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
SEND_DIRECTORY = "netcatty_terminal_ymodem_send_dir_v1"


def main():
    if sys.platform != "darwin":
        raise SystemExit("This test requires a macOS desktop.")
    binary = Path(sys.argv[1]).resolve(strict=True) if len(sys.argv) > 1 else ROOT / "target/debug/netcatty-gpui"
    with tempfile.TemporaryDirectory(prefix="netcatty-serial-picker-") as directory:
        work = Path(directory)
        bundle = work / "Netcatty GPUI.app"
        profile = work / "profile"
        folder = work / "Firmware folder with spaces"
        profile.mkdir()
        folder.mkdir()
        (folder / "serial-fixture.bin").write_bytes(b"Serial picker fixture")
        settings = profile / "settings.json"
        settings.write_text(json.dumps({"localUi": {SEND_DIRECTORY: str(folder)}}))
        driver = work / "serial-picker"
        subprocess.run(["swiftc", ROOT / "scripts/test-serial-file-picker.swift", "-o", driver], check=True)
        subprocess.run([sys.executable, ROOT / "scripts/stage-native-app.py",
                        "--binary", binary, "--output", bundle], check=True)
        env = dict(os.environ, NETCATTY_UI_TEST_PROFILE=str(profile), NETCATTY_UI_TEST_SERIAL_PICKER="1")
        child = subprocess.Popen([bundle / "Contents/MacOS/netcatty-gpui"], cwd=work, env=env)
        try:
            subprocess.run([driver, str(child.pid), folder.name], check=True, timeout=45)
            receipt = profile / "serial-picker-receipt"
            deadline = time.monotonic() + 5
            while not receipt.exists() and time.monotonic() < deadline:
                time.sleep(.05)
            assert receipt.read_text() == "cancelled"
            assert json.loads(settings.read_text())["localUi"][SEND_DIRECTORY] == str(folder)
            print("Cancel reached the application and preserved the previous send folder.")
        finally:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=8)


if __name__ == "__main__":
    main()
