import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import r2_cache


class R2CacheTests(unittest.TestCase):
    def test_no_secrets_runs_cargo_directly(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(r2_cache, "install") as install:
            with patch.object(subprocess, "call", return_value=0) as cargo:
                self.assertEqual(r2_cache.run(["cargo", "test"]), 0)
                cargo.assert_called_once_with(["cargo", "test"], env={})
            install.assert_not_called()

    def test_cache_credentials_are_only_passed_to_the_server(self):
        for mode in ("READ_ONLY", "READ_WRITE"):
            env = dict(SCCACHE_ENDPOINT="https://example.invalid", SCCACHE_R2_ID="test-id",
                       SCCACHE_R2_SECRET="example", SCCACHE_S3_RW_MODE=mode,
                       VITE_SYNC_GOOGLE_CLIENT_SECRET="app")
            with self.subTest(mode=mode), patch.dict(os.environ, env, clear=True), \
                    patch.object(r2_cache, "install", return_value="sccache"), \
                    patch.object(subprocess, "run") as cache, \
                    patch.object(subprocess, "call", return_value=101) as cargo:
                self.assertEqual(r2_cache.run(["cargo", "build"]), 101)
                start, stop = cache.call_args_list
                self.assertEqual(start.kwargs["env"]["SCCACHE_S3_RW_MODE"], mode)
                self.assertEqual(start.kwargs["env"]["AWS_SECRET_ACCESS_KEY"], "example")
                self.assertEqual(start.kwargs["env"]["SCCACHE_BASEDIRS"], str(Path.cwd().resolve()))
                self.assertNotIn("VITE_SYNC_GOOGLE_CLIENT_SECRET", start.kwargs["env"])
                self.assertEqual(stop.args[0], ["sccache", "--stop-server"])
                cargo.assert_called_once_with(["cargo", "build"], env={
                    "VITE_SYNC_GOOGLE_CLIENT_SECRET": "app", "RUSTC_WRAPPER": "sccache",
                    "SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS": "CARGO_MANIFEST_DIR,CARGO_MANIFEST_PATH,OUT_DIR"})

    def test_unavailable_cache_runs_build_once(self):
        env = dict(SCCACHE_ENDPOINT="offline", SCCACHE_R2_ID="id", SCCACHE_R2_SECRET="example")
        with patch.dict(os.environ, env, clear=True), patch.object(r2_cache, "install", side_effect=OSError), \
                patch.object(subprocess, "call", return_value=0) as cargo:
            self.assertEqual(r2_cache.run(["cargo", "build"]), 0)
            cargo.assert_called_once_with(["cargo", "build"], env={})

    def test_windows_runner_cleans_up_the_executable_after_the_job(self):
        with tempfile.TemporaryDirectory() as runner, patch.dict(os.environ, RUNNER_TEMP=runner), \
                patch.object(r2_cache.platform, "system", return_value="Windows"):
            with r2_cache.cache_directory() as folder:
                exe = Path(folder) / "sccache.exe"
                exe.touch()
            self.assertEqual(exe.parent.parent, Path(runner))
            self.assertTrue(exe.exists())

    def test_guarded_releases_write_but_pull_requests_cannot_select_writer(self):
        workflows = Path(__file__).resolve().parents[2] / ".github/workflows"
        build = (workflows / "build.yml").read_text()
        test = (workflows / "test.yml").read_text()
        policy = build.split("      write_r2:", 1)[1].split("      write_cache:", 1)[0]
        self.assertIn("github.repository == 'binaricat/Netcatty'", policy)
        self.assertIn("steps.guard.outputs.release == 'true' ||", policy)
        self.assertIn("github.ref == 'refs/heads/main' && !inputs.sign_mac", policy)
        self.assertIn("fail-fast: false", build)
        for source, condition, count in [
            (build, "needs.select-targets.outputs.write_r2 == 'true'", 2),
            (test, "github.event_name == 'push' && github.ref == 'refs/heads/main'", 1),
        ]:
            for field in ("ACCESS_KEY_ID", "SECRET_ACCESS_KEY"):
                writer = "secrets.SCCACHE_R2_WRITE_" + field
                self.assertEqual(source.count(writer), count)
                self.assertEqual(source.count(condition + " && " + writer), count)
        self.assertNotIn("SCCACHE_R2_WRITE", build.split("  release-tests:", 1)[1])
