#!/usr/bin/env python3
"""Package an already staged macOS app, keeping its files and signature intact."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def package(app: Path, output: Path):
    if app.suffix != ".app" or not (app / "Contents/MacOS/netcatty-gpui").is_file():
        raise ValueError("Expected a staged Netcatty .app")
    if output.suffix != ".dmg" or output.exists() or output.is_symlink():
        raise ValueError("Choose a new .dmg output file")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        root = Path(tmp) / "volume"
        root.mkdir()
        subprocess.run(["/usr/bin/ditto", app, root / app.name], check=True)
        (root / "Applications").symlink_to("/Applications")
        image = Path(tmp) / "package.dmg"
        # ULMO uses macOS's native LZMA disk image reader. The executable
        # stays directly runnable without a decompressor in the app.
        subprocess.run(["/usr/bin/hdiutil", "create", "-volname", app.stem,
                        "-srcfolder", root, "-format", "ULMO", image], check=True)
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
