#!/usr/bin/env python3
"""Prepare the existing Electron updater's Mac channel file, without publishing it.

Use the two *signed* per-architecture build artifact directories from a single
CI run, each with its SHA256SUMS.  This binds the channel entry to the exact
packaged bytes.  It does not replace code signing or the signed GPUI manifest.
"""
import argparse
import base64
import datetime as dt
import hashlib
import os
from pathlib import Path
import re
import stat
import tempfile
import mac_package_roles

VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\Z")
ASSETS = (("x64", "zip"), ("arm64", "zip"))


def checked_file(root: Path, name: str) -> tuple[int, str]:
    """Verify the CI artifact checksum and return its measured SHA512/size."""
    sha256 = hashlib.sha256()
    sha512 = hashlib.sha512()
    path = root / name
    sums = root / "SHA256SUMS"
    if root.is_symlink() or sums.is_symlink() or path.is_symlink():
        raise ValueError(f"Unexpected symlink in {root}")
    lines = sums.read_text(encoding="utf-8").splitlines()
    matches = [m.group(1).lower() for line in lines
               if (m := re.fullmatch(r"([0-9a-fA-F]{64})\s+" + re.escape(name), line))]
    if len(matches) != 1:
        raise ValueError(f"Expected exactly one CI checksum for {name}")
    size = 0
    # Open only the named, regular artifact; never follow a symlink introduced
    # between the earlier checks and the open call.
    fd = os.open(path, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
    with os.fdopen(fd, "rb") as stream:
        before = os.fstat(stream.fileno())
        if not stat.S_ISREG(before.st_mode) or not 0 < before.st_size <= 2 * 1024**3:
            raise ValueError(f"Invalid package {name}")
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            size += len(chunk)
            sha256.update(chunk)
            sha512.update(chunk)
        after = os.fstat(stream.fileno())
        if size != before.st_size or (before.st_size, before.st_mtime_ns, before.st_ctime_ns) != (after.st_size, after.st_mtime_ns, after.st_ctime_ns):
            raise ValueError(f"Package changed while measuring {name}")
    if sha256.hexdigest() != matches[0]:
        raise ValueError(f"CI checksum mismatch: {name}")
    return size, base64.b64encode(sha512.digest()).decode("ascii")


def create(version: str, release_date: str, x64: Path, arm64: Path) -> str:
    if not VERSION.fullmatch(version):
        raise ValueError("Expected an explicit stable x.y.z version")
    timestamp = dt.datetime.fromisoformat(release_date.replace("Z", "+00:00"))
    if timestamp.tzinfo is None:
        raise ValueError("Expected an explicit UTC or zoned release date")
    date = timestamp.astimezone(dt.timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    roots = {"x64": x64, "arm64": arm64}
    if x64.resolve() == arm64.resolve():
        raise ValueError("Pass separate CI artifact directories for each architecture")
    files = []
    for arch, extension in ASSETS:
        name = f"Netcatty-{version}-migration-mac-{arch}.{extension}"
        try:
            size, digest = checked_file(roots[arch], name)
            # Exact migration name plus pinned rollback content: a mislabeled
            # slim ZIP must never be offered to the legacy updater.
            if mac_package_roles.inspect(roots[arch] / name, arch, True)[0] != version:
                raise ValueError("Migration bundle version mismatch")
        except OSError as error:
            raise ValueError(f"Missing or unreadable artifact {name}") from error
        files.append((name, size, digest))
    lines = [f"version: {version}", "files:"]
    for name, size, digest in files:
        lines.extend([f"  - url: {name}", f"    sha512: {digest}", f"    size: {size}"])
    # Match the old electron-builder channel shape: ZIPs first, explicit
    # architecture in every filename, and x64 ZIP as top-level legacy fallback.
    name, _, digest = files[0]
    lines.extend([f"path: {name}", f"sha512: {digest}", f"releaseDate: '{date}'", ""])
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--release-date", required=True, help="ISO 8601 build date/time, with timezone")
    parser.add_argument("--x64", required=True, type=Path)
    parser.add_argument("--arm64", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if args.output.name != "latest-mac.yml":
        parser.error("Output must be named latest-mac.yml")
    content = create(args.version, args.release_date, args.x64, args.arm64)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    # Publish the metadata file locally only after both migration assets validate.
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=args.output.parent, delete=False) as temp:
        temp.write(content)
        temp.flush()
        os.fsync(temp.fileno())
        temp_name = temp.name
    try:
        os.replace(temp_name, args.output)
    finally:
        if os.path.exists(temp_name):
            os.unlink(temp_name)


if __name__ == "__main__":
    main()
