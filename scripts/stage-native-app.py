#!/usr/bin/env python3
"""Stage an already built Netcatty executable and its verified helper resources."""
import argparse
import hashlib
import mmap
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
MAC = sys.platform == "darwin"
WINDOWS = os.name == "nt" or bool(os.getenv("MSYSTEM"))
OS = "darwin" if MAC else "win32" if WINDOWS else "linux"
ARCH = {"arm64": "arm64", "aarch64": "arm64", "amd64": "x64", "x86_64": "x64"}[platform.machine().lower()]
SUFFIX = ".exe" if WINDOWS else ""
EXE = "netcatty-gpui" + SUFFIX
JETBRAINS_OFL_SHA256 = "30f0c136e3c88e422d0791acd97238870f9054a9729bc34cf2ff0d4ed8cac4ad"


def sign_local_preview(app: Path):
    """Use a local development identity only, never the distribution certificate."""
    identities = subprocess.check_output(
        ["/usr/bin/security", "find-identity", "-v", "-p", "codesigning"], text=True
    )
    matches = re.findall(r'(?m)^\s*\d+\) ([0-9a-fA-F]{40}) "Apple Development:', identities)
    if len(matches) != 1:
        raise SystemExit("Expected exactly one valid Apple Development identity in the local keychain.")
    subprocess.run(["/usr/bin/codesign", "--force", "--sign", matches[0], "--timestamp=none", app], check=True)
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", app], check=True)


def mac_archs(path: Path) -> set[str]:
    return set(subprocess.check_output(["/usr/bin/lipo", "-archs", path], text=True).split())


def match_helper_archs(source: Path, staged: Path, required: set[str]):
    available = mac_archs(source)
    if not required or not required.issubset(available):
        raise SystemExit(f"Missing macOS architecture in {source}: expected {sorted(required)}")
    # Preserve a universal app and the source used by other builds. Thin only
    # the staged helper; its path is also used by existing roaming sessions.
    if len(required) == 1 and available != required:
        subprocess.run(["/usr/bin/lipo", source, "-thin", next(iter(required)),
                        "-output", staged], check=True)


def stage_mac_tls(stage: Path, required: set[str]):
    # RDP's legacy compatibility path uses dlopen, so otool on the main
    # executable alone cannot detect a missing runtime.
    prefix = Path(subprocess.check_output(["brew", "--prefix"], text=True).strip())
    frameworks = stage / "Contents/Frameworks"
    frameworks.mkdir(parents=True, exist_ok=True)
    for major in (3, 4):
        root = prefix / "opt" / f"openssl@{major}"
        if (root / "lib" / f"libssl.{major}.dylib").is_file():
            break
    else:
        raise SystemExit("Building a macOS bundle requires Homebrew openssl@3 or openssl@4")
    notice = stage / "Contents/Resources/licenses/OpenSSL"
    notice.mkdir(parents=True)
    shutil.copyfile(root / "LICENSE.txt", notice / "LICENSE.txt")
    for name in ("libcrypto", "libssl"):
        source = root / "lib" / f"{name}.{major}.dylib"
        dest = frameworks / f"{name}.dylib"
        shutil.copyfile(source, dest)
        match_helper_archs(source, dest, required)
        args = ["install_name_tool", "-id", f"@loader_path/{dest.name}"]
        if name == "libssl":
            linked = subprocess.check_output(["otool", "-L", dest], text=True)
            crypto, = re.findall(r"(?m)^\s+(.*/libcrypto\.[34]\.dylib) \(", linked)
            args += ["-change", crypto, "@loader_path/libcrypto.dylib"]
        subprocess.run([*args, dest], check=True)
        subprocess.run(["codesign", "--force", "--sign", "-", dest], check=True)
        linked = subprocess.check_output(["otool", "-L", dest], text=True)
        for line in linked.splitlines():
            if line.startswith("\t") and not line.strip().startswith(("@loader_path/", "/usr/lib/", "/System/Library/")):
                raise SystemExit(f"Unexpected OpenSSL dependency: {line.strip()}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target" / "release" / EXE)
    parser.add_argument("--output", type=Path, required=True, help="New output directory (.app on macOS)")
    parser.add_argument("--sign-local", action="store_true",
                        help="Sign a local macOS preview with the Apple Development identity")
    parser.add_argument("--keep-symbols", action="store_true",
                        help="Keep debugging symbols in the locally signed preview")
    args = parser.parse_args()
    if args.sign_local and (not MAC or os.getenv("CI") or os.getenv("GITHUB_ACTIONS")):
        parser.error("--sign-local is only supported for local macOS previews")
    output = args.output.resolve()
    if output.exists() or (MAC and output.suffix != ".app"):
        parser.error("Choose a new output directory (ending in .app on macOS)")
    binary = args.binary.resolve(strict=True)
    with binary.open("rb") as program, mmap.mmap(program.fileno(), 0, access=mmap.ACCESS_READ) as data:
        # An optimized comparison may split the argument across instructions.
        # Keep the preflight guard against launching a pre-verification GUI.
        if data.find(b"embedded interface assets") < 0 and data.find(b"--check-bundled-assets") < 0:
            parser.error("Rebuild Netcatty with bundled-resource verification before packaging")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as directory:
        stage = Path(directory) / output.name
        base = stage / "Contents" / "MacOS" if MAC else stage
        # Squirrel.Mac names a replacement from CFBundleExecutable when the
        # installed Electron bundle has its default name. Preserve Netcatty.app
        # and its original ShipIt path; the Cargo binary name remains unchanged.
        staged_exe = "Netcatty" if MAC else EXE
        resources = stage / "Contents" / "Resources" if MAC else stage / "resources"
        base.mkdir(parents=True)
        shutil.copy2(binary, base / staged_exe)
        if args.sign_local and not args.keep_symbols:
            # Only the disposable, locally re-signed copy. Leave the original
            # binary available for debugging and crash symbolication.
            subprocess.run(["/usr/bin/strip", base / staged_exe], check=True)
            subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", base / staged_exe], check=True)
        notice = resources / "licenses" / "JetBrainsMono" / "OFL.txt"
        notice.parent.mkdir(parents=True)
        shutil.copyfile(ROOT / "app/assets/fonts/JetBrainsMono-OFL.txt", notice)
        if hashlib.sha256(notice.read_bytes()).hexdigest() != JETBRAINS_OFL_SHA256:
            parser.error("Expected the complete JetBrains Mono 2.304 OFL.txt")
        target = f"{OS}-{ARCH}"
        roaming_target = "darwin-universal" if MAC else "win32-x64" if WINDOWS else target
        required = mac_archs(base / staged_exe) if MAC else set()
        for family, executable in (("mosh", "mosh-client"), ("et", "et")):
            src = ROOT / "resources" / family / roaming_target
            if not (src / (executable + SUFFIX)).is_file():
                parser.error(f"Missing {family} resources. Run node scripts/prepare-roaming-clients.cjs")
            dest = resources / family / roaming_target
            shutil.copytree(src, dest)
            if MAC:
                match_helper_archs(src / executable, dest / executable, required)
        shutil.copytree(ROOT / "resources" / "media" / target, resources / "media" / target)
        subprocess.run([sys.executable, ROOT / "scripts" / "prepare-recording-tools.py",
                        "--resources", resources, "--check"], check=True)
        if WINDOWS:
            (resources / "netcatty-package").touch()
        if MAC:
            stage_mac_tls(stage, required)
            shutil.copy2(ROOT / "app" / "assets" / "brand" / "Netcatty.icns", resources / "Netcatty.icns")
            package = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]
            version = package["version"]
            short, _, rc = version.partition("-rc.")
            with (stage / "Contents" / "Info.plist").open("wb") as info:
                plistlib.dump({"CFBundleName": "Netcatty", "CFBundleExecutable": staged_exe,
                               "NetcattyNativeRuntime": "gpui",
                               "CFBundleIdentifier": "com.netcatty.app", "CFBundlePackageType": "APPL",
                               "CFBundleURLTypes": [
                                   {"CFBundleURLName": name, "CFBundleTypeRole": "Viewer",
                                    "CFBundleURLSchemes": [scheme]}
                                   for name, scheme in (("SSH URL", "ssh"), ("Telnet URL", "telnet"),
                                                        ("JumpServer URL", "jms"))
                               ],
                               "CFBundleIconFile": "Netcatty.icns", "NetcattyVersion": version,
                               "CFBundleVersion": f"{short}fc{rc}" if rc else short,
                               "CFBundleShortVersionString": short,
                               # Let macOS reclaim large transient allocations immediately.
                               "LSEnvironment": {"MallocLargeCache": "0"},
                               "NSHighResolutionCapable": True}, info)
        # Guard against accidentally linking Homebrew or local build libraries.
        if MAC:
            for program in [base / staged_exe, resources / "et" / roaming_target / "et",
                            resources / "mosh" / roaming_target / "mosh-client",
                            *(resources / "media" / target / name for name in ("ffmpeg", "ffprobe", "ffplay"))]:
                linked = subprocess.check_output(["/usr/bin/otool", "-L", program], text=True)
                for line in linked.splitlines():
                    if line.startswith("\t") and not line.strip().startswith(("/usr/lib/", "/System/Library/")):
                        parser.error(f"{program.name} needs a non-system library: {line.strip()}")
        # Do not let build tools in PATH hide missing packaged resources.
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("DYLD_", "LD_"))}
        env["PATH"] = ""
        result = subprocess.run([str(base / staged_exe), "--check-bundled-assets"], cwd=directory, env=env,
                                timeout=45, check=True, stdout=subprocess.PIPE)
        if not re.fullmatch(rb"Verified [1-9][0-9]* embedded interface assets", result.stdout.strip()):
            parser.error("The staged executable did not confirm bundled-resource verification")
        print(result.stdout.strip().decode("ascii"))
        if args.sign_local:
            sign_local_preview(stage)
        stage.rename(output)
    print(output)


if __name__ == "__main__":
    main()
