#!/usr/bin/env python3
"""Opt-in local Cargo edit/build loop; never use this for release packaging."""
import argparse
import os
import re
from pathlib import Path
import shutil
import stat
import subprocess
import sys


def checked_directory(path, private=False, create=True):
    """Reject redirected build roots (including Windows directory junctions)."""
    if path.resolve() != path:
        raise ValueError(f"Refusing redirected directory: {path}")
    if create:
        path.mkdir(mode=0o700 if private else 0o755, exist_ok=True)
    elif not path.exists():
        return path  # let Cargo create its own CACHEDIR.TAG
    if not path.is_dir() or path.resolve() != path:
        raise ValueError(f"Not a local directory: {path}")
    if private:
        info = path.stat()
        if info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) & 0o077:
            raise ValueError(f"Cache directory must be owned by you and private: {path}")
    return path


def build_environment(root, cache, environ):
    """Set both Cargo output paths, not just the public artifact directory."""
    target = checked_directory(root / "target")
    build = checked_directory(target / ("local-cached" if cache else "local-fast"), create=False)
    env = dict(environ)
    # Cargo's global CARGO_INCREMENTAL override would defeat package profiles.
    env.pop("CARGO_INCREMENTAL", None)
    # An inherited wrapper could accidentally enable cache + incremental.
    env["RUSTC_WRAPPER"] = ""
    env["RUSTC_WORKSPACE_WRAPPER"] = ""
    env["CARGO_TARGET_DIR"] = str(build)
    env["CARGO_BUILD_BUILD_DIR"] = str(build)
    # Match the existing Unix dev launchers unless the developer opts out.
    if sys.platform in ("darwin", "linux"):
        env.setdefault("CARGO_BUILD_JOBS", "4" if sys.platform == "darwin" else "5")
    if sys.platform == "darwin":
        cmake = target / "cmake-tools/cmake/data/bin/cmake"
        if cmake.is_file():
            env.setdefault("CMAKE", str(cmake))
        env.setdefault("CMAKE_POLICY_VERSION_MINIMUM", "3.5")
    if cache:
        env["CARGO_INCREMENTAL"] = "0"
    return env


def cache_environment(root, env):
    """Use a private, per-worktree sccache server and an 8 GiB disk cache."""
    if os.name != "posix":
        raise ValueError("Isolated sccache mode currently requires Unix; use regular dev-fast on Windows.")
    executable = shutil.which("sccache")
    if not executable:
        raise ValueError("sccache is not installed; omit --sccache or install it yourself.")
    # Older versions may not honor the Unix-socket setting (and connect to an
    # unrelated daemon). Use the tested version or a newer security release.
    env = {key: val for key, val in env.items() if not key.upper().startswith("SCCACHE_")}
    version = subprocess.check_output([executable, "--version"], env=env, text=True).strip()
    match = re.fullmatch(r"sccache (\d+)\.(\d+)\.(\d+)", version)
    if not match or tuple(map(int, match.groups())) < (0, 23, 0):
        raise ValueError("Isolated cache mode requires sccache 0.23.0 or newer")
    storage = checked_directory(root / "target" / "local-sccache-v1", private=True)
    disk = checked_directory(storage / "disk", private=True)
    socket = storage / "server.sock"
    # macOS sockaddr_un.sun_path is 104 bytes including the NUL.
    if len(os.fsencode(socket)) >= 104:
        raise ValueError("Checkout path too long for the private sccache socket; use a shorter worktree path.")
    if socket.is_symlink() or (socket.exists() and not stat.S_ISSOCK(socket.stat().st_mode)):
        raise ValueError("Refusing unexpected sccache server socket")
    # Do not load a user/global configuration or inherit cloud backends,
    # distributed compilation, path normalization, or server settings.
    conf = storage / "empty-config.toml"
    if not conf.exists():
        try:
            with conf.open("x", encoding="utf-8") as config:
                config.write("# No external or distributed caches.\n")
        except FileExistsError:
            pass
    if conf.is_symlink() or not conf.is_file() or conf.read_text(encoding="utf-8") != "# No external or distributed caches.\n":
        raise ValueError("Unexpected config in private sccache directory")
    env.update({
        "SCCACHE_CONF": str(conf),
        "SCCACHE_DIR": str(disk),
        "SCCACHE_CACHE_SIZE": "8G",
        "SCCACHE_SERVER_UDS": str(socket),
        "SCCACHE_IDLE_TIMEOUT": "300",
        "SCCACHE_BASEDIRS": "",
        "SCCACHE_BASEDIRS_GIT_ROOT": "off",
        "RUSTC_WRAPPER": executable,
    })
    return executable, env


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sccache", action="store_true", help="optional bounded local compiler cache (Unix)")
    parser.add_argument("command", choices=("check", "build", "run", "test", "cache-stats", "cache-stop"))
    parser.add_argument("-j", "--jobs", type=int)
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--features", action="append", default=[])
    parser.add_argument("--no-default-features", action="store_true")
    parser.add_argument("--all-features", action="store_true")
    parser.add_argument("--no-run", action="store_true", help="compile tests without running them")
    parser.add_argument("-v", "--verbose", action="count", default=0)
    # Only allow explicit Cargo options, not arbitrary --config/--target-dir
    # overrides. Arguments after -- go to the program or test harness.
    argv = sys.argv[1:]
    if "--" in argv:
        split = argv.index("--")
        argv, program_args = argv[:split], argv[split + 1:]
    else:
        program_args = []
    args = parser.parse_args(argv)
    if args.no_run and args.command != "test":
        parser.error("--no-run requires test")
    if program_args and args.command not in ("run", "test"):
        parser.error("Arguments after -- require run or test")
    if args.jobs is not None and args.jobs < 1:
        parser.error("--jobs must be positive")
    root = Path(__file__).resolve().parents[1]
    try:
        cache = args.sccache or args.command.startswith("cache-")
        env = build_environment(root, cache, os.environ)
        if cache:
            executable, env = cache_environment(root, env)
        if args.command.startswith("cache-"):
            action = "--show-stats" if args.command == "cache-stats" else "--stop-server"
            return subprocess.call([executable, action], env=env, cwd=root)
        # The only build driver is the pinned official Cargo toolchain.
        # Config-level path settings win over inherited Cargo config as well.
        cargo = ["cargo", "+1.100.1", args.command, "--locked", "--profile", "dev-fast",
                 "--target-dir", env["CARGO_TARGET_DIR"],
                 "-p", "netcatty-gpui", "--bin", "netcatty-gpui"]
        if args.command == "test":
            cargo.extend(["--features", "ui-tests"])
        if args.offline:
            cargo.append("--offline")
        if args.jobs is not None:
            cargo.extend(["-j", str(args.jobs)])
        for feature in args.features:
            cargo.extend(["--features", feature])
        for enabled, flag in ((args.no_default_features, "--no-default-features"),
                              (args.all_features, "--all-features"), (args.no_run, "--no-run")):
            if enabled:
                cargo.append(flag)
        if args.verbose:
            cargo.append("-" + "v" * args.verbose)
        if program_args:
            cargo.extend(["--", *program_args])
        if sys.platform == "darwin" and args.command == "run":
            env.setdefault("MallocLargeCache", "0")
        return subprocess.call(cargo, env=env, cwd=root)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    sys.exit(main())
