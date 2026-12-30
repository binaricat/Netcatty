import hashlib
from pathlib import Path
import plistlib
import stat
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import mac_package_roles as roles


def fixture(path, backup=None, helper=b"helper", main=b"main", version="2.0.0"):
    with zipfile.ZipFile(path, "w") as archive:
        contents = {
            roles.MAIN: main,
            roles.HELPER: helper,
            roles.INFO: plistlib.dumps({
                "CFBundleIdentifier": "com.netcatty.app",
                "CFBundleExecutable": "Netcatty",
                "NetcattyNativeRuntime": "gpui",
                "CFBundleShortVersionString": version.partition("-rc.")[0],
                "CFBundleVersion": version.replace("-rc.", "fc"),
                "NetcattyVersion": version,
            }),
        }
        if backup is not None:
            contents[roles.BACKUP] = backup
        for name, data in contents.items():
            item = zipfile.ZipInfo(name)
            item.create_system = 3
            item.external_attr = (stat.S_IFREG | 0o755) << 16
            archive.writestr(item, data)


class PackageRoles(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.native = root / "Netcatty-2.0.0-mac-arm64.zip"
        self.migration = root / "Netcatty-2.0.0-migration-mac-arm64.zip"
        self.patch = patch.dict(roles.ROLLBACK, {
            "arm64": hashlib.sha256(b"arm64").hexdigest(),
            "x64": hashlib.sha256(b"x64").hexdigest(),
        })
        self.patch.start()
        self.addCleanup(self.patch.stop)
        fixture(self.native)
        fixture(self.migration, b"arm64")

    def verify(self):
        roles.verify(self.native, self.migration, "arm64")

    def test_distinct_roles(self):
        self.verify()
        fixture(self.native, b"arm64")
        with self.assertRaisesRegex(ValueError, "Unexpected rollback"):
            self.verify()

    def test_wrong_missing_arch_or_helper(self):
        for backup, error in [(None, "Missing regular"), (b"x64", "Wrong pinned"),
                              (b"tampered", "Wrong pinned")]:
            fixture(self.migration, backup)
            with self.assertRaisesRegex(ValueError, error):
                self.verify()
        fixture(self.migration, b"arm64", helper=b"other")
        with self.assertRaisesRegex(ValueError, "recovery helper differs"):
            self.verify()

    def test_path_cannot_swap_roles(self):
        with self.assertRaisesRegex(ValueError, "role/name"):
            roles.verify(self.migration, self.native, "arm64")
