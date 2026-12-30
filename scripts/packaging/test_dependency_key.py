import subprocess
import tempfile
import unittest
from pathlib import Path

from dependency_key import dependency_key


class BuildCacheTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.write(".cargo/config.toml", "[profile.dev]\nincremental = true")
        self.write("app/Cargo.toml", '[package]\nname = "app"\nversion.workspace = true')
        self.write("vendor/lib/Cargo.toml", '[package]\nname = "lib"\nversion = "1.0.0"')

    def write(self, path, contents):
        dest = self.root / path
        dest.parent.mkdir(exist_ok=True, parents=True)
        dest.write_text(contents, encoding="utf-8")

    def key(self, release, dep="1.0.0"):
        self.write("Cargo.toml", f'''[workspace]
members = ["app"]
[workspace.package]
version = "{release}"
''')
        self.write("Cargo.lock", f'''[[package]]
name = "app"
version = "{release}"
[[package]]
name = "lib"
version = "{dep}"
source = "registry+https://github.com/rust-lang/crates.io-index"
''')
        return dependency_key(self.root)

    def test_version_bump_keeps_cache_and_cargo_inputs_invalidate_it(self):
        original = self.key("2.0.1-rc.1")
        self.assertEqual(original, self.key("2.0.1-rc.2"))
        self.assertEqual(original, self.key("2.0.1"))
        self.assertNotEqual(original, self.key("2.0.1", "1.0.1"))
        for path in ("app/Cargo.toml", "vendor/lib/Cargo.toml", ".cargo/config.toml"):
            with self.subTest(path=path):
                before = self.key("2.0.1")
                with (self.root / path).open("a", encoding="utf-8") as out:
                    if path == ".cargo/config.toml":
                        out.write("\n[build]\njobs = 4\n")
                    else:
                        out.write("\n[features]\nnew = []\n")
                self.assertNotEqual(before, self.key("2.0.1"))

    def test_preview_reuse_requires_matching_build_inputs(self):
        build = (Path(__file__).resolve().parents[2] / ".github/workflows/build.yml").read_text()
        paths = build.split("git ls-tree HEAD -- ", 1)[1].split(" |", 1)[0].split()

        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root).strip()

        def snapshot():
            git("add", ".")
            return git("ls-tree", git("write-tree").decode(), "--", *paths)

        git("init", "-q")
        self.key("2.0.1-rc.1")
        previous = snapshot()
        self.write("docs/guide.md", "new guide")
        self.assertEqual(previous, snapshot())
        self.key("2.0.1-rc.2")
        current = snapshot()
        self.assertNotEqual(previous, current)
        for path in ("app/src/main.rs", "crates/netcatty-macos-recovery/src/main.rs", "app/assets/icon.svg",
                     "shared/contextKeys.cjs", "packages/sponsors/initial.json",
                     "scripts/packaging/linux-builder.sh", ".github/workflows/build.yml"):
            with self.subTest(path=path):
                self.write(path, "new input")
                previous, current = current, snapshot()
                self.assertNotEqual(previous, current)

    def test_package_triggers_and_warning_policy(self):
        root = Path(__file__).resolve().parents[2]
        build = (root / ".github/workflows/build.yml").read_text()
        triggers = build.split("permissions:", 1)[0]
        self.assertNotIn("pull_request:", triggers)
        self.assertNotIn("branches:", triggers)
        for trigger in ("schedule:", "workflow_dispatch:", "tags:"):
            self.assertIn(trigger, triggers)
        test = (root / ".github/workflows/test.yml").read_text()
        self.assertIn("pull_request:", test)
        self.assertIn("branches: [main]", test)
        self.assertIn("CARGO_BUILD_WARNINGS: deny", test)
        for job in ("build", "compile-intel"):
            body = build.split(f"\n  {job}:\n", 1)[1].split("\n    steps:", 1)[0]
            self.assertIn("CARGO_BUILD_WARNINGS: deny", body)
        self.assertIn("-e CARGO_BUILD_WARNINGS", (root / "scripts/packaging/linux-builder.sh").read_text())
