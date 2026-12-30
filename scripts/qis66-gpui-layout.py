#!/usr/bin/env python3
"""Read the split layout of a GPUI workspace from a screenshot.

The GPUI app exposes no DOM, so the pane layout is read from pixels: the divider lines are
the only long single-colour runs that are not the pane background, and every pane boundary
sits on one. The script also reports the magnified-pane stroke rect, its margin samples
and the magnification hint box so the zoom state can be compared with the
Electron numbers in research/QIS-66-DRAG-SPLIT-RULES.md.

Usage:
  scripts/qis66-gpui-layout.py <shot.png> [<shot.png> ...] [--json <out.json>]
"""

import json
import subprocess
import sys
from pathlib import Path

TOP = 36          # first workspace row (the tab bar is above it)
PANE_BG = (241, 244, 248)


def load_rgb(path: Path):
    probe = subprocess.run(
        ["identify", "-format", "%w %h", str(path)], check=True, capture_output=True, text=True
    ).stdout.split()
    width, height = int(probe[0]), int(probe[1])
    raw = subprocess.run(
        ["convert", str(path), "-depth", "8", "rgb:-"], check=True, capture_output=True
    ).stdout
    return width, height, raw


def px(raw, width, x, y):
    i = (y * width + x) * 3
    return (raw[i], raw[i + 1], raw[i + 2])


def long_runs(raw, width, top, bottom, axis, min_len):
    """Longest single-colour runs along `axis` that are not the pane background."""
    found = {}
    if axis == "column":
        for x in range(width):
            start, prev = top, None
            for y in range(top, bottom + 1):
                c = px(raw, width, x, y) if y < bottom else None
                if c != prev:
                    if prev is not None and prev != PANE_BG and y - start >= min_len:
                        found.setdefault(x, []).append([start, y - 1, list(prev)])
                    prev, start = c, y
    else:
        for y in range(top, bottom):
            start, prev = 0, None
            for x in range(width + 1):
                c = px(raw, width, x, y) if x < width else None
                if c != prev:
                    if prev is not None and prev != PANE_BG and x - start >= min_len:
                        found.setdefault(y, []).append([start, x - 1, list(prev)])
                    prev, start = c, x
    return found


def hint_box(raw, width, height):
    """Bounding box of the magnification hint (bottom-right corner of the workspace).

    The hint's fill is the pane background, so only its 1px border, its text and its `shadow-sm`
    halo differ from the background, and the halo right outside the bottom border can be darker
    than the border itself. The border is therefore located by colour, not by darkness alone:
    the darkest grey pixel of the row through the middle of the hint just before the right
    edge is the right border, the nearest pixel of that same colour to its left is the
    left border, and the rows of that colour in a text-free column just inside the right border
    are the top and bottom borders.
    """
    def near(a, b):
        return all(abs(a[i] - b[i]) <= 1 for i in range(3))

    def grey(c):
        return c != PANE_BG and abs(c[0] - c[2]) < 40

    mid = height - 28
    right = None
    # The hint sits 16px from the right edge and its `px-2` padding keeps text 8px away from
    # the right border, so the 7px before the workspace edge hold only halo, border and fill.
    for x in range(width - 14, width - 21, -1):
        c = px(raw, width, x, mid)
        if grey(c) and (right is None or sum(c) < sum(px(raw, width, right, mid))):
            right = x
    if right is None:
        return None
    border = px(raw, width, right, mid)
    left = next((x for x in range(right - 1, width - 320, -1) if near(px(raw, width, x, mid), border)), None)
    if left is None:
        return None
    column = right - 4
    rows = [y for y in range(height - 90, height - 13) if near(px(raw, width, column, y), border)]
    if len(rows) < 2:
        return None
    return [left, min(rows), right + 1, max(rows) + 1]


def magnified_frame(raw, width, height):
    """Stroke rect and margin samples of a magnified pane, or None when nothing is magnified.

    Electron floats the pane 12px inside the workspace with a 1px `hsl(var(--primary))` stroke
    (measured srgb(9,105,218) at x=12 / x=1387 / y=48 / y=887) and a flat margin.
    """
    stroke = (9, 105, 218)
    left = next((x for x in range(0, 40) if px(raw, width, x, 400) == stroke), None)
    right = next((x for x in range(width - 1, width - 40, -1) if px(raw, width, x, 400) == stroke), None)
    top = next((y for y in range(TOP, TOP + 40) if px(raw, width, 700, y) == stroke), None)
    bottom = next((y for y in range(height - 1, height - 40, -1) if px(raw, width, 700, y) == stroke), None)
    if None in (left, right, top, bottom):
        return None
    return {
        "rect": [left, top, right + 1 - left, bottom + 1 - top],
        "stroke_samples": {
            "left": list(px(raw, width, left, 400)),
            "right": list(px(raw, width, right, 400)),
            "top": list(px(raw, width, 700, top)),
            "bottom": list(px(raw, width, 700, bottom)),
        },
        "margin_samples": {
            "left": list(px(raw, width, 5, 400)),
            "right": list(px(raw, width, width - 6, 400)),
            "top": list(px(raw, width, 350, TOP + 6)),
            "bottom": list(px(raw, width, 350, height - 7)),
        },
    }


def measure(path: Path):
    width, height, raw = load_rgb(path)
    span = height - TOP
    out = {"file": str(path), "size": [width, height]}
    cols = long_runs(raw, width, TOP, height, "column", int(span * 0.3))
    rows = long_runs(raw, width, TOP, height, "row", int(width * 0.3))
    out["vertical_dividers"] = [
        {"x": x, "runs": runs, "boundary": x + 1} for x, runs in sorted(cols.items())
    ]
    out["horizontal_dividers"] = [
        {"y": y, "runs": runs, "boundary": y + 1} for y, runs in sorted(rows.items())
    ]
    out["boundaries"] = {
        "x": sorted({d["boundary"] for d in out["vertical_dividers"]}),
        "y": sorted({d["boundary"] for d in out["horizontal_dividers"]}),
    }
    out["magnified"] = magnified_frame(raw, width, height)
    out["hint"] = hint_box(raw, width, height)
    return out


def main(argv):
    args = [a for a in argv if not a.startswith("--")]
    out_json = None
    if "--json" in argv:
        out_json = Path(argv[argv.index("--json") + 1])
        args = [a for a in args if a != str(out_json)]
    results = [measure(Path(p)) for p in args]
    for r in results:
        compact = {k: v for k, v in r.items() if k != "file"}
        print(Path(r["file"]).name, json.dumps(compact, ensure_ascii=False))
    if out_json:
        out_json.write_text(json.dumps(results, indent=1, ensure_ascii=False))


if __name__ == "__main__":
    main(sys.argv[1:])
