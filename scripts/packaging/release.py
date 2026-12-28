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

# Match the exact names used by the legacy clients and by the native packaging tools.
def packages(version):
    prefix = f"Netcatty-{version}-"
    return {
        "darwin-x64": [prefix + "mac-x64." + ext for ext in ("zip", "dmg")] + [prefix + "migration-mac-x64.zip"],
        "darwin-arm64": [prefix + "mac-arm64." + ext for ext in ("zip", "dmg")] + [prefix + "migration-mac-arm64.zip"],
        "win32-x64": [prefix + "win-x64." + ext for ext in ("exe", "exe.blockmap", "zip")],
        "linux-x64": [prefix + "linux-" + ext for ext in
                      ("x86_64.AppImage", "amd64.deb", "x86_64.rpm", "x64.pacman")],
        "linux-arm64": [prefix + "linux-" + ext for ext in
                        ("aarch64.AppImage", "arm64.deb", "aarch64.rpm", "aarch64.pacman")],
    }


def digest(path, algorithm="sha256"):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, algorithm)


def verify_channel(path, version, files):
    # The three generators emit this limited YAML shape. Match each row to
    # its bytes, including the old top-level fallback and both Mac CPUs.
    lines = path.read_text(encoding="utf-8-sig").splitlines()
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
    for platform, names in assets.items():
        folder = root / f"netcatty-{platform}-release"
        for name in names:
            copy(folder, name)
        copy(folder, "recording-tools-source.tar", f"recording-tools-source-{platform}.tar")
    for arch in ("x64", "arm64"):
        names = assets["darwin-" + arch]
        mac_package_roles.verify(out / names[0], out / names[2], arch)
    mac = [assets["darwin-" + arch][2] for arch in ("x64", "arm64")]
    for platform, channel, names in (
        ("legacy-mac-metadata", "latest-mac.yml", mac),
        ("linux-x64-release", "latest-linux.yml", assets["linux-x64"]),
        ("linux-arm64-release", "latest-linux-arm64.yml", assets["linux-arm64"]),
        ("win32-x64-release", "latest.yml", assets["win32-x64"][:1]),
    ):
        copy(root / f"netcatty-{platform}", channel)
        verify_channel(out / channel, version, [out / n for n in names])
    links = re.findall(r"/releases/download/([^/]+)/([^)]+)\)", notes)
    if not links or any(tag != f"v{version}" or name not in sums for tag, name in links):
        raise ValueError("Release notes contain missing or incorrect download links")
    (out / "SHA256SUMS").write_text("".join(f"{sums[n]}  {n}\n" for n in sorted(sums)))


def verify_upload(out, assets):
    expected = {p.name: ("sha256:" + digest(p).hexdigest(), p.stat().st_size) for p in out.iterdir()}
    actual = {a["name"]: (a["digest"], a["size"]) for a in assets if a["state"] == "uploaded"}
    if actual != expected or len(assets) != len(expected):
        raise ValueError("Draft assets do not match the verified local packages")


if __name__ == "__main__":
    if sys.argv[1:] == ["--verify-upload"]:
        verify_upload(Path("release"), json.load(sys.stdin))
    else:
        version = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["package"]["version"]
        stage(Path("artifacts"), Path("release"), version, Path("release_notes.md").read_text())
