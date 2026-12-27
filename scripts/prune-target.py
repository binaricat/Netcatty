#!/usr/bin/env python3
"""Prune stale Cargo target/debug artifacts and old native-preview bundles."""

from __future__ import annotations

import argparse
from contextlib import ExitStack, contextmanager
import json
import os
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import time
from pathlib import Path

HASH_DIR_RE = re.compile(r"^[0-9a-f]{16}$")
PREVIEW_RE = re.compile(r"^native-preview-(\d+)(?:-(\d+))?$")
KEEP_NEWEST_HASH_DIRS = 3
RECENT_WINDOW_SECONDS = 180 * 60


def dir_size_bytes(path: Path) -> int:
    total = 0
    if not path.exists():
        return 0
    if path.is_file() or path.is_symlink():
        try:
            return path.lstat().st_size
        except OSError:
            return 0
    for root, _dirs, files in os.walk(path, followlinks=False):
        for fname in files:
            fpath = os.path.join(root, fname)
            try:
                total += os.lstat(fpath).st_size
            except OSError:
                pass
    return total


def preview_sort_key(path: Path) -> tuple[int, int, str]:
    m = PREVIEW_RE.match(path.name)
    if m:
        date_num = int(m.group(1))
        seq_num = int(m.group(2)) if m.group(2) is not None else 1
        return (date_num, seq_num, path.name)
    return (0, 0, path.name)


def plain_dir(path: Path) -> bool:
    try:
        entry = path.lstat()
    except FileNotFoundError:
        return False
    return stat.S_ISDIR(entry.st_mode) and not (
        getattr(entry, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    )


def idle_directory(path: Path) -> bool:
    """Keep a directory when an executable is running or inspection fails."""
    try:
        if sys.platform.startswith("linux"):
            # procfs is available even on runners that ship only BusyBox lsof.
            candidate = path.resolve(strict=True)
            if not Path("/proc/self/exe").is_symlink():
                return False
            for proc in Path("/proc").iterdir():
                if not proc.name.isdecimal():
                    continue
                try:
                    links = [proc / "exe", proc / "cwd", *(proc / "fd").iterdir()]
                except FileNotFoundError:
                    continue  # Process exited while enumerating.
                for link in links:
                    try:
                        if link.readlink().is_relative_to(candidate):
                            return False
                    except FileNotFoundError:
                        continue  # Exited process, closed fd, or kernel thread.
            return True
        if os.name == "nt":
            command = [
                "powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); "
                "Get-CimInstance Win32_Process -ErrorAction Stop | "
                "Select-Object Name,ExecutablePath | ConvertTo-Json -Compress",
            ]
            result = subprocess.run(command, capture_output=True, timeout=20, check=True)
            if result.stderr:
                return False
            processes = json.loads(result.stdout)
            if not isinstance(processes, list) or not processes:
                return False
            names = {p.name.casefold() for p in path.rglob("*.exe")}
            for proc in processes:
                image = proc["ExecutablePath"]
                if image and Path(image).is_relative_to(path):
                    return False
                if not image and proc["Name"].casefold() in names:
                    return False
            return True
        result = subprocess.run(["lsof", "-nP", "-Fp", "+D", str(path)],
                                capture_output=True, timeout=20, check=False)
        # lsof returns 1 with no output for an empty result; diagnostics indicate
        # incomplete inspection and cannot be treated as confirmation of idleness.
        return result.returncode == 1 and not result.stdout and not result.stderr
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError):
        return False


@contextmanager
def idle_cargo_build(debug: Path):
    # Hold the same nonblocking locks as Cargo through deletion. Recent Cargo
    # separates the artifact and build locks and also takes .cargo-lock.
    # Leave unrecognized layouts untouched, including partially initialized ones.
    with ExitStack() as locks:
        try:
            names = [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"]
            for name in names:
                lockfile = debug / name
                if lockfile.is_symlink() or not lockfile.is_file():
                    raise OSError("missing or unrecognized Cargo lock")
                handle = locks.enter_context(lockfile.open("r+b"))
                if os.name == "nt":
                    import msvcrt
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl
                    fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            print(f"keeping Cargo artifacts (busy or unverified: {exc})")
            yield False
        else:
            yield True


def remove_path(path: Path, dry_run: bool) -> int:
    size = dir_size_bytes(path)
    if not plain_dir(path) or not idle_directory(path):
        print(f"keeping {path} (in use or could not verify it is idle)")
        return 0
    if dry_run:
        print(f"[dry-run] would remove {path} ({size / (1024**3):.3f} GiB)")
    else:
        shutil.rmtree(path)
        print(f"removed {path} ({size / (1024**3):.3f} GiB)")
    return size


def prune_debug(debug_dir: Path, dry_run: bool) -> int:
    freed = 0
    now = time.time()
    incremental_dir = debug_dir / "incremental"
    if plain_dir(incremental_dir):
        freed += remove_path(incremental_dir, dry_run)

    # 2. Prune target/debug/build/<pkg>/<16-hex-hash> dirs
    build_dir = debug_dir / "build"
    if plain_dir(build_dir):
        for pkg_dir in sorted(build_dir.iterdir()):
            if not plain_dir(pkg_dir):
                continue
            hash_children: list[tuple[float, Path]] = []
            for child in pkg_dir.iterdir():
                if plain_dir(child) and HASH_DIR_RE.fullmatch(child.name):
                    try:
                        mtime = child.stat().st_mtime
                    except OSError:
                        continue
                    hash_children.append((mtime, child))
            if not hash_children:
                continue
            # Sort newest first by mtime
            hash_children.sort(key=lambda item: item[0], reverse=True)
            for idx, (mtime, child) in enumerate(hash_children):
                if idx < KEEP_NEWEST_HASH_DIRS:
                    continue
                if (now - mtime) <= RECENT_WINDOW_SECONDS:
                    continue
                freed += remove_path(child, dry_run)

    return freed


def staged_preview(path: Path) -> bool:
    # Match stage-native-app.py's output. An incomplete staging directory or an
    # unrelated user directory with a similar name must never be removed.
    if sys.platform == "darwin":
        app = path / "Netcatty GPUI.app"
        if list(path.iterdir()) != [app] or not plain_dir(app):
            return False
        try:
            info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        except (OSError, ValueError, plistlib.InvalidFileException):
            return False
        main = app / "Contents/MacOS/Netcatty"
        return (info.get("CFBundleExecutable") == "Netcatty" and info.get("NetcattyNativeRuntime") == "gpui"
                and main.is_file() and not main.is_symlink())
    binary = path / ("netcatty-gpui.exe" if os.name == "nt" else "netcatty-gpui")
    if binary.is_file() and plain_dir(path / "resources"):
        return {item.name for item in path.iterdir()} == {binary.name, "resources"}
    # Some callers wrap the staged non-macOS directory in a versioned folder.
    children = list(path.iterdir())
    if len(children) == 1 and plain_dir(children[0]):
        bundle = children[0]
        return (bundle / binary.name).is_file() and plain_dir(bundle / "resources") and (
            {item.name for item in bundle.iterdir()} == {binary.name, "resources"}
        )
    return False


def prune_target(repo_root: Path, dry_run: bool, previews_only: bool = False) -> int:
    target_dir = repo_root / "target"
    if not plain_dir(target_dir):
        print("No local target/ directory; nothing to prune.")
        return 0
    freed = 0
    debug_dir = target_dir / "debug"
    if not previews_only and plain_dir(debug_dir):
        with idle_cargo_build(debug_dir) as idle:
            if idle:
                freed += prune_debug(debug_dir, dry_run)

    previews = sorted(
        (p for p in target_dir.iterdir() if PREVIEW_RE.fullmatch(p.name)
         and plain_dir(p) and staged_preview(p)), key=preview_sort_key,
    )
    for old_preview in previews[:-1]:
        freed += remove_path(old_preview, dry_run)
    return freed


def main() -> int:
    parser = argparse.ArgumentParser(description="Prune stale Cargo target artifacts.")
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Show what would be deleted without removing anything.",
    )
    parser.add_argument("--previews-only", action="store_true",
                        help="Inspect only staged previews, leaving Cargo artifacts untouched.")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    freed_bytes = prune_target(repo_root, dry_run=args.dry_run, previews_only=args.previews_only)
    free_gib = shutil.disk_usage(repo_root).free / (1024**3)
    prefix = "[dry-run] would free" if args.dry_run else "freed"
    print(f"{prefix}: {freed_bytes} bytes ({freed_bytes / (1024**3):.3f} GiB) | disk free: {free_gib:.2f} GiB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
