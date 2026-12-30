#!/usr/bin/env python3
"""Build and stage native FFmpeg tools for Netcatty's desktop recordings."""
import argparse
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SOURCES = {
    "libvpx-1.15.2": ("https://github.com/webmproject/libvpx/archive/refs/tags/v1.15.2.tar.gz", "libvpx-1.15.2.tar.gz", "26fcd3db88045dee380e581862a6ef106f49b74b6396ee95c2993a260b4636aa", ["LICENSE", "PATENTS"]),
    "opus-1.6.1": ("https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz", "opus-1.6.1.tar.gz", "6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1", ["COPYING"]),
    "SDL2-2.32.10": ("https://www.libsdl.org/release/SDL2-2.32.10.tar.gz", "SDL2-2.32.10.tar.gz", "5f5993c530f084535c65a6879e9b26ad441169b3e25d789d83287040a9ca5165", ["LICENSE.txt"]),
    "ffmpeg-8.0.4": ("https://ffmpeg.org/releases/ffmpeg-8.0.4.tar.xz", "ffmpeg-8.0.4.tar.xz", "4ac09a40b68b0d5328c195b264ed92021d821bfc26dfba80c3be25c47aec2e3a", ["COPYING.LGPLv2.1", "LICENSE.md"]),
}
OS_NAMES = {"Darwin": "darwin", "Linux": "linux", "Windows": "win32"}
ARCH_NAMES = {"x86_64": "x64", "amd64": "x64", "aarch64": "arm64", "arm64": "arm64"}
OS = "win32" if os.getenv("MSYSTEM") else OS_NAMES[platform.system()]
ARCH = ARCH_NAMES[platform.machine().lower()]
TARGET = f"{OS}-{ARCH}"
TOOLS = ["ffmpeg", "ffprobe", "ffplay"]
SUFFIX = ".exe" if OS == "win32" else ""
BUILD = ROOT / "target" / "media-tools"
CACHE = BUILD / "source"
WORK = BUILD / TARGET
PREFIX = WORK / "install"
JOBS = str(min(6, os.cpu_count() or 2))
ENV = dict(os.environ, PKG_CONFIG_PATH="", PKG_CONFIG_LIBDIR=str(PREFIX / "lib/pkgconfig"), SOURCE_DATE_EPOCH="1764547200")
# Use the three compiled utilities and OS libraries. Disable discovery of host
# multimedia packages that would make the generated binaries nonportable.
FFMPEG = [
    "--disable-autodetect", "--disable-doc", "--disable-debug", "--disable-network",
    "--disable-everything", "--disable-shared", "--enable-static", "--disable-gpl",
    "--disable-nonfree", "--enable-libopus", "--enable-libvpx", "--enable-sdl2",
    "--enable-ffmpeg", "--enable-ffprobe", "--enable-ffplay",
    "--enable-protocol=file,pipe,fd", "--enable-demuxer=matroska,rawvideo,pcm_s16le",
    "--enable-muxer=webm,rawvideo,pcm_s16le", "--enable-parser=vp8,vp9,opus,vorbis",
    "--enable-decoder=rawvideo,vp8,vp9,opus,vorbis,pcm_s16le",
    "--enable-encoder=libvpx_vp9,libvpx_vp8,libopus,rawvideo,pcm_s16le",
    "--enable-bsf=vp9_superframe",
    "--enable-filter=scale,format,fps,aresample,aformat,anull,null,apad,trim,atrim,setpts,asetpts",
    "--pkg-config-flags=--static", f"--extra-cflags=-I{PREFIX}/include",
    f"--extra-ldflags=-L{PREFIX}/lib" + (" -static -static-libgcc" if OS == "win32" else ""),
]
if OS == "win32":
    # Opus uses MinGW fortified memory routines provided by GCC libssp.
    FFMPEG.append("--extra-libs=-lssp")

def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()

def run(cmd, cwd=None, **kwargs):
    return subprocess.run(cmd, cwd=cwd, env=kwargs.pop("env", ENV), check=True, **kwargs)

def archive_source(name):
    url, filename, expected, _ = SOURCES[name]
    CACHE.mkdir(parents=True, exist_ok=True)
    archive = CACHE / filename
    if not archive.exists():
        with tempfile.NamedTemporaryFile(dir=CACHE, delete=False) as f:
            tmp = Path(f.name)
        try:
            run(["curl", "--fail", "--location", "--retry", "3", url, "--output", tmp])
            if digest(tmp) != expected:
                raise ValueError(f"Checksum mismatch for {name}")
            tmp.replace(archive)
        finally:
            tmp.unlink(missing_ok=True)
    if digest(archive) != expected:
        raise ValueError(f"Checksum mismatch for {archive}")
    src = WORK / name
    if not src.is_dir():
        # The complete archive is pinned, including symlinks and all filenames.
        run(["tar", "-xf", archive, "-C", WORK])
    return src

def component(name, args):
    src = archive_source(name)
    stamp = WORK / f"{name}.installed"
    signature = hashlib.sha256(repr((SOURCES[name][2], OS, ARCH, args)).encode()).hexdigest()
    if stamp.exists() and stamp.read_text() == signature:
        return
    with (WORK / f"{name}.log").open("w") as log:
        opts = dict(cwd=src, stdout=log, stderr=subprocess.STDOUT)
        run(["sh", "./configure", f"--prefix={PREFIX}", *args], **opts)
        run(["make", "-j", JOBS], **opts)
        run(["make", "install"], **opts)
    stamp.write_text(signature)

def verify(path):
    bins = [path / (tool + SUFFIX) for tool in TOOLS]
    for binary in bins:
        run([binary, "-version"], stdout=subprocess.DEVNULL)
        if OS == "darwin":
            lines = run(["otool", "-L", binary], capture_output=True, text=True).stdout.splitlines()[1:]
            for line in lines:
                dep = line.strip().split(" (",1)[0]
                if not dep.startswith(("/usr/lib/", "/System/Library/")):
                    raise RuntimeError(f"{binary.name} requires an external library: {dep}")
        elif OS == "linux":
            linked = run(["ldd", binary], capture_output=True, text=True).stdout
            if "not found" in linked:
                raise RuntimeError(f"{binary.name} has missing runtime libraries: {linked}")
            for dep in re.findall(r"^\s*(\S+) =>", linked, re.MULTILINE):
                if not re.fullmatch(r"lib(c|m|dl|pthread|rt|gcc_s|stdc\+\+)\.so(\.[0-9]+)*", dep):
                    raise RuntimeError(f"{binary.name} requires an external library: {dep}")
        else:
            imports = run(["objdump", "-p", binary], capture_output=True, text=True).stdout
            for dll in re.findall(r"DLL Name: (\S+)", imports):
                # Confirm external imports can be satisfied by Windows, including
                # API-set forwards, without relying on the build shell's PATH.
                if not dll.lower().startswith(("api-ms-win-", "ext-ms-win-")):
                    system_root = os.environ.get("SYSTEMROOT") or os.environ["SystemRoot"]
                    if os.name == "posix":
                        system_root = run(["cygpath", "-u", system_root], capture_output=True, text=True).stdout.strip()
                    system = Path(system_root) / "System32"
                    if not (system / dll).is_file():
                        raise RuntimeError(f"{binary.name} requires an external DLL: {dll}")
    with tempfile.TemporaryDirectory() as directory:
        file = Path(directory) / "probe.webm"
        run([bins[0], "-v", "error", "-f", "rawvideo", "-pixel_format", "rgba", "-video_size", "8x8", "-framerate", "10", "-i", "pipe:0", "-an", "-c:v", "libvpx-vp9", "-f", "webm", file], input=bytes([220, 35, 75, 255]) * 128)
        result = run([bins[1], "-v", "error", "-show_entries", "stream=codec_name", "-of", "csv=p=0", file], capture_output=True, text=True)
        if result.stdout.strip() != "vp9":
            raise RuntimeError("Expected a VP9 video track")
        frame = run([bins[0], "-v", "error", "-i", file, "-frames:v", "1", "-vf", "scale=8:8", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"], capture_output=True)
        if len(frame.stdout) != 256:
            raise RuntimeError("The staged decoder could not return a complete frame")

        mixed = Path(directory) / "mixed.webm"
        run([bins[0], "-v", "error", "-i", file, "-f", "s16le", "-ar", "48000",
             "-ch_layout", "stereo", "-i", "pipe:0", "-map", "0:v:0", "-map", "1:a:0",
             "-c:v", "copy", "-c:a", "libopus", "-af", "apad", "-shortest", "-f", "webm", mixed],
            input=bytes(4800 * 4))
        streams = run([bins[1], "-v", "error", "-show_entries", "stream=codec_name",
                       "-of", "csv=p=0", mixed], capture_output=True, text=True).stdout.splitlines()
        if streams != ["vp9", "opus"]:
            raise RuntimeError("The staged encoder could not mux the recording with remote sound")
        played = run([bins[2], "-v", "error", "-nostats", "-nodisp", "-autoexit", "-vn",
                      "-f", "matroska", "-i", mixed], env=dict(ENV, SDL_AUDIODRIVER="dummy"),
                     capture_output=True, text=True, timeout=15)
        if played.stderr.strip():
            raise RuntimeError(f"The staged audio player failed: {played.stderr}")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--resources", type=Path, default=ROOT / "resources", help="Application resources directory, e.g. MyApp.app/Contents/Resources")
    parser.add_argument("--check", action="store_true", help="Verify the installed layout without building")
    args = parser.parse_args()
    dest = args.resources.resolve() / "media" / TARGET
    if args.check:
        verify(dest)
        print(f"Verified {dest}")
        return
    WORK.mkdir(parents=True, exist_ok=True)
    PREFIX.mkdir(parents=True, exist_ok=True)
    independent = {
        "libvpx-1.15.2": ["--disable-examples", "--disable-tools", "--disable-docs", "--disable-unit-tests", "--enable-pic", "--disable-shared"],
        "opus-1.6.1": ["--disable-shared", "--enable-static", "--disable-extra-programs", "--disable-doc", "--disable-dred", "--disable-osce"],
        "SDL2-2.32.10": ["--disable-shared", "--enable-static", "--disable-tests", "--disable-video", "--disable-render", "--disable-haptic", "--disable-joystick", "--disable-sensor"],
    }
    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        jobs = {pool.submit(component, key, opts): key for key, opts in independent.items()}
        for job in concurrent.futures.as_completed(jobs):
            job.result()
    component("ffmpeg-8.0.4", FFMPEG)
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        stage = Path(tmp)
        for tool in TOOLS:
            shutil.copy2(PREFIX / "bin" / (tool + SUFFIX), stage)
        licenses = stage / "licenses"
        licenses.mkdir()
        for name, (_, _, _, files) in SOURCES.items():
            for file in files:
                shutil.copy2(WORK / name / file, licenses / f"{name}-{file}")
        (licenses / "sources.json").write_text(json.dumps(SOURCES, indent=2) + "\n")
        shutil.copy2(__file__, licenses / "prepare-recording-tools.py")
        verify(stage)
        dest.mkdir(parents=True, exist_ok=True)
        for item in stage.iterdir():
            if item.is_dir():
                shutil.copytree(item, dest / item.name, dirs_exist_ok=True)
            else:
                item.replace(dest / item.name)
    # Supply original source archives and build instructions alongside release artifacts.
    with tarfile.open(WORK / "recording-tools-source.tar", "w") as tar:
        for (_, filename, _, _) in SOURCES.values():
            tar.add(CACHE / filename, arcname=filename)
        tar.add(__file__, arcname="prepare-recording-tools.py")
    print(f"Verified {dest}; sources: {WORK / 'recording-tools-source.tar'}")

if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(f"{error}; configure/build logs are in {WORK}")
