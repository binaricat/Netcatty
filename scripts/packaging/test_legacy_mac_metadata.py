import base64
import hashlib
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch
from test_mac_package_roles import fixture
import mac_package_roles

mod = runpy.run_path(str(Path(__file__).with_name("legacy-mac-metadata.py")))
preflight = runpy.run_path(str(Path(__file__).parents[1] / "preflight-macos-upgrade.py"))


class LegacyMacMetadata(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.dirs = {arch: self.root / arch for arch in ("x64", "arm64")}
        self.payloads = {}
        self.hashes = patch.dict(mac_package_roles.ROLLBACK, {
            arch: hashlib.sha256(arch.encode()).hexdigest() for arch in self.dirs
        })
        self.hashes.start()
        self.addCleanup(self.hashes.stop)
        for arch, root in self.dirs.items():
            root.mkdir()
            checks = []
            for extension in ("zip",):
                name = f"Netcatty-2.0.0-migration-mac-{arch}.{extension}"
                fixture(root / name, backup=arch.encode())
                data = (root / name).read_bytes()
                self.payloads[name] = data
                checks.append(f"{hashlib.sha256(data).hexdigest()}  {name}\n")
            (root / "SHA256SUMS").write_text("".join(checks))

    def create(self, version="2.0.0", date="2026-12-27T09:00:00Z"):
        return mod["create"](version, date, self.dirs["x64"], self.dirs["arm64"])

    def test_old_builder_shape_and_real_digests(self):
        text = self.create()
        (self.root / "latest-mac.yml").write_text(text)
        version, files = preflight["manifest"](self.root)
        self.assertEqual(version, "2.0.0")
        self.assertEqual(list(files), [f"Netcatty-2.0.0-migration-mac-{arch}.{ext}" for arch, ext in mod["ASSETS"]])
        for name, data in self.payloads.items():
            self.assertEqual(files[name], (len(data), base64.b64encode(hashlib.sha512(data).digest()).decode()))
        self.assertIn("path: Netcatty-2.0.0-migration-mac-x64.zip\n", text)

    def test_missing_arch_zip_does_not_generate_manifest(self):
        (self.dirs["arm64"] / "Netcatty-2.0.0-migration-mac-arm64.zip").unlink()
        with self.assertRaisesRegex(ValueError, "Missing or unreadable"):
            self.create()

    def test_wrong_digest_rejected(self):
        (self.dirs["arm64"] / "Netcatty-2.0.0-migration-mac-arm64.zip").write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            self.create()

    def test_duplicate_checksum_rejected(self):
        sums = self.dirs["x64"] / "SHA256SUMS"
        sums.write_text(sums.read_text() * 2)
        with self.assertRaisesRegex(ValueError, "exactly one CI checksum"):
            self.create()

    def test_symlink_and_same_directory_rejected(self):
        original = self.dirs["x64"] / "Netcatty-2.0.0-migration-mac-x64.zip"
        target = self.root / "other"
        original.rename(target)
        original.symlink_to(target)
        with self.assertRaisesRegex(ValueError, "symlink"):
            self.create()
        with self.assertRaisesRegex(ValueError, "separate CI"):
            mod["create"]("2.0.0", "2026-12-27T09:00:00Z", self.dirs["x64"], self.dirs["x64"])

    def test_mislabeled_slim_zip_rejected_even_with_matching_checksum(self):
        root = self.dirs["arm64"]
        name = "Netcatty-2.0.0-migration-mac-arm64.zip"
        fixture(root / name)
        data = (root / name).read_bytes()
        (root / "SHA256SUMS").write_text(f"{hashlib.sha256(data).hexdigest()}  {name}\n")
        with self.assertRaisesRegex(ValueError, "Missing regular"):
            self.create()

    def test_invalid_version_or_date_rejected(self):
        for version in ("2.0.0-beta", "v2.0.0", "2.0.00", "../2.0.0"):
            with self.assertRaisesRegex(ValueError, "stable"):
                self.create(version=version)
        with self.assertRaisesRegex(ValueError, "zoned"):
            self.create(date="2026-12-27T09:00:00")


if __name__ == "__main__":
    unittest.main()
