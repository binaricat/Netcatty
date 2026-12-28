"""Verify exact same-run x86_64 Rust executables before native Intel packaging."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tomllib

BINARIES = ("netcatty-gpui", "macos_recovery")
MANIFEST = "manifest.json"


def file_record(path):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or not info.st_size:
        raise ValueError(f"Expected nonempty regular file: {path}")
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return {"size": info.st_size, "sha256": digest.hexdigest()}


def build_manifest(root, handoff, source_sha):
    if not re.fullmatch(r"[a-f0-9]{40}", source_sha):
        raise ValueError("Expected exact source SHA")
    return {
        "source": source_sha,
        "target": "x86_64-apple-darwin",
        "version": tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"],
        "inputs": {name: file_record(root / name) for name in ("Cargo.toml", "Cargo.lock")},
        "binaries": {name: file_record(handoff / name) for name in BINARIES},
    }


def inspect_macho(path):
    if subprocess.check_output(["/usr/bin/lipo", "-archs", path], text=True).strip() != "x86_64":
        raise ValueError(f"Expected thin x86_64 Mach-O: {path}")
    deps = subprocess.check_output(["/usr/bin/otool", "-L", path], text=True).splitlines()[1:]
    if not deps or any(not dep.strip().startswith(("/usr/lib/", "/System/Library/")) for dep in deps):
        raise ValueError(f"Unexpected non-system Mach-O dependencies: {path}")
    # Report the exact minimum macOS version / SDK recorded in each binary.
    subprocess.run(["/usr/bin/vtool", "-show-build", path], check=True)


def verify(root, handoff, source_sha):
    if handoff.is_symlink() or {entry.name for entry in handoff.iterdir()} != {*BINARIES, MANIFEST}:
        raise ValueError("Unexpected handoff contents")
    file_record(handoff / MANIFEST)
    expected = build_manifest(root, handoff, source_sha)
    if json.loads((handoff / MANIFEST).read_text()) != expected:
        raise ValueError("Intel binary handoff source, version or digest mismatch")
    for name in BINARIES:
        inspect_macho(handoff / name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("create", "verify"))
    parser.add_argument("handoff", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    source_sha = os.environ["GITHUB_SHA"]
    if subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip() != source_sha:
        raise ValueError("Checkout does not match workflow source SHA")
    if args.action == "create":
        if args.handoff.is_symlink() or {entry.name for entry in args.handoff.iterdir()} != set(BINARIES):
            raise ValueError("Unexpected handoff contents")
        manifest = build_manifest(root, args.handoff, source_sha)
        for name in BINARIES:
            inspect_macho(args.handoff / name)
        (args.handoff / MANIFEST).write_text(json.dumps(manifest, sort_keys=True) + "\n")
    else:
        verify(root, args.handoff, source_sha)


if __name__ == "__main__":
    main()
