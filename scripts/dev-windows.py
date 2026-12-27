"""Build, run or UI-test the Windows GPUI app from the workspace root."""
import argparse
from pathlib import Path
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--no-incremental", action="store_true")
    parser.add_argument("args", nargs=argparse.REMAINDER, metavar="{build,run,test} [Cargo options]")
    options = parser.parse_args()
    if not options.args or options.args[0] not in ("build", "run", "test"):
        parser.error("Choose build, run or test")
    command, *args = options.args
    if sys.platform != "win32":
        parser.error("Use Cargo directly outside Windows")

    cargo = ["cargo", "+1.100.1", command, "--locked", "-p", "netcatty-gpui", "--bin", "netcatty-gpui"]
    if not options.no_incremental:
        cargo.extend(["--config", "profile.dev.package.netcatty-gpui.incremental=true"])
    if command == "test":
        cargo.extend(["--features", "ui-tests"])
    return subprocess.call([*cargo, *args], cwd=Path(__file__).resolve().parents[1])


if __name__ == "__main__":
    sys.exit(main())
