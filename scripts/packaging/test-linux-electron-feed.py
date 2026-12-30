#!/usr/bin/env python3
"""Offline tests; no network, release or installation side effects."""
import base64
import hashlib
from pathlib import Path
import runpy
import tempfile
import unittest

feed = runpy.run_path(str(Path(__file__).with_name("linux-electron-feed.py")))


class LegacyFeedTests(unittest.TestCase):
    def test_exact_arch_channels_and_checksums(self):
        for arch, (channel, suffixes) in feed["FORMATS"].items():
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as tmp:
                dist = Path(tmp)
                entries = []
                for suffix in suffixes:
                    name = "Netcatty-2.0.0-linux-" + suffix
                    content = suffix.encode()
                    (dist / name).write_bytes(content)
                    entries.append((name, base64.b64encode(hashlib.sha512(content).digest()).decode(), len(content)))
                manifest = feed["build_manifest"](dist, "2.0.0", arch, 0)
                self.assertEqual(manifest.name, channel)
                expected = ["version: 2.0.0", "files:"]
                for name, digest, size in entries:
                    expected.extend((f"  - url: {name}", f"    sha512: {digest}", f"    size: {size}"))
                expected.extend((f"path: {entries[0][0]}", f"sha512: {entries[0][1]}", "releaseDate: '1970-01-01T00:00:00Z'"))
                self.assertEqual(manifest.read_text(), "\n".join(expected) + "\n")
                baseline = manifest.read_bytes()
                self.assertEqual(feed["build_manifest"](dist, "2.0.0", arch, 0).read_bytes(), baseline)
                (dist / entries[-1][0]).unlink()
                with self.assertRaises(ValueError):
                    feed["build_manifest"](dist, "2.0.0", arch, 0)

    def test_empty_or_symlink_or_unstable_version_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            dist = Path(tmp)
            with self.assertRaises(ValueError):
                feed["build_manifest"](dist, "2.0.0-beta", "x86_64", 0)
            image = dist / "Netcatty-2.0.0-linux-x86_64.AppImage"
            image.touch()
            with self.assertRaises(ValueError):
                feed["build_manifest"](dist, "2.0.0", "x86_64", 0)
            image.unlink()
            (dist / "target").write_bytes(b"not a trusted asset")
            image.symlink_to("target")
            with self.assertRaises(ValueError):
                feed["build_manifest"](dist, "2.0.0", "x86_64", 0)


if __name__ == "__main__":
    unittest.main()
