"""Run one CI Cargo command using the private Netcatty compiler cache."""
import hashlib
import io
import json
import re
from contextlib import nullcontext
from datetime import datetime
import os
from pathlib import Path
import platform
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

VERSION = "v0.23.0"
# Mozilla's release archives. Intel Mac builds run on an ARM64 host.
ARCHIVES = {
    ("Darwin", "arm64"): ("aarch64-apple-darwin", "7fb58b9f629842d2922912ba81ef27b06c41f32e2b5b44db389b4a98da55753b"),
    ("Linux", "aarch64"): ("aarch64-unknown-linux-musl", "1fbb6f1e11cd2ffff123b448c45d4b436f79f308a7134a9f1bfb3f1138109007"),
    ("Linux", "x86_64"): ("x86_64-unknown-linux-musl", "14a7dbbc66390341a5107c442d01e2c79b384d9730eaa5e480c7fbb75133fecb"),
    ("Windows", "amd64"): ("x86_64-pc-windows-msvc", "46af930d69ee37e5a2153813d726b77597517c77a01d0744c56e2d19a4e7bc9d"),
}


def install(folder):
    target, digest = ARCHIVES[platform.system(), platform.machine().lower()]
    name = f"sccache-{VERSION}-{target}"
    url = f"https://github.com/mozilla/sccache/releases/download/{VERSION}/{name}.tar.gz"
    with urllib.request.urlopen(url, timeout=30) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("sccache archive checksum mismatch")
    exe = Path(folder) / ("sccache.exe" if os.name == "nt" else "sccache")
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        exe.write_bytes(archive.extractfile(f"{name}/{exe.name}").read())
    exe.chmod(0o755)
    return str(exe)


BUCKET = "netcatty-sccache"
USAGE = Path("target/sccache-usage.json")
ANSI_COLOR = re.compile(r"\x1b\[[0-9;]*m")
OBJECT = re.compile(r"([a-f0-9])/([a-f0-9])/([a-f0-9])/\1\2\3[a-f0-9]{61}")


def observations(lines, stats):
    # v0.23.0 emits a completed S3 read with the actual object key. A compiler
    # name or a "read started" message cannot distinguish concurrent misses.
    used = {}
    reads = writes = 0
    for line in lines:
        line = ANSI_COLOR.sub("", line)  # Windows emits colors even in the log file.
        if f"opendal::services] service=s3 name={BUCKET} path=" not in line:
            continue
        reads += line.rstrip().endswith(": read started")
        writes += line.rstrip().endswith(": write started")
        if not line.rstrip().endswith(": read finished"):
            continue
        key = line.split(" path=", 1)[1].split()[0]
        if OBJECT.fullmatch(key):
            when = datetime.fromisoformat(line[1:line.index(" ")]).timestamp()
            digest = key.rsplit("/", 1)[1]
            used[digest] = max(used.get(digest, 0), int(when))
    counters = dict(re.findall(r"^(Cache hits|Cache misses|Compilations) +([0-9]+) *$", stats, re.M))
    return dict(used=used, reads=reads, writes=writes, hits=int(counters["Cache hits"]),
                misses=int(counters["Cache misses"]), compiled=int(counters["Compilations"]))


def summary(data):
    hits, misses = data["hits"], data["misses"]
    rate = f"{hits / (hits + misses):.1%}" if hits + misses else "n/a"
    return (f"**sccache** | hit rate {rate} | {hits} hits | {data['compiled']} compilations"
            f" | ~{data['reads']} R2 reads / {data['writes']} writes")


def report(log, stats):
    with log.open(encoding="utf-8", errors="replace") as lines:
        data = observations(lines, stats)
    USAGE.parent.mkdir(exist_ok=True)
    USAGE.write_text(json.dumps(data, separators=(",", ":")), encoding="utf-8")
    print(summary(data))


def cache_directory():
    # Windows can still hold sccache.exe open after --stop-server returns.
    # The Actions runner owns RUNNER_TEMP and removes it after the job.
    if platform.system() == "Windows" and os.environ.get("RUNNER_TEMP"):
        return nullcontext(tempfile.mkdtemp(prefix="netcatty-sccache-", dir=os.environ["RUNNER_TEMP"]))
    return tempfile.TemporaryDirectory()


def run(command):
    # Only the daemon needs credentials. Keep them out of rustc, build scripts
    # and tests, and keep the app's OAuth settings out of the daemon at startup.
    cargo = os.environ.copy()
    endpoint = cargo.pop("SCCACHE_ENDPOINT", "")
    access = cargo.pop("SCCACHE_R2_ID", "")
    secret = cargo.pop("SCCACHE_R2_SECRET", "")
    mode = cargo.pop("SCCACHE_S3_RW_MODE", "READ_ONLY")
    if not (endpoint and access and secret):
        return subprocess.call(command, env=cargo)
    server = {k: v for k, v in cargo.items() if not k.startswith("VITE_SYNC_")}
    server.update(SCCACHE_ENDPOINT=endpoint, SCCACHE_BUCKET=BUCKET,
                  SCCACHE_REGION="auto", SCCACHE_S3_RW_MODE=mode,
                  AWS_ACCESS_KEY_ID=access, AWS_SECRET_ACCESS_KEY=secret,
                  SCCACHE_IDLE_TIMEOUT="0", SCCACHE_BASEDIRS=str(Path.cwd().resolve()))
    with cache_directory() as folder:
        try:
            log = Path(folder) / "operations.log"
            server.update(SCCACHE_ERROR_LOG=str(log), SCCACHE_LOG="opendal::services=debug")
            exe = install(folder)
            subprocess.run([exe, "--start-server"], env=server, check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except (OSError, subprocess.CalledProcessError):
            print("R2 cache unavailable. Compiling locally.", flush=True)
            return subprocess.call(command, env=cargo)
        try:
            # Preserve absolute paths deliberately embedded by Rust env!().
            return subprocess.call(command, env=dict(
                cargo, RUSTC_WRAPPER=exe,
                SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS="CARGO_MANIFEST_DIR,CARGO_MANIFEST_PATH,OUT_DIR"))
        finally:
            try:
                result = subprocess.run([exe, "--stop-server"], env=cargo,
                                        capture_output=True, text=True)
                report(log, result.stdout)
            except (OSError, KeyError, ValueError):
                print("sccache counters unavailable. No access report produced.")


if __name__ == "__main__":
    if sys.argv[1:] == ["--summary"]:
        message = (summary(json.loads(USAGE.read_text(encoding="utf-8"))) if USAGE.exists()
                   else "**sccache** | no remote cache statistics available")
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
            print(message, file=out)
    else:
        sys.exit(run(sys.argv[1:]))
