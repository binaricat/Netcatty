import base64
import json
import os
from pathlib import Path
import runpy
import subprocess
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
        self.out = self.root / "release"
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
            f"path: {name}\nsha512: {sha}\nreleaseDate: '2026-12-27T00:00:00Z'\n"
            "minimumSystemVersion: 10.0.14393\n")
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
        suffix = "rc" if "-rc." in self.version else "release"
        return self.root / f"netcatty-{target}-{suffix}"

    def sums(self, directory):
        (directory / "SHA256SUMS").write_text("".join(
            f"{release.digest(p).hexdigest()}  {p.name}\n" for p in directory.iterdir() if p.name != "SHA256SUMS"))

    def stage(self):
        release.stage(self.root, self.out, self.version, self.notes)

    def test_publish_channels_and_failed_upload_retry(self):
        self.stage()
        self.exercise_publish("v1.2.4", False)
        self.version = "2.0.1-rc.1"
        self.root = self.root / "candidate"
        self.root.mkdir()
        self.out = self.root / "release"
        for target, names in release.packages(self.version).items():
            folder = self.folder(target)
            folder.mkdir()
            for name in names + ["recording-tools-source.tar"]:
                (folder / name).write_bytes(name.encode())
            if target.startswith("darwin-"):
                fixture(folder / names[0], version=self.version)
            self.sums(folder)
        generator = Path(__file__).resolve().parents[2] / ".github/scripts/generate-release-note.js"
        subprocess.run(["node", generator], cwd=self.root, check=True,
                       env={"PATH": os.environ["PATH"], "GITHUB_REF_NAME": "v" + self.version})
        self.notes = (self.root / "release_notes.md").read_text()
        self.stage()
        self.assertEqual(len(list(self.out.iterdir())), 20)
        self.assertFalse(any(p.name.endswith((".yml", ".blockmap", ".json")) or "migration" in p.name
                             for p in self.out.iterdir()))
        self.exercise_publish("v2.0.0", True)
        (self.folder("linux-x64") / "latest-linux.yml").touch()
        with self.assertRaisesRegex(ValueError, "Stable update channel"):
            release.stage(self.root, self.root / "rejected", self.version, self.notes)

    def exercise_publish(self, latest, rc):
        # Run the whole production shell script with no credentials or real gh calls.
        script = Path(__file__).resolve().with_name("publish.sh")
        tag = "v" + self.version
        sha = "c" * 40
        (self.root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{self.version}"\n')
        uploaded = [dict(name=p.name, size=p.stat().st_size, digest="sha256:" + release.digest(p).hexdigest(),
                         state="uploaded") for p in self.out.iterdir()]
        (self.root / "assets").write_text(json.dumps(uploaded))
        env = dict(PATH=os.environ["PATH"], GITHUB_ACTOR="binaricat", GITHUB_TRIGGERING_ACTOR="binaricat",
                   GITHUB_REPOSITORY="binaricat/Netcatty", GITHUB_EVENT_NAME="push", GITHUB_REF=f"refs/tags/{tag}",
                   GITHUB_REF_NAME=tag, GITHUB_SHA=sha, TIP=sha, RELATION="identical", LATEST=latest,
                   DRAFT=json.dumps(dict(tag_name=tag, draft=True, prerelease=rc)))
        fixture = r'''
git() { echo "$GITHUB_SHA"; }
gh() {
  echo "$*" >> calls
  case "$1 $2" in
    'api '*/git/ref/tags/*) echo "$TIP" ;;
    'api '*/compare/*) echo "$RELATION" ;;
    'api '*/releases/latest) echo "$LATEST" ;;
    'api --paginate') echo "${EXISTING:-}" ;;
    'release create') return 0 ;;
    'release view') echo 42 ;;
    'release upload') [[ ${FAIL:-} != upload ]] ;;
    'api '*/42/assets*) if [[ ${FAIL:-} == assets ]]; then echo '[]'; else cat assets; fi ;;
    'api '*/releases/42) echo "$DRAFT" ;;
    'api -X') jq '.draft=false' <<< "$DRAFT" ;;
    *) exit 1 ;;
  esac
}
source "$0"
'''
        retry = dict(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_REF="refs/heads/main",
                     GITHUB_REF_NAME="main", RETRY_TAG=tag, RETRY_SHA=sha, RELATION="ahead")
        for change in (dict(FAIL="upload"), dict(FAIL="assets"), dict(EXISTING="42", **retry),
                       dict(RELATION="diverged"), dict(TIP="moved"), dict(GITHUB_ACTOR="other"),
                       dict(GITHUB_REPOSITORY="fork/Netcatty"), dict(LATEST=tag.partition('-')[0]),
                       dict(LATEST="v10.0.0"), dict(DRAFT='{}'), dict(retry, RETRY_TAG="v2.1.0"), {}, retry):
            with self.subTest(tag=tag, change=change):
                calls = self.root / "calls"
                calls.write_text("")
                result = subprocess.run(["bash", "-c", fixture, script], cwd=self.root, env=env | change,
                                        capture_output=True, text=True)
                log = calls.read_text()
                if change not in ({}, retry):
                    self.assertNotEqual(result.returncode, 0)
                    self.assertNotIn("PATCH", log)
                    if change.get("FAIL"):
                        self.assertIn("release upload", log)
                    continue
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"release create {tag} --draft --verify-tag --prerelease={str(rc).lower()} --latest=false", log)
                self.assertIn(f"--title {tag} --notes-file release_notes.md", log)
                self.assertIn(f"PATCH repos/binaricat/Netcatty/releases/42 -F draft=false -F prerelease={str(rc).lower()} -f make_latest={str(not rc).lower()}", log)
                if rc:
                    self.assertIn("releases/latest", log.split("PATCH")[1])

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

    def test_windows_channel_requires_installer_floor(self):
        win = self.folder("win32-x64")
        channel = win / "latest.yml"
        body, floor = channel.read_text().rsplit("minimumSystemVersion:", 1)
        installer = win / self.assets["win32-x64"][0]
        for suffix in ("", "minimumSystemVersion: 10.0.14392\n", ("minimumSystemVersion:" + floor) * 2):
            with self.subTest(suffix=suffix), self.assertRaisesRegex(ValueError, "channel"):
                channel.write_text(body + suffix)
                release.verify_channel(channel, self.version, [installer])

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
