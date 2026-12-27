#!/usr/bin/env python3
"""Offline preparation and verification of native update manifests.

Schema v1 retains the macOS ZIP contract. Schema v2 describes explicit Windows
and Linux installation forms; it does not attest or enable an installer.
Never publish files with this tool. It does not hold a private signing key,
change the application's trusted key, or attest platform signatures.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile

MANIFEST = "netcatty-gpui-update-v1.json"
MANIFEST_V2 = "netcatty-gpui-update-v2.json"
RELEASE_ROOT = "https://github.com/binaricat/Netcatty/releases"
MAX_ASSET = 512 * 1024 * 1024
MAX_MANIFEST = 65536

# RFC 8410 Ed25519 SubjectPublicKeyInfo, followed by a 32-byte public key.
ED25519_SPKI = bytes.fromhex("302a300506032b6570032100")


def version_number(version: str) -> str:
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)", version):
        raise ValueError("Expected stable canonical X.Y.Z version")
    if len(version) > 32 or any(int(part) > 0xFFFFFFFF for part in version.split(".")):
        raise ValueError("Version outside the native verifier's range")
    return version


def hex_bytes(value: str, size: int, label: str) -> bytes:
    if len(value) != size * 2 or not re.fullmatch(r"[0-9a-fA-F]+", value):
        raise ValueError(f"Expected {label} as exactly {size * 2} hexadecimal characters")
    return bytes.fromhex(value)


def open_regular(path: Path):
    if path.is_symlink():
        raise ValueError(f"Refusing symlink: {path.name}")
    fd = os.open(path, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
    stream = os.fdopen(fd, "rb")
    if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
        stream.close()
        raise ValueError(f"Expected a regular file: {path.name}")
    return stream


def measured_asset(path: Path, expected_sha256: str) -> tuple[int, str]:
    expected = hex_bytes(expected_sha256, 32, "reviewed CI SHA256")
    with open_regular(path) as stream:
        before = os.fstat(stream.fileno())
        if not 0 < before.st_size <= MAX_ASSET:
            raise ValueError(f"Invalid package size: {path.name}")
        digest = hashlib.sha256()
        size = 0
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            size += len(chunk)
            if size > before.st_size:
                raise ValueError(f"Package changed while reading: {path.name}")
            digest.update(chunk)
        after = os.fstat(stream.fileno())
        if (size != before.st_size or before.st_mtime_ns != after.st_mtime_ns
                or before.st_ctime_ns != after.st_ctime_ns or before.st_size != after.st_size):
            raise ValueError(f"Package changed while reading: {path.name}")
        if digest.digest() != expected:
            raise ValueError(f"Reviewed CI checksum mismatch: {path.name}")
        return size, digest.hexdigest()


def build(version: str, arm64: Path, arm64_sha256: str, x64: Path, x64_sha256: str) -> bytes:
    """Match native release_check/manifest.rs, not the Electron latest*.yml."""
    version_number(version)
    tag = f"v{version}"
    assets = []
    for cpu, arch, path, expected in [
        ("arm64", "aarch64", arm64, arm64_sha256),
        ("x64", "x86_64", x64, x64_sha256),
    ]:
        name = f"Netcatty-{version}-mac-{cpu}.zip"
        if path.name != name:
            raise ValueError(f"Expected native release asset name: {name}")
        size, digest = measured_asset(path, expected)
        assets.append({
            "os": "macos", "arch": arch, "name": name,
            "url": f"{RELEASE_ROOT}/download/{tag}/{name}",
            "size": size, "sha256": digest,
        })
    result = json.dumps({
        "schema": 1, "product": "com.netcatty.app", "channel": "stable",
        "version": version, "tag": tag, "assets": assets,
    }, ensure_ascii=True, separators=(",", ":"), sort_keys=True).encode("ascii") + b"\n"
    if len(result) > MAX_MANIFEST:
        raise ValueError("Manifest exceeds native verifier limit")
    return result


# Match release_check/manifest/v2.rs and the actual platform package scripts.
# Preview NSIS shares the official legacy NSIS basename, but is a different
# installer identity. No preview form may be authorized by this public map.
V2_SUFFIXES = {
    ("windows", "x86_64", "windows-nsis-legacy"): "win-x64.exe",
    ("windows", "x86_64", "windows-portable"): "win-x64.zip",
    ("linux", "x86_64", "linux-appimage"): "linux-x86_64.AppImage",
    ("linux", "aarch64", "linux-appimage"): "linux-aarch64.AppImage",
    ("linux", "x86_64", "linux-deb"): "linux-amd64.deb",
    ("linux", "aarch64", "linux-deb"): "linux-arm64.deb",
    ("linux", "x86_64", "linux-rpm"): "linux-x86_64.rpm",
    ("linux", "aarch64", "linux-rpm"): "linux-aarch64.rpm",
    ("linux", "x86_64", "linux-pacman"): "linux-x64.pacman",
    ("linux", "aarch64", "linux-pacman"): "linux-aarch64.pacman",
}


def build_v2(version: str, reviewed_assets: list[tuple[str, str, str, Path, str]]) -> bytes:
    """Explicit form + reviewed CI SHA is required; do not infer from basenames."""
    version_number(version)
    tag = f"v{version}"
    assets = []
    tuples, names = set(), set()
    for os_name, arch, form, path, expected in reviewed_assets:
        identity = (os_name, arch, form)
        suffix = V2_SUFFIXES.get(identity)
        if suffix is None:
            raise ValueError(f"Unsupported native install form: {identity}")
        name = f"Netcatty-{version}-{suffix}"
        if path.name != name:
            raise ValueError(f"Expected native release asset name: {name}")
        if identity in tuples or name in names:
            raise ValueError(f"Duplicate native install form or asset: {name}")
        tuples.add(identity)
        names.add(name)
        size, digest = measured_asset(path, expected)
        assets.append({
            "os": os_name, "arch": arch, "form": form, "name": name,
            "url": f"{RELEASE_ROOT}/download/{tag}/{name}",
            "size": size, "sha256": digest,
        })
    if not assets:
        raise ValueError("At least one reviewed v2 install-form asset is required")
    assets.sort(key=lambda asset: (asset["os"], asset["arch"], asset["form"]))
    result = json.dumps({
        "schema": 2, "product": "com.netcatty.app", "channel": "stable",
        "version": version, "tag": tag, "assets": assets,
    }, ensure_ascii=True, separators=(",", ":"), sort_keys=True).encode("ascii") + b"\n"
    if len(result) > MAX_MANIFEST:
        raise ValueError("Manifest exceeds native verifier limit")
    return result


def bounded(path: Path, limit: int) -> bytes:
    with open_regular(path) as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"File exceeds native verifier limit: {path.name}")
    return data


def verify_signature(body: bytes, signature: bytes, public_key_hex: str,
                     openssl: str = "openssl") -> None:
    public_key = hex_bytes(public_key_hex, 32, "approved Ed25519 public key")
    if len(signature) != 64:
        raise ValueError("Expected raw detached 64-byte Ed25519 signature")
    with tempfile.TemporaryDirectory(prefix="netcatty-manifest-verify-") as root:
        root = Path(root)
        (root / "public.der").write_bytes(ED25519_SPKI + public_key)
        (root / "body").write_bytes(body)
        (root / "signature").write_bytes(signature)
        proc = subprocess.run([
            openssl, "pkeyutl", "-verify", "-pubin", "-keyform", "DER",
            "-inkey", str(root / "public.der"), "-rawin", "-in", str(root / "body"),
            "-sigfile", str(root / "signature"),
        ], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        if proc.returncode:
            raise ValueError("Ed25519 signature verification failed")


def verify(body_path: Path, signed_path: Path, expected_body: bytes,
           public_key_hex: str, openssl: str = "openssl", manifest_name: str = MANIFEST) -> None:
    if (manifest_name not in (MANIFEST, MANIFEST_V2) or body_path.name != manifest_name
            or signed_path.name != f"{manifest_name}.sig"):
        raise ValueError("Expected stable native manifest and raw detached signature filenames")
    body = bounded(body_path, MAX_MANIFEST)
    signature = bounded(signed_path, 64)
    # Exact-byte binding, including all filenames, versions, channel, sizes and
    # hashes. The signed payload is never re-serialized before cryptographic verification.
    if body != expected_body:
        raise ValueError("Manifest does not match the reviewed version and package bytes")
    verify_signature(body, signature, public_key_hex, openssl)


def write_new(path: Path, body: bytes, manifest_name: str = MANIFEST) -> None:
    if manifest_name not in (MANIFEST, MANIFEST_V2) or path.name != manifest_name:
        raise ValueError(f"Output filename must be {manifest_name}")
    # Never overwrite a reviewed/signed manifest or follow an existing symlink.
    with path.open("xb") as stream:
        stream.write(body)
        stream.flush()
        os.fsync(stream.fileno())


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "verify"))
    parser.add_argument("--version", required=True)
    parser.add_argument("--schema", type=int, choices=(1, 2), default=1)
    parser.add_argument("--mac-arm64", type=Path)
    parser.add_argument("--mac-arm64-sha256")
    parser.add_argument("--mac-x64", type=Path)
    parser.add_argument("--mac-x64-sha256")
    parser.add_argument("--asset", nargs=5, action="append", default=[],
                        metavar=("OS", "ARCH", "FORM", "PATH", "SHA256"),
                        help="Schema v2: explicit approved package identity and reviewed CI digest; repeat")
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--signature", type=Path)
    parser.add_argument("--approved-public-key-hex")
    parser.add_argument("--openssl", default="openssl")
    args = parser.parse_args()
    try:
        mac_args = (args.mac_arm64, args.mac_arm64_sha256, args.mac_x64, args.mac_x64_sha256)
        if args.schema == 1:
            if not all(mac_args) or args.asset:
                raise ValueError("Schema v1 requires both macOS ZIP packages and hashes, without --asset")
            body = build(args.version, *mac_args)
            manifest_name = MANIFEST
        else:
            if any(arg is not None for arg in mac_args):
                raise ValueError("Schema v2 requires explicit --asset records, not schema v1 macOS arguments")
            body = build_v2(args.version, [(os_name, arch, form, Path(path), digest)
                for os_name, arch, form, path, digest in args.asset])
            manifest_name = MANIFEST_V2
        if args.action == "prepare":
            if args.signature or args.approved_public_key_hex:
                raise ValueError("prepare does not sign or read a key")
            write_new(args.manifest, body, manifest_name)
        else:
            if not args.signature or not args.approved_public_key_hex:
                raise ValueError("verify requires the detached signature and explicitly approved public key")
            verify(args.manifest, args.signature, body, args.approved_public_key_hex, args.openssl, manifest_name)
            print("Verified exact native manifest, approved public key and reviewed package digests.")
    except (ValueError, OSError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
