"""Exercise the actual Nix-wrapped AppImage on a disposable hosted X11 display."""

import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import time


def command(*args, env, check=True):
    result = subprocess.run(
        args, env=env, check=check, text=True, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, timeout=10,
    )
    return result.stdout


def descendants(root):
    parents = {}
    for child in Path("/proc").iterdir():
        if not child.name.isdigit():
            continue
        try:
            stat = (child / "stat").read_text().rsplit(") ", 1)[1].split()
            parents[int(child.name)] = int(stat[1])
        except (OSError, ValueError, IndexError):
            continue
    result = {root}
    while True:
        extra = {pid for pid, parent in parents.items() if parent in result} - result
        if not extra:
            return result
        result.update(extra)


def actual_app_pids(launcher, expected_exe):
    found = []
    for pid in descendants(launcher):
        try:
            if Path(f"/proc/{pid}/exe").resolve(strict=True) == expected_exe:
                found.append(pid)
        except OSError:
            continue
    return found


def client_windows(env):
    # GPUI's custom chrome need not set WM_CLASS, so enumerate the EWMH
    # client's actual window IDs instead of using a class or title search.
    clients = command("xprop", "-root", "_NET_CLIENT_LIST", env=env, check=False)
    return [str(int(wid, 16)) for wid in re.findall(r"0x[0-9a-f]+", clients, re.I)]


def window_for(pid, env):
    windows = command("xdotool", "search", "--onlyvisible", "--pid", str(pid),
                      env=env, check=False)
    for wid in dict.fromkeys(windows.splitlines() + client_windows(env)):
        if not wid.isdecimal():
            continue
        try:
            owner = command("xdotool", "getwindowpid", wid, env=env).strip()
            title = command("xdotool", "getwindowname", wid, env=env).strip()
            properties = command("xprop", "-id", wid, "WM_CLASS", "_NET_WM_NAME",
                                 "WM_NAME", "_NET_WM_PID", env=env)
            geometry = command("xwininfo", "-id", wid, env=env)
            width = re.search(r"(?m)^\s*Width:\s*(\d+)", geometry)
            height = re.search(r"(?m)^\s*Height:\s*(\d+)", geometry)
            # Netcatty sets the custom title to the active view ("Vaults"
            # for a fresh profile), and may not publish WM_CLASS.
            if (owner == str(pid) and title.casefold() in {"netcatty", "vaults"}
                    and "Map State: IsViewable" in geometry
                    and width and height and int(width[1]) >= 640 and int(height[1]) >= 400):
                return wid, properties, geometry
        except (OSError, subprocess.SubprocessError):
            continue
    return None


def stop(process):
    if process is None:
        return
    try:
        # Created a fresh process group for this synthetic test only.
        os.killpg(process.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        process.wait(timeout=8)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.wait(timeout=5)


def main():
    if len(sys.argv) != 4:
        raise SystemExit("usage: nix-graphical-smoke.py WRAPPER EXPECTED_EXE EVIDENCE")
    wrapper = Path(sys.argv[1]).absolute()
    expected_exe = Path(sys.argv[2]).resolve(strict=True)
    evidence = Path(sys.argv[3]).absolute()
    evidence.mkdir(parents=True, exist_ok=True)
    if not os.environ.get("DISPLAY") or not os.environ.get("XAUTHORITY"):
        raise RuntimeError("xvfb-run did not provide DISPLAY and XAUTHORITY")
    if not os.access(os.environ["XAUTHORITY"], os.R_OK):
        raise RuntimeError("X11 authentication is not readable")
    if not wrapper.is_file() or not expected_exe.is_file():
        raise RuntimeError("Missing wrapper or extracted AppImage executable")

    with tempfile.TemporaryDirectory(prefix="netcatty-nix-smoke-") as temp:
        profile = Path(temp)
        env = dict(os.environ)
        for key, directory in (
            ("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
            ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"),
            ("XDG_RUNTIME_DIR", "runtime"),
        ):
            path = profile / directory
            path.mkdir(mode=0o700)
            env[key] = str(path)
        env.pop("WAYLAND_DISPLAY", None)
        env["XDG_SESSION_TYPE"] = "x11"
        env["RUST_BACKTRACE"] = "1"

        wm = launcher = None
        ok = False
        with (evidence / "openbox.log").open("wb") as wm_log, \
             (evidence / "netcatty.log").open("wb") as app_log:
            try:
                # GPUI is a desktop application, not just an X11 client. Give
                # it an actual EWMH window manager in the isolated Xvfb session.
                wm = subprocess.Popen(["openbox", "--sm-disable"], env=env,
                                      stdout=wm_log, stderr=subprocess.STDOUT,
                                      start_new_session=True)
                for _ in range(30):
                    if wm.poll() is not None:
                        raise RuntimeError("Openbox exited before starting")
                    wm_prop = command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK",
                                      env=env, check=False)
                    if re.search(r"window id # 0x[1-9a-f][0-9a-f]*", wm_prop, re.I):
                        break
                    time.sleep(0.2)
                else:
                    raise RuntimeError("Openbox never registered on the test display")
                launcher = subprocess.Popen([str(wrapper)], env=env, stdout=app_log,
                                            stderr=subprocess.STDOUT, start_new_session=True)
                for _ in range(60):
                    if launcher.poll() is not None:
                        raise RuntimeError("Nix package wrapper exited before showing a window")
                    for pid in actual_app_pids(launcher.pid, expected_exe):
                        found = window_for(pid, env)
                        if found:
                            wid, properties, geometry = found
                            # Capture the actual mapped window, not an arbitrary
                            # desktop title or a process that has not painted.
                            command("xdotool", "windowactivate", "--sync", wid, env=env)
                            time.sleep(2)
                            if pid not in actual_app_pids(launcher.pid, expected_exe):
                                raise RuntimeError("App exited before screenshot")
                            if window_for(pid, env) is None:
                                raise RuntimeError("App window did not remain visible")
                            screenshot = evidence / "netcatty-window.png"
                            command("import", "-window", wid, str(screenshot), env=env)
                            colors = command("identify", "-format", "%k", str(screenshot),
                                             env=env).strip()
                            if int(colors) < 20:
                                raise RuntimeError("App screenshot appears blank")
                            details = f"Exact executable: {expected_exe}\nPID: {pid}\nWindow ID: {wid}\n{properties}\n{geometry}"
                            (evidence / "window.txt").write_text(details)
                            print(details, flush=True)
                            print("Netcatty mapped and rendered on isolated X11 desktop", flush=True)
                            ok = True
                            return
                    time.sleep(1)
                raise RuntimeError("No mapped Netcatty window owned by the exact AppImage process")
            finally:
                if not ok:
                    for name, args in (
                        ("x11-tree.txt", ("xwininfo", "-root", "-tree")),
                        ("x11-root-properties.txt", ("xprop", "-root", "_NET_SUPPORTING_WM_CHECK", "_NET_CLIENT_LIST")),
                    ):
                        try:
                            (evidence / name).write_text(command(*args, env=env, check=False))
                        except (OSError, subprocess.SubprocessError):
                            pass
                    try:
                        metadata = []
                        for wid in client_windows(env):
                            if wid.isdecimal():
                                metadata.append(f"Window {wid}:\n" + command(
                                    "xprop", "-id", wid, "WM_CLASS", "WM_NAME",
                                    "_NET_WM_NAME", "_NET_WM_PID", env=env, check=False))
                        (evidence / "visible-windows.txt").write_text("\n".join(metadata))
                    except (OSError, subprocess.SubprocessError):
                        pass
                    if launcher is not None:
                        process_lines = []
                        for pid in sorted(descendants(launcher.pid)):
                            try:
                                proc = Path(f"/proc/{pid}")
                                process_lines.append(f"{pid}: {(proc / 'comm').read_text().strip()} {os.readlink(proc / 'exe')}")
                            except OSError:
                                continue
                        (evidence / "processes.txt").write_text("\n".join(process_lines) + "\n")
                    try:
                        command("import", "-window", "root", str(evidence / "failure-desktop.png"), env=env)
                    except (OSError, subprocess.SubprocessError):
                        pass
                stop(launcher)
                stop(wm)
                for filename in ("openbox.log", "netcatty.log"):
                    print((evidence / filename).read_text(errors="replace"), flush=True)


if __name__ == "__main__":
    main()
