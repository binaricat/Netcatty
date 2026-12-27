#!/usr/bin/env python3
"""Emit electron-updater 6.x-compatible stable Linux release metadata.

Run after final package bytes are built. This is legacy transport metadata
(SHA-512 integrity under the existing trusted feed), not a publisher signature
or the GPUI native updater's signed manifest.
"""
import argparse
import base64
from datetime import datetime, timezone
import hashlib
from pathlib import Path
import re

FORMATS = {
    "x86_64": ("latest-linux.yml", ("x86_64.AppImage", "amd64.deb", "x86_64.rpm", "x64.pacman")),
    "aarch64": ("latest-linux-arm64.yml", ("aarch64.AppImage", "arm64.deb", "aarch64.rpm", "aarch64.pacman")),
}


def build_manifest(dist: Path, version: str, arch: str, epoch: int) -> Path:
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Expected stable release version")
    channel, suffixes = FORMATS[arch]
    prefix = f"Netcatty-{version}-linux-"
    files = []
    for suffix in suffixes:
        name = prefix + suffix
        path = dist / name
        if not path.is_file() or path.is_symlink() or path.stat().st_size == 0:
            raise ValueError(f"Missing, empty or unsafe package: {name}")
        with path.open("rb") as stream:
            sha512 = base64.b64encode(hashlib.file_digest(stream, "sha512").digest()).decode("ascii")
        files.append((name, sha512, path.stat().st_size))
    # No blockMapSize: native AppImage is not an Electron differential image.
    # electron-updater falls back to a SHA512-checked full download.
    lines = [f"version: {version}", "files:"]
    for name, digest, size in files:
        lines.extend((f"  - url: {name}", f"    sha512: {digest}", f"    size: {size}"))
    first, digest, _ = files[0]
    date = datetime.fromtimestamp(epoch, tz=timezone.utc).isoformat().replace("+00:00", "Z")
    lines.extend((f"path: {first}", f"sha512: {digest}", f"releaseDate: '{date}'"))
    manifest = dist / channel
    tmp = manifest.with_suffix(".yml.tmp")
    tmp.write_text("\n".join(lines) + "\n", encoding="utf-8")
    tmp.replace(manifest)
    return manifest


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--arch", choices=FORMATS, required=True)
    parser.add_argument("--epoch", type=int, required=True)
    args = parser.parse_args()
    print(build_manifest(args.dist, args.version, args.arch, args.epoch))
