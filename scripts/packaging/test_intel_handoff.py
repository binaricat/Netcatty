import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


def load_module(name):
    spec = importlib.util.spec_from_file_location(
        name, Path(__file__).with_name(name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


handoff = load_module("intel-handoff")
selector = load_module("select-targets")


class SelectTargetsTest(unittest.TestCase):
    def assert_selection(self, selected, intel, other, **kwargs):
        actual_intel, actual_matrix = selector.select(selected, **kwargs)
        self.assertEqual(actual_intel, intel)
        self.assertEqual(
            [row["target"] for row in actual_matrix["include"]], other)
        self.assertNotIn("darwin-x64", other)

    def test_stable_all_and_macos(self):
        self.assert_selection("all", True, [
            "darwin-arm64", "win32-x64", "linux-x64", "linux-arm64"])
        self.assert_selection("macos", True, ["darwin-arm64"], signed=True)

    def test_single_platforms(self):
        self.assert_selection("darwin-x64", True, [])
        for target in ("darwin-arm64", "linux-x64", "linux-arm64", "win32-x64"):
            self.assert_selection(target, False, [target])

    def test_labs_stay_restricted(self):
        for kwargs in ({"source": True}, {"successor": True}, {"zip_only": True}):
            with self.assertRaises(ValueError):
                selector.select("darwin-arm64", signed=True, **kwargs)
        self.assert_selection("darwin-arm64", False, ["darwin-arm64"],
                              signed=True, source=True, trusted_lab_ref=True)
        self.assert_selection("darwin-arm64", False, ["darwin-arm64"],
                              signed=True, zip_only=True, trusted_lab_ref=True)
        self.assert_selection("darwin-x64", True, [], signed=True,
                              successor=True, trusted_lab_ref=True)
        self.assert_selection("linux-x64", False, ["linux-x64"],
                              successor=True, trusted_lab_ref=True)
        for target, kwargs in (
            ("darwin-x64", {"source": True, "signed": True}),
            ("darwin-x64", {"zip_only": True, "signed": True}),
            ("darwin-x64", {"successor": True}),
            ("all", {"successor": True}),
            ("darwin-arm64", {"source": True, "signed": True, "successor": True}),
            ("other", {}),
        ):
            with self.assertRaises(ValueError):
                selector.select(target, trusted_lab_ref=True, **kwargs)

    def test_release_dependencies_and_retry_contract(self):
        # The existing signed metadata and publish jobs require success of
        # BOTH paths. Single-target builds cannot accidentally publish, and
        # retry remains independent of all normal build jobs.
        text = (Path(__file__).resolve().parents[2] /
                ".github/workflows/build.yml").read_text()
        sections = {}
        for line in text.splitlines():
            if line.startswith("  ") and not line.startswith("   ") and line.endswith(":"):
                key = line.strip()[:-1]
                sections[key] = []
            elif line.startswith("    ") and sections:
                sections[key].append(line.strip())
        self.assertIn("if: \"!inputs.retry_publish_run\"", sections["select-targets"])
        self.assertIn("needs: select-targets", sections["build"])
        self.assertIn("needs: select-targets", sections["compile-intel"])
        self.assertIn("needs: [select-targets, compile-intel]", sections["package-intel"])
        self.assertIn("name: package-darwin-x64", sections["package-intel"])
        self.assertIn("needs: [select-targets, build, package-intel]", sections["legacy-mac-metadata"])
        self.assertIn("needs: [select-targets, build, package-intel, legacy-mac-metadata, release-tests]", sections["publish"])
        self.assertIn("if: needs.select-targets.outputs.release == 'true'", sections["publish"])
        self.assertFalse(any(line.startswith("needs:") for line in sections["retry-publish"]))
        self.assertIn("pattern: netcatty-*", sections["publish"])
        self.assertIn("pattern: netcatty-*", sections["retry-publish"])
        self.assertIn("bash scripts/packaging/check-upgrade.sh", sections["package-intel"])
        self.assertNotIn("uses: actions/cache/save@v6.1.0", sections["compile-intel"])


class HandoffTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.path = self.root / "handoff"
        self.path.mkdir()
        (self.root / "Cargo.toml").write_text('[workspace.package]\nversion = "2.0.0"\n')
        (self.root / "Cargo.lock").write_text("locked input\n")
        for name in handoff.BINARIES:
            (self.path / name).write_bytes(name.encode())
        self.sha = "a" * 40
        self.manifest = self.path / handoff.MANIFEST
        self.manifest.write_text(json.dumps(handoff.build_manifest(
            self.root, self.path, self.sha)))

    def test_verified_manifest(self):
        with patch.object(handoff, "inspect_macho") as inspect:
            handoff.verify(self.root, self.path, self.sha)
            self.assertEqual(inspect.call_count, 2)

    def test_digest_and_checkout_rejections(self):
        with patch.object(handoff, "inspect_macho") as inspect:
            with self.assertRaises(ValueError):
                handoff.verify(self.root, self.path, "b" * 40)
            (self.root / "Cargo.lock").write_text("changed")
            with self.assertRaises(ValueError):
                handoff.verify(self.root, self.path, self.sha)
            (self.root / "Cargo.lock").write_text("locked input\n")
            (self.root / "Cargo.toml").write_text('[workspace.package]\nversion = "2.0.1"\n')
            with self.assertRaises(ValueError):
                handoff.verify(self.root, self.path, self.sha)
            (self.root / "Cargo.toml").write_text('[workspace.package]\nversion = "2.0.0"\n')
            (self.path / "netcatty-gpui").write_bytes(b"tampered")
            with self.assertRaises(ValueError):
                handoff.verify(self.root, self.path, self.sha)
            inspect.assert_not_called()

    def test_symlink_extra_file_and_manifest_rejected(self):
        binary = self.path / "macos_recovery"
        binary.unlink()
        binary.symlink_to(self.path / "netcatty-gpui")
        with self.assertRaises(ValueError):
            handoff.verify(self.root, self.path, self.sha)
        binary.unlink()
        binary.write_bytes(b"macos_recovery")
        extra = self.path / "extra"
        extra.touch()
        with self.assertRaises(ValueError):
            handoff.verify(self.root, self.path, self.sha)
        extra.unlink()
        self.manifest.unlink()
        self.manifest.symlink_to(self.root / "Cargo.toml")
        with self.assertRaises(ValueError):
            handoff.verify(self.root, self.path, self.sha)

    def test_macho_arch_and_dependency_gates(self):
        with patch.object(handoff.subprocess, "check_output", return_value="arm64\n"):
            with self.assertRaises(ValueError):
                handoff.inspect_macho(self.path / "macos_recovery")
        with patch.object(handoff.subprocess, "check_output", side_effect=[
            "x86_64\n", "program:\n\t/opt/homebrew/lib/libcrypto.dylib (x)\n"]):
            with self.assertRaises(ValueError):
                handoff.inspect_macho(self.path / "macos_recovery")
        with patch.object(handoff.subprocess, "check_output", side_effect=[
            "x86_64\n", "program:\n\t/usr/lib/libSystem.B.dylib (x)\n"]),              patch.object(handoff.subprocess, "run") as run:
            handoff.inspect_macho(self.path / "macos_recovery")
            run.assert_called_once()


if __name__ == "__main__":
    unittest.main()
