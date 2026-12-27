import hashlib
import json
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
import unittest

tool = runpy.run_path(str(Path(__file__).with_name("native-update-manifest.py")))


class NativeManifest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.arm = self.root / "Netcatty-2.0.0-mac-arm64.zip"
        self.intel = self.root / "Netcatty-2.0.0-mac-x64.zip"
        self.arm.write_bytes(b"arm payload")
        self.intel.write_bytes(b"intel payload")
        self.arm_hash = hashlib.sha256(self.arm.read_bytes()).hexdigest()
        self.intel_hash = hashlib.sha256(self.intel.read_bytes()).hexdigest()
        self.manifest = self.root / tool["MANIFEST"]
        self.sig = self.root / (tool["MANIFEST"] + ".sig")

    def body(self, v="2.0.0"):
        return tool["build"](v, self.arm, self.arm_hash, self.intel, self.intel_hash)

    def test_native_v1_exact_metadata(self):
        body = self.body()
        self.assertEqual(body, self.body())
        data = json.loads(body)
        self.assertEqual((data["schema"], data["product"], data["channel"], data["tag"]),
                         (1, "com.netcatty.app", "stable", "v2.0.0"))
        self.assertEqual(len(data["assets"]), 2)
        for record, arch, path, digest in [
            (data["assets"][0], "aarch64", self.arm, self.arm_hash),
            (data["assets"][1], "x86_64", self.intel, self.intel_hash),
        ]:
            self.assertEqual(record, {
                "os": "macos", "arch": arch, "name": path.name,
                "url": f"https://github.com/binaricat/Netcatty/releases/download/v2.0.0/{path.name}",
                "size": path.stat().st_size, "sha256": digest,
            })

    def test_fail_closed_on_mislabel_corrupt_link_version(self):
        with self.assertRaisesRegex(ValueError, "asset name"):
            tool["build"]("2.0.0", self.intel, self.intel_hash, self.arm, self.arm_hash)
        # Obsolete native aliases are not another accepted public filename.
        obsolete = self.root / "Netcatty-GPUI-2.0.0-macos-arm64.zip"
        obsolete.write_bytes(self.arm.read_bytes())
        with self.assertRaisesRegex(ValueError, "asset name"):
            tool["build"]("2.0.0", obsolete, self.arm_hash, self.intel, self.intel_hash)
        with self.assertRaisesRegex(ValueError, "checksum"):
            tool["build"]("2.0.0", self.arm, "aa" * 32, self.intel, self.intel_hash)
        for version in ["v2.0.0", "2.00.0", "2.0.0-beta", "4294967296.0.0"]:
            with self.assertRaises(ValueError):
                self.body(version)
        target = self.root / "other"
        self.arm.rename(target)
        self.arm.symlink_to(target)
        with self.assertRaisesRegex(ValueError, "symlink"):
            self.body()

    def test_no_overwrite_or_wrong_filename(self):
        body = self.body()
        tool["write_new"](self.manifest, body)
        with self.assertRaises(FileExistsError):
            tool["write_new"](self.manifest, b"other")
        self.assertEqual(self.manifest.read_bytes(), body)
        with self.assertRaisesRegex(ValueError, "filename"):
            tool["write_new"](self.root / "latest-mac.yml", body)

    @unittest.skipUnless(shutil.which("openssl"), "requires an OpenSSL Ed25519 implementation")
    def test_ephemeral_signer_and_reject_any_wrong_input(self):
        openssl = shutil.which("openssl")
        key = self.root / "test-only.pem"
        public = self.root / "public.der"
        # Only this test creates a throwaway fixture key.
        generated = subprocess.run([openssl, "genpkey", "-algorithm", "Ed25519", "-out", key],
                                   capture_output=True)
        if generated.returncode != 0:
            self.skipTest("OpenSSL does not implement Ed25519 key generation")
        subprocess.run([openssl, "pkey", "-in", key, "-pubout", "-outform", "DER",
                        "-out", public], check=True, capture_output=True)
        raw = public.read_bytes()
        self.assertEqual(raw[:-32], tool["ED25519_SPKI"])
        approved = raw[-32:].hex()
        body = self.body()
        tool["write_new"](self.manifest, body)
        subprocess.run([openssl, "pkeyutl", "-sign", "-inkey", key, "-rawin", "-in",
                        self.manifest, "-out", self.sig], check=True, capture_output=True)
        signature = self.sig.read_bytes()
        self.assertEqual(len(signature), 64)
        tool["verify"](self.manifest, self.sig, body, approved, openssl)
        self.sig.write_bytes(bytes([signature[0] ^ 1]) + signature[1:])
        with self.assertRaisesRegex(ValueError, "verification failed"):
            tool["verify"](self.manifest, self.sig, body, approved, openssl)
        self.sig.write_bytes(signature)
        with self.assertRaisesRegex(ValueError, "verification failed"):
            tool["verify"](self.manifest, self.sig, body, "00" * 32, openssl)
        self.manifest.write_bytes(body + b" ")
        with self.assertRaisesRegex(ValueError, "does not match"):
            tool["verify"](self.manifest, self.sig, body, approved, openssl)
        self.manifest.write_bytes(body)
        self.arm.write_bytes(b"tampered payload")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            self.body()


class NativeManifestV2(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.manifest = self.root / tool["MANIFEST_V2"]
        self.sig = self.root / (tool["MANIFEST_V2"] + ".sig")
        self.rows = []
        for os_name, arch, form, suffix in [
            ("windows", "x86_64", "windows-nsis-legacy", "win-x64.exe"),
            ("windows", "x86_64", "windows-portable", "win-x64.zip"),
            ("linux", "x86_64", "linux-appimage", "linux-x86_64.AppImage"),
            ("linux", "aarch64", "linux-appimage", "linux-aarch64.AppImage"),
            ("linux", "x86_64", "linux-deb", "linux-amd64.deb"),
            ("linux", "aarch64", "linux-deb", "linux-arm64.deb"),
            ("linux", "x86_64", "linux-rpm", "linux-x86_64.rpm"),
            ("linux", "aarch64", "linux-rpm", "linux-aarch64.rpm"),
            ("linux", "x86_64", "linux-pacman", "linux-x64.pacman"),
            ("linux", "aarch64", "linux-pacman", "linux-aarch64.pacman"),
        ]:
            path = self.root / f"Netcatty-2.0.1-{suffix}"
            path.write_bytes(f"fixture-{form}-{arch}".encode())
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            self.rows.append((os_name, arch, form, path, digest))

    def body(self, rows=None):
        return tool["build_v2"]("2.0.1", self.rows if rows is None else rows)

    def test_exact_dist_suffixes_and_order_independent_manifest(self):
        body = self.body()
        self.assertEqual(body, self.body(list(reversed(self.rows))))
        data = json.loads(body)
        self.assertEqual((data["schema"], data["product"], data["channel"], data["tag"]),
                         (2, "com.netcatty.app", "stable", "v2.0.1"))
        self.assertEqual(len(data["assets"]), 10)
        expected = {(os_name, arch, form): (path, digest)
                    for os_name, arch, form, path, digest in self.rows}
        for asset in data["assets"]:
            identity = (asset["os"], asset["arch"], asset["form"])
            path, digest = expected.pop(identity)
            self.assertEqual(asset, {
                "os": identity[0], "arch": identity[1], "form": identity[2],
                "name": path.name,
                "url": f"https://github.com/binaricat/Netcatty/releases/download/v2.0.1/{path.name}",
                "size": path.stat().st_size, "sha256": digest,
            })
        self.assertFalse(expected)

    def test_reject_preview_confusion_duplicate_wrong_form_and_bad_hash(self):
        win, portable = self.rows[:2]
        with self.assertRaisesRegex(ValueError, "Unsupported"):
            self.body([(*win[:2], "windows-nsis-preview", *win[3:])])
        with self.assertRaisesRegex(ValueError, "asset name"):
            self.body([(*win[:3], *portable[3:])])
        with self.assertRaisesRegex(ValueError, "Unsupported"):
            self.body([(win[0], "aarch64", *win[2:])])
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            self.body([win, win])
        with self.assertRaisesRegex(ValueError, "At least one"):
            self.body([])
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.body([(*win[:4], "00" * 32)])
        with self.assertRaisesRegex(ValueError, "asset name"):
            self.body([("linux", "x86_64", "linux-deb", self.rows[2][3], self.rows[2][4])])
        path = win[3]
        target = self.root / "target"
        path.rename(target)
        path.symlink_to(target)
        with self.assertRaisesRegex(ValueError, "symlink"):
            self.body([win])

    @unittest.skipUnless(shutil.which("openssl"), "requires an OpenSSL Ed25519 implementation")
    def test_v2_exact_signed_bytes_and_separate_manifest_filenames(self):
        openssl = shutil.which("openssl")
        key = self.root / "fixture.pem"
        public = self.root / "fixture.der"
        proc = subprocess.run([openssl, "genpkey", "-algorithm", "Ed25519", "-out", key],
                              capture_output=True)
        if proc.returncode:
            self.skipTest("OpenSSL does not implement Ed25519 key generation")
        subprocess.run([openssl, "pkey", "-in", key, "-pubout", "-outform", "DER",
                        "-out", public], check=True, capture_output=True)
        raw = public.read_bytes()
        self.assertEqual(raw[:-32], tool["ED25519_SPKI"])
        approved = raw[-32:].hex()
        body = self.body()
        tool["write_new"](self.manifest, body, tool["MANIFEST_V2"])
        with self.assertRaises(FileExistsError):
            tool["write_new"](self.manifest, body, tool["MANIFEST_V2"])
        with self.assertRaisesRegex(ValueError, "filename"):
            tool["write_new"](self.root / tool["MANIFEST"], body, tool["MANIFEST_V2"])
        subprocess.run([openssl, "pkeyutl", "-sign", "-inkey", key, "-rawin", "-in",
                        self.manifest, "-out", self.sig], check=True, capture_output=True)
        tool["verify"](self.manifest, self.sig, body, approved, openssl, tool["MANIFEST_V2"])
        with self.assertRaisesRegex(ValueError, "filenames"):
            tool["verify"](self.manifest, self.sig, body, approved, openssl)
        signature = self.sig.read_bytes()
        self.sig.write_bytes(bytes([signature[0] ^ 1]) + signature[1:])
        with self.assertRaisesRegex(ValueError, "verification failed"):
            tool["verify"](self.manifest, self.sig, body, approved, openssl, tool["MANIFEST_V2"])
        self.sig.write_bytes(signature)
        self.manifest.write_bytes(body + b" ")
        with self.assertRaisesRegex(ValueError, "does not match"):
            tool["verify"](self.manifest, self.sig, body, approved, openssl, tool["MANIFEST_V2"])

    def test_cli_v2_requires_explicit_assets_and_preserves_mode_boundary(self):
        script = Path(__file__).with_name("native-update-manifest.py")
        os_name, arch, form, path, digest = self.rows[0]
        command = ["python3", str(script), "prepare", "--version", "2.0.1",
                   "--schema", "2", "--manifest", str(self.manifest)]
        self.assertNotEqual(subprocess.run(command, capture_output=True).returncode, 0)
        self.assertNotEqual(subprocess.run(command + ["--mac-x64", str(path)],
                                           capture_output=True).returncode, 0)
        subprocess.run(command + ["--asset", os_name, arch, form, str(path), digest],
                       check=True, capture_output=True)
        self.assertEqual(self.manifest.read_bytes(), self.body([self.rows[0]]))


if __name__ == "__main__":
    unittest.main()
