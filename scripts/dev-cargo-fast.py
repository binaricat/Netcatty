#!/usr/bin/env python3
"""Opt-in local Cargo edit/build loop; never use this for release packaging."""
import argparse
from contextlib import contextmanager
import json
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


def cache_environment(env):
    """One private Netcatty compiler cache per Unix user on this machine."""
    if os.name != "posix":
        raise ValueError("Isolated sccache mode currently requires Unix; use regular dev-fast on Windows.")
    executable = shutil.which("sccache")
    if not executable:
        raise ValueError("sccache is not installed; omit --sccache or install it yourself.")
    # Older versions may not honor the Unix-socket setting (and connect to an
    # unrelated daemon). Use the tested version or a newer security release.
    env = {key: val for key, val in env.items() if not key.upper().startswith("SCCACHE_")}
    version = subprocess.check_output([executable, "--version"], env=env, text=True, timeout=10).strip()
    match = re.fullmatch(r"sccache (\d+)\.(\d+)\.(\d+)", version)
    if not match or tuple(map(int, match.groups())) < (0, 23, 0):
        raise ValueError("Isolated cache mode requires sccache 0.23.0 or newer")
    # A fixed project-specific path lets independent clones/worktrees reuse
    # compiler results without ever sharing Cargo's target/build directories.
    storage = checked_directory(Path.home().resolve() / ".netcatty-dev-sccache-v2", private=True)
    disk = checked_directory(storage / "disk", private=True)
    socket = storage / "server.sock"
    # macOS sockaddr_un.sun_path is 104 bytes including the NUL.
    if len(str(socket).encode("utf-8")) >= 104 or "\\" in str(socket):
        raise ValueError("Home path unsupported by the private sccache socket; use regular dev-fast instead.")
    check_socket(socket)
    # Do not load a user/global configuration or inherit cloud backends,
    # distributed compilation, path normalization, or server settings.
    conf = storage / "empty-config.toml"
    # Atomically create an empty configuration: no partial writes for other
    # agents to observe, and never consult or modify the user's global config.
    try:
        fd = os.open(conf, os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW, 0o600)
    except FileExistsError:
        pass
    else:
        os.close(fd)
    info = conf.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid()
            or stat.S_IMODE(info.st_mode) & 0o077 or info.st_nlink != 1 or info.st_size != 0):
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


def check_socket(path):
    try:
        info = path.lstat()
    except FileNotFoundError:
        return
    if not stat.S_ISSOCK(info.st_mode) or info.st_uid != os.getuid():
        raise ValueError("Refusing unexpected sccache server socket")


@contextmanager
def cache_lock(env, name, *, exclusive, nonblocking=False):
    """Protect shared server lifecycle while allowing concurrent clients."""
    import fcntl  # only used in the optional Unix mode
    storage = Path(env["SCCACHE_SERVER_UDS"]).parent
    fd = os.open(storage / name, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    try:
        info = os.fstat(fd)
        if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid()
                or stat.S_IMODE(info.st_mode) & 0o077 or info.st_nlink != 1):
            raise ValueError("Unexpected lock in private sccache directory")
        flags = fcntl.LOCK_EX if exclusive else fcntl.LOCK_SH
        if nonblocking:
            flags |= fcntl.LOCK_NB
        try:
            fcntl.flock(fd, flags)
        except BlockingIOError as exc:
            raise ValueError("Shared Netcatty compiler cache is in use; stop clients first") from exc
        yield fd
    finally:
        # No explicit LOCK_UN: Cargo inherits this descriptor for cached
        # builds, so a parent interruption cannot prematurely release its lease.
        os.close(fd)


def server_stats(executable, env):
    check_socket(Path(env["SCCACHE_SERVER_UDS"]))
    raw = subprocess.check_output([executable, "--show-stats", "--stats-format=json"],
                                  env=env, text=True, timeout=15)
    stats = json.loads(raw)
    expected_location = "Local disk: " + json.dumps(env["SCCACHE_DIR"], ensure_ascii=False)
    if (not isinstance(stats, dict) or not isinstance(stats.get("stats"), dict)
            or "multi_level" not in stats["stats"] or "effective_cache_mode" not in stats
            or stats.get("cache_location") != expected_location
            or stats.get("max_cache_size") != 8 * 1024**3
            or stats.get("basedirs") != []
            or stats["stats"]["multi_level"] is not None
            or stats.get("effective_cache_mode") not in (None, "ReadWrite")):
        raise ValueError("Unexpected shared sccache server configuration; refusing to use or stop it")
    return stats


def prepare_server(executable, env, *, start):
    # All callers hold usage.lock: shared for builds/stats, exclusive for stop.
    # Serialize the startup+validation handshake, never start two disk servers.
    with cache_lock(env, "startup.lock", exclusive=True):
        stats = server_stats(executable, env)
        running = stats["effective_cache_mode"] == "ReadWrite"
        if start and not running:
            subprocess.run([executable, "--start-server"], env=env,
                           check=True, timeout=20, stdout=sys.stderr)
            running = server_stats(executable, env)["effective_cache_mode"] == "ReadWrite"
            if not running:
                raise ValueError("Could not verify the private sccache server")
        return running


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
            executable, env = cache_environment(env)
        if args.command.startswith("cache-"):
            stopping = args.command == "cache-stop"
            with cache_lock(env, "usage.lock", exclusive=stopping, nonblocking=stopping):
                running = prepare_server(executable, env, start=False)
                if stopping and not running:
                    print("Netcatty compiler cache server is not running")
                    return 0
                action = "--stop-server" if stopping else "--show-stats"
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
        if cache:
            with cache_lock(env, "usage.lock", exclusive=False) as lease:
                prepare_server(executable, env, start=True)
                return subprocess.call(cargo, env=env, cwd=root, pass_fds=(lease,))
        return subprocess.call(cargo, env=env, cwd=root)
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    sys.exit(main())
