"""Replay hash-pinned electron-updater JS from the verified official v1.2.4 app.

No Electron process, network requests, app execution or user data. Dependencies
come from that same hash-verified ASAR, not a mutable npm download.
"""
import argparse
import json
import hashlib
import shutil
import zipfile
import mac_package_roles
from pathlib import Path
import subprocess
import tempfile


def run(asar, feed=None):
    with asar.open("rb") as stream, tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        header = stream.read(16)
        base = 8 + int.from_bytes(header[4:8], "little")
        length = int.from_bytes(header[12:16], "little")
        if not 0 < length <= 32 << 20:
            raise ValueError("Invalid ASAR header")
        index = json.loads(stream.read(length))
        size = asar.stat().st_size
        total = 0

        # Only packed module files, never links or executable unpacked files.
        def visit(node, path):
            nonlocal total
            if "files" in node:
                for name, child in node["files"].items():
                    if not name or name in (".", "..") or "/" in name or "\\" in name:
                        raise ValueError("Unsafe ASAR entry")
                    visit(child, path / name)
            elif not node.get("unpacked") and "offset" in node:
                offset, count = base + int(node["offset"]), int(node["size"])
                total += count
                if not (base <= offset <= size and 0 <= count <= size-offset
                        and total <= 1 << 30):
                    raise ValueError("Invalid ASAR member")
                path.parent.mkdir(parents=True, exist_ok=True)
                stream.seek(offset)
                with path.open("xb") as out:
                    left = count
                    while left:
                        chunk = stream.read(min(left, 1 << 20))
                        if not chunk:
                            raise ValueError("Truncated ASAR member")
                        out.write(chunk)
                        left -= len(chunk)

        visit(index["files"]["node_modules"], root / "node_modules")
        (root / "package.json").write_text("{}")
        subprocess.run(["node", Path(__file__).resolve().parents[1] / "test-lab/mac-release-selection.cjs",
                        root, asar, "1.2.4", *([feed] if feed else [])], check=True)


def check_migration(migration, arch, feed):
    # Metadata generation already measured the artifact; recheck the pinned
    # nested reference before extracting the original updater without macOS.
    mac_package_roles.inspect(migration, arch, True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        old = root / "reference.zip"
        with zipfile.ZipFile(migration) as outer, outer.open(mac_package_roles.BACKUP) as src, old.open("xb") as dst:
            shutil.copyfileobj(src, dst, 1 << 20)
        with old.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != mac_package_roles.ROLLBACK[arch]:
                raise ValueError("Extracted old reference ZIP differs from pinned hash")
        asar = root / "app.asar"
        with zipfile.ZipFile(old) as inner, inner.open(mac_package_roles.APP + "Contents/Resources/app.asar") as src, asar.open("xb") as dst:
            shutil.copyfileobj(src, dst, 1 << 20)
        run(asar, feed)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, help="verified app.asar or migration ZIP with --arch")
    parser.add_argument("--arch", choices=mac_package_roles.ROLLBACK)
    parser.add_argument("--feed", type=Path)
    args = parser.parse_args()
    if args.arch:
        if not args.feed:
            parser.error("--arch requires --feed")
        check_migration(args.input, args.arch, args.feed)
    else:
        run(args.input, args.feed)
