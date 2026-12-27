"""Unit and tiny real-Cargo smoke tests; no full application compile/network."""
import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/dev-cargo-fast.py"
SPEC = importlib.util.spec_from_file_location("dev_cargo_fast", SCRIPT)
fast = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fast)


class EnvironmentTests(unittest.TestCase):
    def test_separate_output_roots_and_wrappers(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            inherited = {"CARGO_TARGET_DIR": "/shared", "CARGO_BUILD_BUILD_DIR": "/shared",
                         "CARGO_INCREMENTAL": "0", "RUSTC_WRAPPER": "sccache",
                         "RUSTC_WORKSPACE_WRAPPER": "other"}
            env = fast.build_environment(root, False, inherited)
            self.assertEqual(env["CARGO_TARGET_DIR"], str(root / "target/local-fast"))
            self.assertEqual(env["CARGO_BUILD_BUILD_DIR"], env["CARGO_TARGET_DIR"])
            self.assertNotIn("CARGO_INCREMENTAL", env)
            self.assertEqual(env["RUSTC_WRAPPER"], "")
            self.assertEqual(env["RUSTC_WORKSPACE_WRAPPER"], "")
            env = fast.build_environment(root, True, inherited)
            self.assertEqual(env["CARGO_TARGET_DIR"], str(root / "target/local-cached"))
            self.assertEqual(env["CARGO_BUILD_BUILD_DIR"], env["CARGO_TARGET_DIR"])
            self.assertEqual(env["CARGO_INCREMENTAL"], "0")
            self.assertFalse(Path(env["CARGO_TARGET_DIR"]).exists())

    @unittest.skipUnless(os.name == "posix", "Unix symlinks")
    def test_refuse_shared_symlink(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            shared = root / "shared"
            shared.mkdir()
            (root / "target").symlink_to(shared, target_is_directory=True)
            with self.assertRaisesRegex(ValueError, "redirected"):
                fast.build_environment(root, False, {})

    @unittest.skipUnless(os.name == "posix", "Unix socket only")
    def test_cache_only_local_and_bounded(self):
        with tempfile.TemporaryDirectory(prefix="nc-", dir="/tmp") as directory:
            root = Path(directory).resolve()
            inherited = {"SCCACHE_BUCKET": "remote", "SCCACHE_CONF": "/global",
                         "SCCACHE_SERVER_PORT": "4226", "SCCACHE_BASEDIRS": "/shared"}
            env = fast.build_environment(root, True, inherited)
            with patch.object(fast.shutil, "which", return_value="/test/sccache"), \
                 patch.object(fast.subprocess, "check_output", return_value="sccache 0.23.0\n"):
                executable, env = fast.cache_environment(root, env)
            self.assertNotIn("SCCACHE_BUCKET", env)
            self.assertNotIn("SCCACHE_SERVER_PORT", env)
            self.assertEqual(env["SCCACHE_CONF"], str(root / "target/local-sccache-v1/empty-config.toml"))
            self.assertEqual(env["SCCACHE_CACHE_SIZE"], "8G")
            self.assertEqual(env["SCCACHE_BASEDIRS"], "")
            self.assertEqual(env["RUSTC_WRAPPER"], executable)
            self.assertEqual(env["CARGO_INCREMENTAL"], "0")

    @unittest.skipUnless(os.name == "posix", "Unix socket only")
    def test_refuse_untested_old_cache(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            env = fast.build_environment(root, True, {})
            with patch.object(fast.shutil, "which", return_value="/test/sccache"), \
                 patch.object(fast.subprocess, "check_output", return_value="sccache 0.22.0\n"):
                with self.assertRaisesRegex(ValueError, "0.23.0"):
                    fast.cache_environment(root, env)


def pinned_cargo_available():
    if not shutil.which("rustup"):
        return False
    return "1.100.1-" in subprocess.check_output(["rustup", "toolchain", "list"], text=True)


@unittest.skipUnless(pinned_cargo_available(), "install pinned Cargo toolchain for smoke tests")
class CargoSmokeTests(unittest.TestCase):
    def create_fixture(self, root, text):
        root.mkdir()
        (root / "scripts").mkdir()
        (root / ".cargo").mkdir()
        shutil.copy(SCRIPT, root / "scripts/dev-cargo-fast.py")
        shutil.copy(ROOT / ".cargo/config.toml", root / ".cargo/config.toml")
        (root / "src").mkdir()
        (root / "dep/src").mkdir(parents=True)
        (root / "hot/src").mkdir(parents=True)
        (root / "Cargo.toml").write_text(
            '[package]\nname="netcatty-gpui"\nversion="0.1.0"\nedition="2024"\n'
            '[workspace]\nmembers=["hot"]\nexclude=["dep"]\nresolver="2"\n'
            '[dependencies]\ndep={path="dep"}\nhot={path="hot"}\n'
            '[profile.dev.package.hot]\nopt-level=3\n', encoding="utf-8")
        for package in ("dep", "hot"):
            (root / package / "Cargo.toml").write_text(
                f'[package]\nname="{package}"\nversion="0.1.0"\nedition="2024"\n', encoding="utf-8")
            (root / package / "src/lib.rs").write_text("pub fn value() -> i32 { 42 }\n", encoding="utf-8")
        (root / "src/main.rs").write_text(
            f'fn main() {{ println!("{text}:{{}}", dep::value() + hot::value()); }}\n', encoding="utf-8")
        subprocess.run(["cargo", "+1.100.1", "generate-lockfile", "--offline"], cwd=root,
                       check=True, capture_output=True)

    def call_wrapper(self, root, *args, env=None):
        return subprocess.run([sys.executable, str(root / "scripts/dev-cargo-fast.py"), *args],
                              cwd=root, env=env, check=True, text=True, capture_output=True)

    def test_profile_and_wrong_binary_regression(self):
        with tempfile.TemporaryDirectory() as directory:
            outer = Path(directory).resolve()
            first, second = outer / "first", outer / "second"
            self.create_fixture(first, "first")
            self.create_fixture(second, "second")
            env = dict(os.environ, CARGO_TARGET_DIR=str(outer / "shared"),
                       CARGO_BUILD_BUILD_DIR=str(outer / "shared"),
                       CARGO_INCREMENTAL="0", RUSTC_WRAPPER="must-not-run")
            result = self.call_wrapper(first, "run", "--offline", "-vv", env=env)
            self.assertEqual(result.stdout.strip(), "first:84")
            rustc_lines = {name: next(line for line in result.stderr.splitlines()
                                     if f"--crate-name {name} " in line)
                           for name in ("netcatty_gpui", "dep", "hot")}
            self.assertIn("-C incremental=", rustc_lines["netcatty_gpui"])
            self.assertIn("-C debuginfo=line-tables-only", rustc_lines["netcatty_gpui"])
            self.assertNotIn("-C incremental=", rustc_lines["dep"])
            self.assertNotIn("-C debuginfo=", rustc_lines["dep"])
            self.assertIn("-C opt-level=3", rustc_lines["hot"])
            self.assertEqual(self.call_wrapper(second, "run", "--offline", env=env).stdout.strip(), "second:84")
            self.assertEqual(self.call_wrapper(first, "run", "--offline", env=env).stdout.strip(), "first:84")
            self.assertFalse((outer / "shared").exists())
            self.assertTrue((first / "target/local-fast/CACHEDIR.TAG").is_file())
            self.assertTrue((second / "target/local-fast/CACHEDIR.TAG").is_file())
            warm = self.call_wrapper(first, "build", "--offline", "-vv", env=env)
            self.assertIn("Fresh netcatty-gpui", warm.stderr)

    @unittest.skipUnless(os.name == "posix" and os.environ.get("NETCATTY_TEST_SCCACHE") == "1",
                         "opt in with NETCATTY_TEST_SCCACHE=1 and sccache on PATH")
    def test_real_sccache_hits(self):
        with tempfile.TemporaryDirectory(prefix="nc-", dir="/tmp") as directory:
            root = Path(directory).resolve() / "fixture"
            self.create_fixture(root, "cached")
            try:
                first = self.call_wrapper(root, "--sccache", "run", "--offline", "-vv")
                self.assertEqual(first.stdout.strip(), "cached:84")
                self.assertNotIn("-C incremental=", first.stderr)
                target = root / "target/local-cached"
                env = fast.build_environment(root, True, os.environ)
                subprocess.run(["cargo", "+1.100.1", "clean", "--target-dir", str(target)],
                               cwd=root, env=env, check=True, capture_output=True)
                second = self.call_wrapper(root, "--sccache", "run", "--offline")
                self.assertEqual(second.stdout.strip(), "cached:84")
                stats = self.call_wrapper(root, "cache-stats").stdout
                self.assertRegex(stats, r"Cache hits \(Rust\)\s+[1-9]\d*")
                self.assertRegex(stats, r"Max cache size\s+8 GiB")
                self.assertIn(str(root / "target/local-sccache-v1/disk"), stats)
            finally:
                self.call_wrapper(root, "cache-stop")


if __name__ == "__main__":
    unittest.main()
