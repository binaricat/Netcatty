import base64
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch
from test_mac_package_roles import fixture
import mac_package_roles

import release


class NativeRelease(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.out = self.root / "public"
        self.version = "2.0.0"
        self.assets = release.packages(self.version)
        for target, names in self.assets.items():
            directory = self.folder(target)
            directory.mkdir()
            for name in names + ["recording-tools-source.tar"]:
                (directory / name).write_bytes(name.encode())
        # Tiny ZIPs with exact role/layout, substitute only the pinned hash
        # for test bytes; all production role validation is exercised.
        self.addCleanup(patch.stopall)
        patch.dict(mac_package_roles.ROLLBACK, {
            arch: mac_package_roles.hashlib.sha256(arch.encode()).hexdigest()
            for arch in ("x64", "arm64")
        }).start()
        for arch in ("x64", "arm64"):
            names = self.assets["darwin-" + arch]
            folder = self.folder("darwin-" + arch)
            fixture(folder / names[0], backup=None)
            fixture(folder / names[2], backup=arch.encode())
        linux = runpy.run_path(str(Path(__file__).with_name("linux-electron-feed.py")))
        for cpu, arch in (("arm64", "aarch64"), ("x64", "x86_64")):
            linux["build_manifest"](self.folder("linux-" + cpu), self.version, arch, 0)
        win = self.folder("win32-x64")
        name = self.assets["win32-x64"][0]
        sha = base64.b64encode(release.digest(win / name, "sha512").digest()).decode()
        (win / 'latest.yml').write_text(
            f"version: 2.0.0\nfiles:\n  - url: {name}\n    sha512: {sha}\n    size: {len(name)}\n"
            f"path: {name}\nsha512: {sha}\nreleaseDate: '2026-12-27T00:00:00Z'\n")
        for directory in self.root.iterdir():
            self.sums(directory)
        mac = runpy.run_path(str(Path(__file__).with_name("legacy-mac-metadata.py")))
        channel = self.root / "netcatty-legacy-mac-metadata"
        channel.mkdir()
        (channel / "latest-mac.yml").write_text(mac["create"](
            self.version, "2026-12-27T00:00:00Z", self.folder("darwin-x64"), self.folder("darwin-arm64")))
        self.sums(channel)
        self.notes = f"[Windows](https://github.com/binaricat/Netcatty/releases/download/v2.0.0/{name})"

    def folder(self, target):
        return self.root / f"netcatty-{target}-release"

    def sums(self, directory):
        (directory / "SHA256SUMS").write_text("".join(
            f"{release.digest(p).hexdigest()}  {p.name}\n" for p in directory.iterdir() if p.name != "SHA256SUMS"))

    def stage(self):
        release.stage(self.root, self.out, self.version, self.notes)

    def test_only_verified_assets_and_complete_draft(self):
        (self.folder("win32-x64") / "builder-debug.yml").write_text("not public")
        self.stage()
        self.assertFalse((self.out / "builder-debug.yml").exists())
        uploaded = [dict(name=p.name, size=p.stat().st_size, digest="sha256:" + release.digest(p).hexdigest(),
                         state="uploaded") for p in self.out.iterdir()]
        self.assertEqual(len(uploaded), 27)
        release.verify_upload(self.out, uploaded)
        with self.assertRaises(ValueError):
            release.verify_upload(self.out, uploaded[:-1])

    def test_refuse_preview(self):
        self.folder("win32-x64").rename(self.root / "netcatty-win32-x64-preview")
        with self.assertRaises(ValueError):
            self.stage()

    def test_refuse_wrong_channel_even_with_valid_checksum(self):
        win = self.folder("win32-x64")
        channel = win / "latest.yml"
        channel.write_text(channel.read_text().replace("win-x64.exe", "preview.exe"))
        self.sums(win)
        with self.assertRaisesRegex(ValueError, "channel"):
            self.stage()

    def test_refuse_changed_package(self):
        (self.folder("linux-x64") / self.assets["linux-x64"][0]).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.stage()

    def test_refuse_broken_download_link(self):
        self.notes = self.notes.replace("win-x64.exe", "missing.exe")
        with self.assertRaisesRegex(ValueError, "links"):
            self.stage()

    def test_refuse_migration_payload_in_canonical_zip(self):
        folder = self.folder("darwin-x64")
        fixture(folder / self.assets["darwin-x64"][0], backup=b"x64")
        self.sums(folder)
        with self.assertRaisesRegex(ValueError, "Unexpected rollback"):
            self.stage()

    def test_refuse_slim_payload_in_migration_zip(self):
        folder = self.folder("darwin-x64")
        fixture(folder / self.assets["darwin-x64"][2], backup=None)
        self.sums(folder)
        with self.assertRaisesRegex(ValueError, "Missing regular legacy rollback"):
            self.stage()
