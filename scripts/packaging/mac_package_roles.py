"""Validate native and legacy migration ZIP roles without extracting or executing them."""
import argparse
import hashlib
from pathlib import Path
import plistlib
import stat
import zipfile

ROLLBACK = {
    "arm64": "930682774eb9fd86f3d38b8023ecb490fc33b4b9fbe382fe5b8e462e353fc9a7",
    "x64": "5f1d96c1afd0e18e59db4166e1b49f92b141444d4225bd943d3ff2867b18c0de",
}
APP = "Netcatty.app/"
BACKUP = APP + "Contents/Resources/rollback.zip"
HELPER = APP + "Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt"
MAIN = APP + "Contents/MacOS/Netcatty"
INFO = APP + "Contents/Info.plist"


def inspect(path, arch, migration):
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        if (len(names) != len(set(names))
                or not all(n.startswith(APP) and ".." not in n.split("/") and "\\" not in n for n in names)
                or not {INFO, MAIN, HELPER}.issubset(names)):
            raise ValueError(f"Invalid app archive layout: {path.name}")
        for name in (INFO, MAIN, HELPER):
            item = archive.getinfo(name)
            if not stat.S_ISREG(item.external_attr >> 16) or item.file_size == 0:
                raise ValueError(f"Invalid app member: {name}")
        if archive.getinfo(INFO).file_size > 1 << 20:
            raise ValueError("Oversized Info.plist")
        info = plistlib.loads(archive.read(INFO))
        if (info.get("CFBundleIdentifier"), info.get("CFBundleExecutable"),
                info.get("NetcattyNativeRuntime")) != ("com.netcatty.app", "Netcatty", "gpui"):
            raise ValueError("Wrong native application identity")
        short = info["CFBundleShortVersionString"]
        version = info.get("NetcattyVersion", short)
        if short != version.partition("-rc.")[0] or info.get("CFBundleVersion", short) != version.replace("-rc.", "fc"):
            raise ValueError("Wrong macOS build version")
        role = "migration-" if migration else ""
        if path.name != f"Netcatty-{version}-{role}mac-{arch}.zip":
            raise ValueError("Wrong macOS archive role/name")
        if migration:
            if BACKUP not in names or not stat.S_ISREG(archive.getinfo(BACKUP).external_attr >> 16):
                raise ValueError("Missing regular legacy rollback")
            if not 0 < archive.getinfo(BACKUP).file_size <= 256 << 20:
                raise ValueError("Invalid rollback size")
            with archive.open(BACKUP) as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != ROLLBACK[arch]:
                    raise ValueError("Wrong pinned legacy rollback")
        elif any(n.rstrip("/").casefold() == BACKUP.casefold() for n in names):
            raise ValueError("Unexpected rollback in native ZIP")
        with archive.open(HELPER) as stream:
            return version, hashlib.file_digest(stream, "sha256").hexdigest()


def verify(native, migration, arch):
    if inspect(native, arch, False) != inspect(migration, arch, True):
        raise ValueError("Native and migration version or recovery helper differs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native", type=Path)
    parser.add_argument("migration", type=Path)
    parser.add_argument("arch", choices=ROLLBACK)
    args = parser.parse_args()
    verify(args.native, args.migration, args.arch)
