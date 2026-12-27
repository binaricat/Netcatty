#!/usr/bin/env python3
"""Private loopback fixture for a separately signed native successor LAB app.

The operator must first isolate the canonical macOS profile under the
ordinary account and retain the originals. This script never moves profiles,
changes a production feed, modifies a package, or handles a production key.
"""
import argparse
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def private_dir(path, uid):
    value = path.lstat()
    require(path.resolve(strict=True) == path and stat.S_ISDIR(value.st_mode)
            and value.st_uid == uid and not value.st_mode & 0o077,
            "expected canonical private lab directory")


def private_marker(path, token, uid):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as file:
        meta = os.fstat(file.fileno())
        require(stat.S_ISREG(meta.st_mode) and meta.st_uid == uid
                and not meta.st_mode & 0o077 and meta.st_nlink == 1
                and file.read(129) == token.encode("ascii"),
                "missing matching isolated profile marker")


def measured_package(path, version, cpu, expected):
    require(path.name == f"Netcatty-{version}-mac-{cpu}.zip", "wrong public package name")
    require(re.fullmatch(r"[0-9a-fA-F]{64}", expected), "expected reviewed CI SHA256")
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as file:
        before = os.fstat(file.fileno())
        require(stat.S_ISREG(before.st_mode) and 0 < before.st_size <= 512 * 1024 * 1024,
                "wrong package size or kind")
        checksum = hashlib.sha256()
        for chunk in iter(lambda: file.read(1 << 20), b""):
            checksum.update(chunk)
        digest = checksum.hexdigest()
        after = os.fstat(file.fileno())
        require((before.st_size, before.st_mtime_ns, before.st_ctime_ns) ==
                (after.st_size, after.st_mtime_ns, after.st_ctime_ns)
                and digest == expected.lower(), "package differs from reviewed CI bytes")
    return before, digest


def signed_manifest(path, version, cpu, size, digest, openssl):
    arch = {"arm64": "aarch64", "x64": "x86_64"}[cpu]
    tag = f"v{version}"
    body = json.dumps(dict(schema=1, product="com.netcatty.app", channel="stable",
                           version=version, tag=tag,
                           assets=[dict(os="macos", arch=arch, name=path.name, size=size,
                                        sha256=digest,
                                        url=f"https://github.com/binaricat/Netcatty/releases/download/{tag}/{path.name}")]),
                      separators=(",", ":"), sort_keys=True).encode("ascii")
    with tempfile.TemporaryDirectory(prefix="netcatty-fixture-key-") as tmp:
        tmp = Path(tmp)
        key = tmp / "ephemeral.pem"
        data = tmp / "manifest"
        public = tmp / "public.der"
        signature = tmp / "signature"
        data.write_bytes(body)
        subprocess.run([openssl, "genpkey", "-algorithm", "Ed25519", "-out", key], check=True)
        subprocess.run([openssl, "pkey", "-in", key, "-pubout", "-outform", "DER",
                        "-out", public], check=True)
        subprocess.run([openssl, "pkeyutl", "-sign", "-inkey", key, "-rawin", "-in", data,
                        "-out", signature], check=True)
        raw = public.read_bytes()
        sig = signature.read_bytes()
        require(len(raw) == 44 and raw[:12].hex() == "302a300506032b6570032100"
                and len(sig) == 64, "invalid ephemeral Ed25519 fixture")
        return body, sig, raw[-32:].hex()


def run(args):
    import pwd
    uid = os.getuid()
    require(uid and uid == os.geteuid(), "must run as ordinary GUI user")
    home = Path(pwd.getpwuid(uid).pw_dir).resolve(strict=True)
    require(Path(os.environ["HOME"]).resolve(strict=True) == home, "HOME does not match user")
    root = home / "NetcattyNativeSuccessorLab"
    private_dir(root, uid)
    private_dir(root / "profile-backup", uid)
    require(re.fullmatch(r"[0-9a-fA-F]{64}", args.isolation_token), "invalid isolation token")
    private_marker(home / "Library/Application Support/.netcatty-native-successor-lab",
                   args.isolation_token, uid)
    require(re.fullmatch(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)", args.version)
            and all(int(part) <= 0xffffffff for part in args.version.split(".")), "invalid version")
    package = args.candidate.absolute()
    original, digest = measured_package(package, args.version, args.cpu, args.sha256)
    body, sig, public = signed_manifest(package, args.version, args.cpu, original.st_size, digest, args.openssl)
    if args.fault == "signature":
        sig = bytes([sig[0] ^ 1]) + sig[1:]
    announcement = json.dumps({"tag_name": f"v{args.version}"}).encode("ascii")

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path in ("/release", "/manifest", "/signature"):
                value = {"/release": announcement, "/manifest": body, "/signature": sig}[self.path]
                self.send_response(200)
                self.send_header("Content-Length", str(len(value)))
                self.end_headers()
                self.wfile.write(value)
                return
            if self.path != "/package":
                self.send_error(404)
                return
            fd = os.open(package, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            with os.fdopen(fd, "rb") as file:
                meta = os.fstat(file.fileno())
                require((meta.st_dev, meta.st_ino, meta.st_size, meta.st_mtime_ns, meta.st_ctime_ns) ==
                        (original.st_dev, original.st_ino, original.st_size, original.st_mtime_ns,
                         original.st_ctime_ns), "candidate changed since fixture review")
                self.send_response(200)
                self.send_header("Content-Length", str(meta.st_size))
                self.end_headers()
                first = True
                for chunk in iter(lambda: file.read(1 << 20), b""):
                    if first and args.fault == "package":
                        chunk = bytes([chunk[0] ^ 1]) + chunk[1:]
                    first = False
                    self.wfile.write(chunk)
                    if args.fault == "interrupt":
                        return

    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        config = json.dumps({"port": server.server_port, "public_key_hex": public,
                             "isolation_token": args.isolation_token})
        fd = os.open(root / "config.json", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w") as out:
            out.write(config)
            out.flush()
            os.fsync(out.fileno())
        print(f"LAB fixture listening only on loopback:{server.server_port}; reviewed SHA256 {digest}", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--sha256", required=True)
    parser.add_argument("--version", default="2.0.1")
    parser.add_argument("--cpu", choices=("arm64", "x64"), required=True)
    parser.add_argument("--isolation-token", required=True)
    parser.add_argument("--openssl", default="openssl")
    parser.add_argument("--fault", choices=("none", "signature", "package", "interrupt"), default="none")
    run(parser.parse_args())
