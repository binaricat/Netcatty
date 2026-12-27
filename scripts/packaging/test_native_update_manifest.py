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


if __name__ == "__main__":
    unittest.main()
