#!/usr/bin/env python3
"""Drive the GPUI Netcatty window with a real mouse and capture drag-to-split states.

Mirrors scripts/qis66-electron-drag-probe.py for the native app: private Xvfb, isolated
HOME / XDG_* directories, real xdotool mouse input, xwd screenshots. The GPUI app exposes no
DevTools endpoint, so every step uses window-pixel coordinates and every measurement is a
screenshot (compare against evidence/qis66/*.png from the Electron probe).

Usage:
  scripts/qis66-gpui-drag-probe.py --gpui-bin <binary> --out <dir> --plan <plan.json>

Plan steps:
  {"op": "click", "at": [x, y], "wait": 1.0}
  {"op": "dblclick", "at": [x, y], "wait": 1.0}
  {"op": "rightclick", "at": [x, y], "wait": 1.0}
  {"op": "move", "at": [x, y], "wait": 1.0}
  {"op": "key", "key": "alt+m", "wait": 1.0}
  {"op": "type", "text": "bash", "wait": 1.0}
  {"op": "drag", "from": [x, y], "path": [{"to": [x, y], "mid": [<step>, ...]}], "release": true}
  {"op": "drag", "from": [x, y], "path": [{"to": [x, y], "absolute": true}], "release": true}  # screen coords (outside the window)
  {"op": "shot", "name": "after-drop"}
  {"op": "sleep", "seconds": 1.0}
  {"op": "restart", "wait": 5.0}  # quit and relaunch against the same isolated profile
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from qis66_display import focus, start_display, verify_profile

READY_TIMEOUT = 120.0


def run(cmd, **kwargs):
    return subprocess.run(cmd, check=False, capture_output=True, text=True, **kwargs)


def need(tools):
    missing = [t for t in tools if shutil.which(t) is None]
    if missing:
        sys.exit(f"missing tools: {', '.join(missing)}")


def kill_group(proc):
    if proc.poll() is not None:
        return
    try:
        os.killpg(proc.pid, 15)
        proc.wait(timeout=10)
    except (ProcessLookupError, subprocess.TimeoutExpired):
        try:
            os.killpg(proc.pid, 9)
        except ProcessLookupError:
            pass


class Probe:
    def __init__(self, gpui_bin: Path, out: Path, size=(1400, 900)):
        self.gpui_bin = gpui_bin.resolve()
        self.out = out.resolve()
        self.size = size
        self.procs = []
        self.results = []
        self.iso = self.out / "iso"

    def start(self):
        need(["Xvfb", "xdotool", "xwd", "xwininfo", "convert", "identify"])
        self.out.mkdir(parents=True, exist_ok=True)
        start_display(self)
        log = open(self.out / "gpui.log", "w")
        self.proc = subprocess.Popen(
            [str(self.gpui_bin)], env=self.env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
        )
        self.procs.append(self.proc)
        self.wid = self.wait_for_window()
        run(["xdotool", "windowmove", self.wid, "0", "0"], env=self.env)
        run(["xdotool", "windowsize", self.wid, str(self.size[0]), str(self.size[1])], env=self.env)
        focus(self)
        time.sleep(3.0)
        geo = run(["xdotool", "getwindowgeometry", self.wid], env=self.env).stdout
        self.results.append({"op": "window", "wid": self.wid, "geometry": geo.strip()})
        if "Position: 0,0" not in geo:
            sys.exit(f"window is not at 0,0: {geo}")
        verify_profile(self)

    def find_main_window(self):
        out = run(["xdotool", "search", "--onlyvisible", "--pid", str(self.proc.pid)], env=self.env).stdout.split()
        best = None
        for wid in out:
            geo = run(["xdotool", "getwindowgeometry", wid], env=self.env).stdout
            m = re.search(r"Geometry: (\d+)x(\d+)", geo)
            if not m:
                continue
            w, h = int(m.group(1)), int(m.group(2))
            if best is None or w * h > best[1] * best[2]:
                best = (wid, w, h)
        return best

    def wait_for_window(self):
        deadline = time.time() + READY_TIMEOUT
        while time.time() < deadline:
            if self.proc.poll() is not None:
                sys.exit(f"GPUI exited early with code {self.proc.returncode}")
            win = self.find_main_window()
            if win and win[1] >= 800 and win[2] >= 520:
                return win[0]
            time.sleep(0.5)
        sys.exit("timed out waiting for the GPUI window")

    def close(self):
        for proc in reversed(self.procs):
            kill_group(proc)
        (self.out / "results.json").write_text(json.dumps(self.results, indent=2, ensure_ascii=False) + "\n")

    def xdo(self, *args):
        return run(["xdotool", *args], env=self.env)

    def move(self, x, y, absolute=False):
        if absolute:
            self.xdo("mousemove", str(int(round(x))), str(int(round(y))))
        else:
            self.xdo("mousemove", "--window", self.wid, str(int(round(x))), str(int(round(y))))

    def shot(self, name):
        path = self.out / f"{name}.png"
        xwd = subprocess.run(["xwd", "-id", self.wid, "-silent"], env=self.env, capture_output=True, check=False)
        if xwd.returncode != 0 or not xwd.stdout:
            raise RuntimeError(f"xwd failed: {xwd.stderr.decode(errors='replace')}")
        conv = subprocess.run(["convert", "xwd:-", f"png:{path}"], input=xwd.stdout, capture_output=True, check=False)
        if conv.returncode != 0:
            raise RuntimeError(f"convert failed: {conv.stderr.decode(errors='replace')}")
        dims = run(["identify", "-format", "%wx%h", str(path)]).stdout.strip()
        self.results.append({"op": "shot", "name": name, "path": str(path), "size": dims, "t": round(time.time(), 3)})
        print(f"shot {name}: {dims}")

    def record_saved_focus(self, name):
        path = self.iso / "xdg-data/netcatty-gpui/session-restore.json"
        saved = json.loads(path.read_text())
        workspace = saved["workspaces"][saved["activeTabId"]]
        self.results.append({
            "op": "saved_focus", "save": name, "root": workspace["root"],
            "focused": workspace["focusedSessionId"], "mount_order": workspace.get("localMountOrder"),
        })
        return workspace

    def exec_step(self, step, in_drag=False):
        op = step["op"]
        if op in ("click", "dblclick", "rightclick", "move"):
            x, y = step["at"]
            self.move(x, y)
            time.sleep(0.15)
            if op == "click":
                self.xdo("click", "1")
            elif op == "dblclick":
                self.xdo("click", "--repeat", "2", "--delay", "120", "1")
            elif op == "rightclick":
                self.xdo("click", "3")
            time.sleep(step.get("wait", 1.0))
        elif op == "key":
            self.xdo("key", "--clearmodifiers", step["key"])
            time.sleep(step.get("wait", 1.0))
        elif op == "type":
            self.xdo("type", "--delay", "60", step["text"])
            time.sleep(step.get("wait", 1.0))
        elif op == "drag":
            x0, y0 = step["from"]
            self.move(x0, y0)
            time.sleep(0.25)
            self.xdo("mousedown", "1")
            time.sleep(0.2)
            cur = (x0, y0)
            for leg in step.get("path", []):
                tx, ty = leg["to"]
                n = leg.get("steps", step.get("steps", 14))
                for i in range(1, n + 1):
                    self.move(cur[0] + (tx - cur[0]) * i / n, cur[1] + (ty - cur[1]) * i / n,
                              absolute=leg.get("absolute", False))
                    time.sleep(step.get("step_sleep", 0.06))
                cur = (tx, ty)
                time.sleep(leg.get("settle", 0.5))
                for mid in leg.get("mid", []):
                    self.exec_step(mid, in_drag=True)
            if step.get("release", True):
                self.xdo("mouseup", "1")
                time.sleep(step.get("wait", 1.0))
        elif op == "shot":
            self.shot(step["name"])
        elif op == "saved_focus":
            self.record_saved_focus(step["save"])
        elif op == "sleep":
            time.sleep(step.get("seconds", 1.0))
        elif op == "restart":
            # Quit and relaunch against the same isolated profile (restart persistence).
            if "close_at" in step:
                before = self.record_saved_focus("closing")
                self.move(*step["close_at"])
                self.xdo("click", "1").check_returncode()
                if self.proc.wait(timeout=15) != 0:
                    raise RuntimeError("GPUI did not exit cleanly")
                after = self.record_saved_focus("closed")
                if any(before.get(k) != after.get(k) for k in ("root", "focusedSessionId", "localMountOrder")):
                    raise RuntimeError("Closing the window changed the saved layout or focused pane")
            else:
                kill_group(self.proc)
            self.procs.remove(self.proc)
            time.sleep(1.5)
            log = open(self.out / "gpui.log", "a")
            self.proc = subprocess.Popen(
                [str(self.gpui_bin)], env=self.env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
            )
            self.procs.append(self.proc)
            self.wid = self.wait_for_window()
            run(["xdotool", "windowmove", self.wid, "0", "0"], env=self.env)
            run(["xdotool", "windowsize", self.wid, str(self.size[0]), str(self.size[1])], env=self.env)
            focus(self)
            time.sleep(step.get("wait", 5.0))
            verify_profile(self)
        elif op == "release":
            self.xdo("mouseup", "1").check_returncode()
            time.sleep(step.get("wait", 1.0))
        elif op in ("blur", "refocus"):
            focus(self, blur=op == "blur")
            time.sleep(step.get("wait", 0.8))
        else:
            raise RuntimeError(f"unknown step op: {op}")
        self.results.append({"op": op, "step": step, "in_drag": in_drag, "t": round(time.time(), 3)})

    def run_plan(self, plan):
        for step in plan:
            self.exec_step(step)
            (self.out / "results.json").write_text(json.dumps(self.results, indent=2, ensure_ascii=False) + "\n")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--gpui-bin", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--plan", required=True, type=Path)
    p.add_argument("--width", type=int, default=1400)
    p.add_argument("--height", type=int, default=900)
    args = p.parse_args()
    probe = Probe(args.gpui_bin, args.out, size=(args.width, args.height))
    try:
        probe.start()
        probe.run_plan(json.loads(args.plan.read_text()))
    finally:
        probe.close()
    print(f"results: {probe.out / 'results.json'}")


if __name__ == "__main__":
    main()
