#!/usr/bin/env python3
"""Drive the Electron Netcatty reference build with a real mouse and record drag-to-split behaviour.

The probe launches Electron on a private Xvfb display with a fully isolated profile
(HOME, XDG_DATA_HOME, XDG_CONFIG_HOME, XDG_CACHE_HOME and --user-data-dir all pointing at
throwaway directories under --out), drives it with real xdotool mouse input, captures the
window with xwd, and reads DOM geometry / computed styles over the DevTools protocol while
the drag is still in flight. Nothing here touches the real user profile.

Usage:
  scripts/qis66-electron-drag-probe.py --electron-root ~/.capy/work/qis17/netcatty \
      --out ~/.capy/work/QIS-66/probe --plan scripts/qis66-plans/<name>.json

Plan format (JSON list of steps, executed in order):
  {"op": "click", "at": <point>, "wait": 1.0}
  {"op": "dblclick", "at": <point>, "wait": 1.0}
  {"op": "key", "key": "ctrl+shift+d", "wait": 1.0}
  {"op": "type", "text": "bash", "wait": 1.0}
  {"op": "drag", "from": <point>, "to": <point>, "via": [<point>, ...], "steps": 14,
   "mid": [<step>, ...], "release": true, "wait": 1.0}
  {"op": "shot", "name": "after-drop"}
  {"op": "eval", "expr": "(() => 1 + 1)()", "save": "pane-rects"}

A <point> is either [x, y] in window pixels or a resolver evaluated in the page right
before the step: {"sel": "css", "i": 0, "fx": 0.5, "fy": 0.5} (fraction of the i-th match's
bounding rect). Drag steps run their "mid" steps after the pointer has reached "to" and
before the button is released, so indicator and ghost can be measured mid-gesture.

Outputs under --out: <name>.png screenshots, results.json (every eval and resolved point),
preflight.txt (isolation preflight), electron.log.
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

READY_TIMEOUT = 90.0


def run(cmd, **kwargs):
    return subprocess.run(cmd, check=False, capture_output=True, text=True, **kwargs)


def need(tools):
    missing = [t for t in tools if shutil.which(t) is None]
    if missing:
        sys.exit(f"missing tools: {', '.join(missing)} (apt install xvfb xdotool x11-apps x11-utils imagemagick)")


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
    def __init__(self, electron_root: Path, out: Path, port: int, size=(1400, 900)):
        self.electron_root = electron_root.resolve()
        self.out = out.resolve()
        self.port = port
        self.size = size
        self.results = []
        self.procs = []
        self.display = None
        self.env = None
        self.wid = None
        self.proc = None
        self.iso = self.out / "iso"
        self.profile = self.iso / "electron-user-data"
        self.expr_dir = self.out / "expr"

    def start(self):
        need(["Xvfb", "xdotool", "xwd", "xwininfo", "convert", "identify", "node"])
        self.out.mkdir(parents=True, exist_ok=True)
        start_display(self)
        electron_bin = self.electron_root / "node_modules/electron/dist/electron"
        if not electron_bin.exists() or not (self.electron_root / "dist/index.html").exists():
            sys.exit(f"Electron build missing under {self.electron_root}")
        log = open(self.out / "electron.log", "w")
        self.proc = subprocess.Popen(
            [str(electron_bin), "--no-sandbox", "--disable-gpu",
             f"--user-data-dir={self.profile}", f"--remote-debugging-port={self.port}", "."],
            cwd=self.electron_root, env=self.env, stdout=log, stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        self.procs.append(self.proc)
        self.wid = self.wait_for_window()
        run(["xdotool", "windowmove", self.wid, "0", "0"], env=self.env)
        run(["xdotool", "windowsize", self.wid, str(self.size[0]), str(self.size[1])], env=self.env)
        focus(self)
        time.sleep(2.0)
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
                sys.exit(f"Electron exited early with code {self.proc.returncode}")
            win = self.find_main_window()
            if win and win[1] >= 800 and win[2] >= 520:
                return win[0]
            time.sleep(0.5)
        sys.exit("timed out waiting for the Electron window")

    def close(self):
        for proc in reversed(self.procs):
            kill_group(proc)
        (self.out / "results.json").write_text(json.dumps(self.results, indent=2, ensure_ascii=False) + "\n")

    # ---- page access -----------------------------------------------------
    def cdp(self, expr):
        expr_file = self.expr_dir / f"expr-{len(self.results)}.js"
        expr_file.write_text(expr)
        res = run(["node", str(Path(__file__).with_name("qis66-cdp.mjs")), str(self.port), str(expr_file)],
                  env=self.env, timeout=60)
        if res.returncode != 0:
            raise RuntimeError(f"cdp failed: {res.stderr.strip()}")
        return json.loads(res.stdout or "null")

    def resolve(self, point):
        if isinstance(point, (list, tuple)):
            return [float(point[0]), float(point[1])]
        sel = point["sel"]
        index = point.get("i", 0)
        fx = point.get("fx", 0.5)
        fy = point.get("fy", 0.5)
        near = point.get("near")
        text = point.get("text")
        if text is not None:
            pre = "const els0 = els; els = els.filter((e) => (e.textContent || '').includes(%s));" % json.dumps(text)
        else:
            pre = ""
        pick = (
            "const near = %s; const el = els.slice().sort((a, b) => {"
            " const ra = a.getBoundingClientRect(), rb = b.getBoundingClientRect();"
            " const da = Math.hypot(ra.left + ra.width / 2 - near[0], ra.top + ra.height / 2 - near[1]);"
            " const db = Math.hypot(rb.left + rb.width / 2 - near[0], rb.top + rb.height / 2 - near[1]);"
            " return da - db; })[%d];" % (json.dumps(near), index)
            if near is not None else
            "const el = els[%d];" % index
        )
        expr = (
            "(() => { let els = [...document.querySelectorAll(%s)]; %s %s"
            " if (!el) return null; const r = el.getBoundingClientRect();"
            " return {x: r.left + r.width * %s, y: r.top + r.height * %s, w: r.width, h: r.height,"
            " count: els.length}; })()"
        ) % (json.dumps(sel), pre, pick, repr(fx), repr(fy))
        got = self.cdp(expr)
        if not got:
            raise RuntimeError(f"resolver matched nothing: {point}")
        self.results.append({"op": "resolve", "point": point, "resolved": got})
        return [got["x"], got["y"]]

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

    def shot_root(self, name):
        """Capture the whole screen, including Chromium's separate native drag-ghost window."""
        path = self.out / f"{name}.png"
        xwd = subprocess.run(["xwd", "-root", "-silent"], env=self.env, capture_output=True, check=False)
        if xwd.returncode != 0 or not xwd.stdout:
            raise RuntimeError(f"xwd -root failed: {xwd.stderr.decode(errors='replace')}")
        conv = subprocess.run(["convert", "xwd:-", f"png:{path}"], input=xwd.stdout, capture_output=True, check=False)
        if conv.returncode != 0:
            raise RuntimeError(f"convert failed: {conv.stderr.decode(errors='replace')}")
        dims = run(["identify", "-format", "%wx%h", str(path)]).stdout.strip()
        self.results.append({"op": "shot_root", "name": name, "path": str(path), "size": dims, "t": round(time.time(), 3)})
        print(f"shot_root {name}: {dims}")

    # ---- input -----------------------------------------------------------
    def xdo(self, *args):
        return run(["xdotool", *args], env=self.env)

    def move(self, x, y, absolute=False):
        if absolute:
            self.xdo("mousemove", str(int(round(x))), str(int(round(y))))
        else:
            self.xdo("mousemove", "--window", self.wid, str(int(round(x))), str(int(round(y))))

    def click(self, x, y, wait=1.0, repeat=1):
        self.move(x, y)
        time.sleep(0.15)
        if repeat > 1:
            self.xdo("click", "--repeat", str(repeat), "--delay", "120", "1")
        else:
            self.xdo("click", "1")
        time.sleep(wait)

    def drag(self, frm, path, steps=14, step_sleep=0.06, release=True, wait=1.0):
        x0, y0 = frm
        self.move(x0, y0)
        time.sleep(0.25)
        self.xdo("mousedown", "1")
        time.sleep(0.2)
        cur = (x0, y0)
        for leg in path:
            target = tuple(leg["to"])
            n = leg.get("steps", steps)
            for i in range(1, n + 1):
                nx = cur[0] + (target[0] - cur[0]) * i / n
                ny = cur[1] + (target[1] - cur[1]) * i / n
                self.move(nx, ny, absolute=leg.get("absolute", False))
                time.sleep(step_sleep)
            cur = target
            time.sleep(leg.get("settle", 0.5))
            for step in leg.get("mid", []):
                self.exec_step(step, in_drag=True)
        if release:
            self.xdo("mouseup", "1")
            time.sleep(wait)

    def exec_step(self, step, in_drag=False):
        op = step["op"]
        if op in ("click", "dblclick"):
            x, y = self.resolve(step["at"])
            self.click(x, y, wait=step.get("wait", 1.0), repeat=2 if op == "dblclick" else 1)
        elif op == "rightclick":
            x, y = self.resolve(step["at"])
            self.move(x, y)
            time.sleep(0.15)
            self.xdo("click", "3")
            time.sleep(step.get("wait", 1.0))
        elif op == "move":
            x, y = self.resolve(step["at"])
            self.move(x, y)
            time.sleep(step.get("wait", 1.0))
        elif op == "key":
            self.xdo("key", "--clearmodifiers", step["key"])
            time.sleep(step.get("wait", 1.0))
        elif op == "type":
            self.xdo("type", "--delay", "60", step["text"])
            time.sleep(step.get("wait", 1.0))
        elif op == "drag":
            frm = self.resolve(step["from"])
            legs = step.get("path") or [{"to": step["to"], "mid": step.get("mid", [])}]
            path = []
            for leg in legs:
                entry = dict(leg)
                entry["to"] = self.resolve(leg["to"])
                path.append(entry)
            self.drag(frm, path, steps=step.get("steps", 14), step_sleep=step.get("step_sleep", 0.06),
                      release=step.get("release", True), wait=step.get("wait", 1.0))
        elif op == "shot":
            self.shot(step["name"])
        elif op == "shot_root":
            self.shot_root(step["name"])
        elif op == "eval":
            expr = step["expr"] if "expr" in step else Path(step["file"]).read_text()
            value = self.cdp(expr)
            entry = {"op": "eval", "save": step.get("save"), "expr": expr if len(expr) < 2000 else expr[:2000], "value": value,
                     "in_drag": in_drag, "t": round(time.time(), 3)}
            self.results.append(entry)
            print(f"eval {step.get('save')}: {json.dumps(value, ensure_ascii=False)[:400]}")
        elif op == "restart":
            if "close_at" in step:
                self.click(*step["close_at"])
                if self.proc.wait(timeout=15) != 0:
                    raise RuntimeError("Electron did not exit cleanly")
            else:
                kill_group(self.proc)
            self.procs.remove(self.proc)
            time.sleep(1.5)
            log = open(self.out / "electron.log", "a")
            electron_bin = self.electron_root / "node_modules/electron/dist/electron"
            self.proc = subprocess.Popen(
                [str(electron_bin), "--no-sandbox", "--disable-gpu",
                 f"--user-data-dir={self.profile}", f"--remote-debugging-port={self.port}", "."],
                cwd=self.electron_root, env=self.env, stdout=log, stderr=subprocess.STDOUT,
                start_new_session=True,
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
        elif op == "sleep":
            time.sleep(step.get("seconds", 1.0))
        elif op == "park":
            self.move(700, 450)
            time.sleep(step.get("wait", 1.0))
        else:
            raise RuntimeError(f"unknown step op: {op}")
        if op not in ("shot", "eval"):
            self.results.append({"op": op, "step": step, "in_drag": in_drag, "t": round(time.time(), 3)})

    def run_plan(self, plan):
        for step in plan:
            self.exec_step(step)
            (self.out / "results.json").write_text(json.dumps(self.results, indent=2, ensure_ascii=False) + "\n")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--electron-root", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--plan", required=True, type=Path)
    p.add_argument("--port", type=int, default=9333)
    p.add_argument("--width", type=int, default=1400)
    p.add_argument("--height", type=int, default=900)
    args = p.parse_args()

    plan = json.loads(args.plan.read_text())
    probe = Probe(args.electron_root, args.out, args.port, size=(args.width, args.height))
    try:
        probe.start()
        probe.run_plan(plan)
    finally:
        probe.close()
    print(f"results: {probe.out / 'results.json'}")


if __name__ == "__main__":
    main()
