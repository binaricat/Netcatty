"""Unit and tiny real-Cargo smoke tests; no full application compile/network."""
import hashlib
import importlib.util
import json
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
            with patch.object(fast.Path, "home", return_value=root), \
                 patch.object(fast.shutil, "which", return_value="/test/sccache"), \
                 patch.object(fast.subprocess, "check_output", return_value="sccache 0.23.0\n"):
                executable, env = fast.cache_environment(env)
            self.assertNotIn("SCCACHE_BUCKET", env)
            self.assertNotIn("SCCACHE_SERVER_PORT", env)
            self.assertEqual(env["SCCACHE_CONF"], str(root / ".netcatty-dev-sccache-v2/empty-config.toml"))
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
                    fast.cache_environment(env)

    @unittest.skipUnless(os.name == "posix", "Unix cache leases")
    def test_shared_clients_exclude_stop(self):
        with tempfile.TemporaryDirectory(prefix="nc-", dir="/tmp") as directory:
            root = Path(directory).resolve()
            env = {"SCCACHE_SERVER_UDS": str(root / "server.sock")}
            with fast.cache_lock(env, "usage.lock", exclusive=False):
                with fast.cache_lock(env, "usage.lock", exclusive=False):
                    with self.assertRaisesRegex(ValueError, "in use"):
                        with fast.cache_lock(env, "usage.lock", exclusive=True, nonblocking=True):
                            self.fail("exclusive lock acquired during active build")
            with fast.cache_lock(env, "usage.lock", exclusive=True, nonblocking=True):
                pass

    @unittest.skipUnless(os.name == "posix", "Unix cache validation")
    def test_refuse_mismatched_server_config(self):
        with tempfile.TemporaryDirectory(prefix="nc-", dir="/tmp") as directory:
            root = Path(directory).resolve()
            env = {"SCCACHE_DIR": str(root / "disk"), "SCCACHE_SERVER_UDS": str(root / "sock")}
            valid = {"cache_location": "Local disk: " + json.dumps(env["SCCACHE_DIR"]),
                     "max_cache_size": 8 * 1024**3, "basedirs": [],
                     "stats": {"multi_level": None}, "effective_cache_mode": "ReadWrite"}
            with patch.object(fast.subprocess, "check_output", return_value=json.dumps(valid)):
                self.assertEqual(fast.server_stats("/test/sccache", env), valid)
            for field, wrong in (("cache_location", "Remote cache"), ("max_cache_size", 20 * 1024**3),
                                 ("basedirs", ["/different/worktree"]), ("effective_cache_mode", "ReadOnly"),
                                 ("stats", {"multi_level": {}})):
                with self.subTest(field=field):
                    invalid = dict(valid, **{field: wrong})
                    with patch.object(fast.subprocess, "check_output", return_value=json.dumps(invalid)):
                        with self.assertRaisesRegex(ValueError, "Unexpected shared sccache"):
                            fast.server_stats("/test/sccache", env)


def pinned_cargo_available():
    if not shutil.which("rustup"):
        return False
    return "1.100.1-" in subprocess.check_output(["rustup", "toolchain", "list"], text=True)


@unittest.skipUnless(pinned_cargo_available(), "install pinned Cargo toolchain for smoke tests")
class CargoSmokeTests(unittest.TestCase):
    def create_fixture(self, root, text, vendor=None, value=42):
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
            + ('shareddep="0.1.0"\n' if vendor else '')
            + '[profile.dev.package.hot]\nopt-level=3\n', encoding="utf-8")
        for package in ("dep", "hot"):
            (root / package / "Cargo.toml").write_text(
                f'[package]\nname="{package}"\nversion="0.1.0"\nedition="2024"\n', encoding="utf-8")
            (root / package / "src/lib.rs").write_text(
                f"pub fn value() -> i32 {{ {value} }}\n", encoding="utf-8")
        extra = " + shareddep::value()" if vendor else ""
        (root / "src/main.rs").write_text(
            f'fn main() {{ println!("{text}:{{}}", dep::value() + hot::value(){extra}); }}\n', encoding="utf-8")
        if vendor:
            config = root / ".cargo/config.toml"
            with config.open("a", encoding="utf-8") as out:
                out.write('\n[source.crates-io]\nreplace-with="vendored"\n[source.vendored]\n'
                          f'directory={json.dumps(str(vendor))}\n')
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
            outer = Path(directory).resolve()
            home = outer / "home"
            home.mkdir()
            # Do not create a real user cache or change global toolchain state.
            env = dict(os.environ, HOME=str(home),
                       RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
                       CARGO_HOME=os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")))
            vendor = outer / "vendor"
            shared = vendor / "shareddep-0.1.0"
            (shared / "src").mkdir(parents=True)
            (shared / "Cargo.toml").write_text(
                '[package]\nname="shareddep"\nversion="0.1.0"\nedition="2024"\n', encoding="utf-8")
            (shared / "src/lib.rs").write_text("pub fn value() -> i32 { 10 }\n", encoding="utf-8")
            checksums = {str(file.relative_to(shared)): hashlib.sha256(file.read_bytes()).hexdigest()
                         for file in shared.rglob("*") if file.is_file()}
            (shared / ".cargo-checksum.json").write_text(
                json.dumps({"files": checksums, "package": None}), encoding="utf-8")
            first, second = outer / "first", outer / "second"
            self.create_fixture(first, "first", vendor=vendor, value=42)
            self.create_fixture(second, "second", vendor=vendor, value=24)
            try:
                run = self.call_wrapper(first, "--sccache", "run", "--offline", "-vv", env=env)
                self.assertEqual(run.stdout.strip(), "first:94")
                self.assertNotIn("-C incremental=", run.stderr)
                stats1 = self.call_wrapper(first, "cache-stats", env=env).stdout
                self.assertRegex(stats1, r"Cache hits\s+0")
                self.assertEqual(self.call_wrapper(second, "--sccache", "run", "--offline", "-vv", env=env).stdout.strip(), "second:58")
                stats2 = self.call_wrapper(second, "cache-stats", env=env).stdout
                # A shared (vendored registry) crate is identical; worktree
                # path crates and final binaries differ. This hit came from
                # another worktree with no path rewriting or output sharing.
                self.assertRegex(stats2, r"Cache hits \(Rust\)\s+1\b")
                self.assertRegex(stats2, r"Max cache size\s+8 GiB")
                self.assertIn(str(home / ".netcatty-dev-sccache-v2/disk"), stats2)
                self.assertTrue((first / "target/local-cached/CACHEDIR.TAG").is_file())
                self.assertTrue((second / "target/local-cached/CACHEDIR.TAG").is_file())

                target = first / "target/local-cached"
                clean_env = fast.build_environment(first, True, env)
                subprocess.run(["cargo", "+1.100.1", "clean", "--target-dir", str(target)],
                               cwd=first, env=clean_env, check=True, capture_output=True)
                self.assertEqual(self.call_wrapper(first, "--sccache", "run", "--offline", "-vv", env=env).stdout.strip(), "first:94")
                stats3 = self.call_wrapper(first, "cache-stats", env=env).stdout
                self.assertRegex(stats3, r"Cache hits \(Rust\)\s+[2-9]\d*")
                self.call_wrapper(first, "cache-stop", env=env)

                # Start two rebuilding clients simultaneously from stopped
                # state. A single private server should come up without
                # racing the disk cache, and both binaries must be correct.
                for root in (first, second):
                    clean_env = fast.build_environment(root, True, env)
                    subprocess.run(["cargo", "+1.100.1", "clean", "--target-dir",
                                    clean_env["CARGO_TARGET_DIR"]],
                                   cwd=root, env=clean_env, check=True, capture_output=True)
                args = ["--sccache", "run", "--offline", "-vv"]
                procs = [subprocess.Popen([sys.executable, str(root / "scripts/dev-cargo-fast.py"), *args],
                                          cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                          text=True) for root in (first, second)]
                for process, expected in zip(procs, ("first:94", "second:58")):
                    stdout, stderr = process.communicate(timeout=30)
                    self.assertEqual(process.returncode, 0, stderr)
                    self.assertEqual(stdout.strip(), expected)
                stats = self.call_wrapper(first, "cache-stats", env=env).stdout
                self.assertRegex(stats, r"Max cache size\s+8 GiB")
                self.assertRegex(stats, r"Cache hits \(Rust\)\s+[2-9]\d*")
                self.call_wrapper(first, "cache-stop", env=env)

                # A daemon at the same private socket with a different limit
                # must be refused, not used or terminated by the wrapper.
                with patch.object(fast.Path, "home", return_value=home):
                    exe, foreign = fast.cache_environment(fast.build_environment(first, True, env))
                foreign["SCCACHE_CACHE_SIZE"] = "1G"
                subprocess.run([exe, "--start-server"], env=foreign, check=True, capture_output=True)
                try:
                    for command in ("cache-stats", "cache-stop", "--sccache"):
                        options = [command] if command != "--sccache" else [command, "build", "--offline"]
                        refusal = subprocess.run([sys.executable, str(first / "scripts/dev-cargo-fast.py"), *options],
                                                 env=env, cwd=first, text=True, capture_output=True)
                        self.assertNotEqual(refusal.returncode, 0)
                        self.assertIn("Unexpected shared sccache server configuration", refusal.stderr)
                    observed = json.loads(subprocess.check_output(
                        [exe, "--show-stats", "--stats-format=json"], env=foreign, text=True))
                    self.assertEqual(observed["max_cache_size"], 1024**3)
                    self.assertEqual(observed["effective_cache_mode"], "ReadWrite")
                finally:
                    subprocess.run([exe, "--stop-server"], env=foreign, check=True, capture_output=True)
            finally:
                self.call_wrapper(first, "cache-stop", env=env)


if __name__ == "__main__":
    unittest.main()
