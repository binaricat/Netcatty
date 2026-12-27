import json
import os
from pathlib import Path
import subprocess
import time


def start_display(probe):
    iso = probe.out / "iso"
    if iso.exists() or iso.is_symlink():
        raise RuntimeError("Use a fresh output directory for each probe")
    paths = {
        "HOME": iso / "home",
        "XDG_DATA_HOME": iso / "xdg-data",
        "XDG_CONFIG_HOME": iso / "xdg-config",
        "XDG_CACHE_HOME": iso / "xdg-cache",
        "XDG_STATE_HOME": iso / "xdg-state",
        "XDG_RUNTIME_DIR": iso / "xdg-runtime",
        "TMPDIR": iso / "tmp",
    }
    profile = getattr(probe, "profile", paths["XDG_DATA_HOME"] / "netcatty-gpui")
    if any(not p.is_absolute() or not p.resolve().is_relative_to(iso) for p in [profile, *paths.values()]):
        raise RuntimeError("Profile escaped the isolated probe directory")
    for path in paths.values():
        path.mkdir(mode=0o700, parents=True)
    if hasattr(probe, "profile"):
        profile.mkdir()
        probe.expr_dir.mkdir(exist_ok=True)
    env = {k: os.environ[k] for k in ("PATH", "LANG", "LC_ALL", "TZ") if k in os.environ}
    env["SHELL"] = "/usr/bin/bash"
    env.update({k: str(v) for k, v in paths.items()})
    with (probe.out / "preflight.txt").open("w") as report:
        for k in paths:
            print(f"{k}={env[k]}", file=report)
        print(f"profile={profile}\npreflight: PASS", file=report)
    xvfb = subprocess.Popen(
        ["Xvfb", "-displayfd", "1", "-screen", "0", "1600x1000x24", "-nolisten", "tcp"],
        env=env, stdout=subprocess.PIPE, start_new_session=True,
    )
    probe.procs.append(xvfb)
    display = int(xvfb.stdout.readline())
    env["DISPLAY"] = f":{display}"
    probe.env = env
    probe.display = env["DISPLAY"]
    probe.xdo("getdisplaygeometry").check_returncode()


def verify_profile(probe):
    profile = getattr(probe, "profile", Path(probe.env["XDG_DATA_HOME"]) / "netcatty-gpui")
    ok = profile.is_dir() and any(profile.iterdir()) and profile.resolve().is_relative_to(probe.iso)
    if hasattr(probe, "profile"):
        ok = ok and f"--user-data-dir={profile}" in probe.proc.args
    report = {"profile": str(profile), "ok": ok}
    (probe.out / "isolation-verify.json").write_text(json.dumps(report, indent=2) + "\n")
    if not ok:
        raise RuntimeError("Missing isolated profile")


def focus(probe, blur=False):
    wid = probe.wid
    if blur:
        if not getattr(probe, "blur_wid", None):
            clock = subprocess.Popen(
                ["xclock", "-digital", "-norender", "-geometry", "120x60+1450+120"],
                env=probe.env, start_new_session=True,
            )
            probe.procs.append(clock)
            for _ in range(40):
                ids = probe.xdo("search", "--onlyvisible", "--name", "xclock").stdout.split()
                if ids:
                    probe.blur_wid = ids[0]
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("xclock did not appear")
        wid = probe.blur_wid
    probe.xdo("windowfocus", "--sync", wid).check_returncode()
    if probe.xdo("getwindowfocus", "-f").stdout.strip() != wid:
        raise RuntimeError("X11 focus did not change")
