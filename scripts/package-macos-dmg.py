#!/usr/bin/env python3
"""Package an already staged macOS app, keeping its files and signature intact."""
import argparse
import os
import plistlib
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def package(app: Path, output: Path):
    main = app / "Contents/MacOS/Netcatty"
    try:
        info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    except (OSError, ValueError, plistlib.InvalidFileException):
        info = {}
    if (app.suffix != ".app" or not main.is_file() or main.is_symlink()
            or info.get("CFBundleExecutable") != "Netcatty" or info.get("NetcattyNativeRuntime") != "gpui"
            or any((app / name).exists() or (app / name).is_symlink() for name in
                   ("Contents/Resources/app.asar", "Contents/Resources/app.asar.unpacked", "Contents/Frameworks/Electron Framework.framework"))):
        raise ValueError("Expected a staged Netcatty .app")
    if output.suffix != ".dmg" or output.exists() or output.is_symlink():
        raise ValueError("Choose a new .dmg output file")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        root = Path(tmp) / "volume"
        root.mkdir()
        subprocess.run(["/usr/bin/ditto", app, root / app.name], check=True)
        (root / "Applications").symlink_to("/Applications")
        # ULFO uses macOS's native LZFSE disk image reader. Retry the specific
        # transient diskimages Resource busy failure in a fresh private output
        # path; never publish or reuse a partially created image.
        for attempt in range(3):
            image = Path(tmp) / f"package-{attempt}.dmg"
            try:
                subprocess.run(["/usr/bin/hdiutil", "create", "-volname", app.stem,
                                "-srcfolder", root, "-format", "ULFO", image],
                               check=True, stderr=subprocess.PIPE, text=True)
                break
            except subprocess.CalledProcessError as error:
                detail = error.stderr or ""
                print(detail, file=sys.stderr)
                if "resource busy" not in detail.lower() or attempt == 2:
                    raise
                time.sleep(15 * (attempt + 1))
        subprocess.run(["/usr/bin/hdiutil", "verify", image], check=True)
        os.link(image, output)  # Never overwrite another build on a concurrent run.


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Run on macOS")
    try:
        package(args.app.absolute(), args.output.absolute())
    except (ValueError, OSError) as error:
        parser.error(str(error))
    print(args.output)


if __name__ == "__main__":
    main()
