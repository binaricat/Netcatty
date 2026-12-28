"""Validate one native build run and stage only the public files for its tag."""
import base64
import hashlib
import json
from pathlib import Path
import re
import shutil
import sys
import tomllib
import mac_package_roles

CHANNELS = {
    "legacy-mac-metadata": "latest-mac.yml",
    "linux-x64-release": "latest-linux.yml",
    "linux-arm64-release": "latest-linux-arm64.yml",
    "win32-x64-release": "latest.yml",
}


def parse_tag(tag):
    number = r"(0|[1-9][0-9]*)"
    match = re.fullmatch(r"v" + r"\.".join([number] * 3) + r"(?:-rc\.([1-9][0-9]*))?", tag)
    if not match:
        raise ValueError("Expected vX.Y.Z or vX.Y.Z-rc.N")
    major, minor, patch, rc = map(int, match.groups("0"))
    if max(major, minor, patch) > 65535:
        raise ValueError("Version exceeds Windows PE limits")
    if rc > 255:
        raise ValueError("macOS final candidate build must be 1..255")
    return (major, minor, patch), rc


def channel(tag, latest=None):
    core, rc = parse_tag(tag)
    version = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["package"]["version"]
    if tag != f"v{version}":
        raise ValueError("Tag does not match workspace version")
    if latest is not None:
        stable, suffix = parse_tag(latest)
        if suffix or core <= stable:
            raise ValueError("Expected a version newer than stable Latest")
    return "rc" if rc else "stable"


# Match the exact names used by the legacy clients and by the native packaging tools.
def packages(version):
    prefix = f"Netcatty-{version}-"
    rc = parse_tag("v" + version)[1]
    assets = {
        "win32-x64": [prefix + "win-x64." + ext for ext in ("exe", "zip")],
        "linux-x64": [prefix + "linux-" + ext for ext in
                      ("x86_64.AppImage", "amd64.deb", "x86_64.rpm", "x64.pacman")],
        "linux-arm64": [prefix + "linux-" + ext for ext in
                        ("aarch64.AppImage", "arm64.deb", "aarch64.rpm", "aarch64.pacman")],
    }
    for arch in ("x64", "arm64"):
        assets["darwin-" + arch] = [prefix + f"mac-{arch}.{ext}" for ext in ("zip", "dmg")]
        if not rc:
            assets["darwin-" + arch].append(prefix + f"migration-mac-{arch}.zip")
    if not rc:
        assets["win32-x64"].append(prefix + "win-x64.exe.blockmap")
    return assets


def digest(path, algorithm="sha256"):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, algorithm)


def verify_channel(path, version, files):
    # The three generators emit this limited YAML shape. Match each row to
    # its bytes, including the old top-level fallback and both Mac CPUs.
    lines = path.read_text(encoding="utf-8-sig").splitlines()
    if path.name == CHANNELS["win32-x64-release"]:
        installer = Path(__file__).with_name("windows-version.nsh").read_text()
        floor, = re.findall(r"^!define NETCATTY_MIN_BUILD (\d+)$", installer, re.MULTILINE)
        if not lines or lines.pop() != f"minimumSystemVersion: 10.0.{floor}":
            raise ValueError(f"Incorrect update channel: {path.name}")
    expected = [f"version: {version}", "files:"]
    hashes = []
    for file in files:
        hashes.append(base64.b64encode(digest(file, "sha512").digest()).decode())
        expected += [f"  - url: {file.name}", f"    sha512: {hashes[-1]}", f"    size: {file.stat().st_size}"]
    expected += [f"path: {files[0].name}", f"sha512: {hashes[0]}"]
    if lines[:-1] != expected or not re.fullmatch(r"releaseDate: '?[0-9T:.+-]+Z'?", lines[-1]):
        raise ValueError(f"Incorrect update channel: {path.name}")


def stage(root, out, version, notes):
    out.mkdir()
    sums = {}

    def copy(folder, name, target=None):
        path = folder / name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Missing package: {name}")
        sha = digest(path).hexdigest()
        if (folder / "SHA256SUMS").read_text().splitlines().count(f"{sha}  {name}") != 1:
            raise ValueError(f"Incorrect checksum: {name}")
        dest = target or name
        shutil.copyfile(path, out / dest)
        sums[dest] = sha

    assets = packages(version)
    rc = parse_tag("v" + version)[1]
    if rc and any(root.rglob("latest*.yml")):
        raise ValueError("Stable update channel in RC build")
    suffix = "rc" if rc else "release"
    for platform, names in assets.items():
        folder = root / f"netcatty-{platform}-{suffix}"
        for name in names:
            copy(folder, name)
        copy(folder, "recording-tools-source.tar", f"recording-tools-source-{platform}.tar")
    for arch in ("x64", "arm64"):
        names = assets["darwin-" + arch]
        if rc:
            mac_package_roles.inspect(out / names[0], arch, False)
        else:
            mac_package_roles.verify(out / names[0], out / names[2], arch)
    if not rc:
        files = {
            "legacy-mac-metadata": [assets["darwin-" + arch][2] for arch in ("x64", "arm64")],
            "linux-x64-release": assets["linux-x64"],
            "linux-arm64-release": assets["linux-arm64"],
            "win32-x64-release": assets["win32-x64"][:1],
        }
        for platform, feed in CHANNELS.items():
            copy(root / f"netcatty-{platform}", feed)
            verify_channel(out / feed, version, [out / n for n in files[platform]])
    links = re.findall(r"/releases/download/([^/]+)/([^)]+)\)", notes)
    if not links or any(tag != f"v{version}" or name not in sums for tag, name in links):
        raise ValueError("Release notes contain missing or incorrect download links")
    (out / "SHA256SUMS").write_text("".join(f"{sums[n]}  {n}\n" for n in sorted(sums)))


def verify_inventory(out, tag):
    assets = packages(tag[1:])
    names = {name for group in assets.values() for name in group}
    names.update(f"recording-tools-source-{platform}.tar" for platform in assets)
    if channel(tag) == "stable":
        names.update(CHANNELS.values())
    if {p.name for p in out.iterdir()} != names | {"SHA256SUMS"}:
        raise ValueError("Unexpected files for release channel")
    lines = (out / "SHA256SUMS").read_text().splitlines()
    if len(lines) != len(names) or {line[66:] for line in lines} != names:
        raise ValueError("Incomplete checksum inventory")


def verify_upload(out, assets):
    expected = {p.name: ("sha256:" + digest(p).hexdigest(), p.stat().st_size) for p in out.iterdir()}
    actual = {a["name"]: (a["digest"], a["size"]) for a in assets if a["state"] == "uploaded"}
    if actual != expected or len(assets) != len(expected):
        raise ValueError("Draft assets do not match the verified local packages")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--channel"]:
        print(channel(*sys.argv[2:]))
    elif sys.argv[1:2] == ["--inventory"]:
        verify_inventory(Path("release"), sys.argv[2])
    elif sys.argv[1:] == ["--verify-upload"]:
        verify_upload(Path("release"), json.load(sys.stdin))
    else:
        version = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["package"]["version"]
        stage(Path("artifacts"), Path("release"), version, Path("release_notes.md").read_text())
