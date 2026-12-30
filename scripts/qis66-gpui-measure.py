#!/usr/bin/env python3
"""Measure the drag-to-split indicator and divider pixels in a GPUI screenshot.

The GPUI app exposes no DOM, so geometry is read from pixels: `convert` decodes the PNG to
raw RGB and this script scans it. Use it on evidence screenshots from
scripts/qis66-gpui-drag-probe.py and compare with the Electron numbers in
research/QIS-66-DRAG-SPLIT-RULES.md.

Usage:
  scripts/qis66-gpui-measure.py <shot.png> [<shot.png> ...] [--json <out.json>]
"""

import json
import subprocess
import sys
from pathlib import Path


def load_rgb(path: Path):
    probe = subprocess.run(
        ["identify", "-format", "%w %h", str(path)], check=True, capture_output=True, text=True
    ).stdout.split()
    width, height = int(probe[0]), int(probe[1])
    raw = subprocess.run(
        ["convert", str(path), "-depth", "8", "rgb:-"], check=True, capture_output=True
    ).stdout
    return width, height, raw


def measure(path: Path, top: int = 36):
    """Measure one screenshot. Rows above `top` are the tab bar and are ignored."""
    width, height, raw = load_rgb(path)
    green = []  # (r, g, b, x, y) for every indicator-coloured pixel below the tab bar
    divider_columns = {}
    for y in range(top, height):
        row = y * width * 3
        for x in range(width):
            i = row + x * 3
            r, g, b = raw[i], raw[i + 1], raw[i + 2]
            if g > 190 and r < 185 and b < 215 and g - r > 20:
                green.append((r, g, b, x, y))
            elif 215 <= r <= 235 and 225 <= g <= 240 and 235 <= b <= 248 and b - r >= 8:
                # Idle divider line (Electron srgb(229,234,241)).
                divider_columns[x] = divider_columns.get(x, 0) + 1

    out = {"file": str(path), "size": [width, height]}
    if green:
        counts = {}
        for r, g, b, _, _ in green:
            counts[(r, g, b)] = counts.get((r, g, b), 0) + 1
        dominant = max(counts, key=counts.get)
        is_border = dominant[1] - dominant[0] > 120

        def box(pixels):
            xs = [p[3] for p in pixels]
            ys = [p[4] for p in pixels]
            return [min(xs), min(ys), max(xs) + 1, max(ys) + 1]

        same = [p for p in green if all(abs(p[i] - dominant[i]) <= 3 for i in range(3))]
        key = "indicator_border" if is_border else "indicator_fill"
        out[key] = {
            "rect": box(same),
            "size": [box(same)[2] - box(same)[0], box(same)[3] - box(same)[1]],
            "pixels": len(same),
            "color": list(dominant),
        }
        out["indicator_all_green_rect"] = box(green)
    if divider_columns:
        tall = {x: n for x, n in divider_columns.items() if n > (height - top) * 0.3}
        if tall:
            out["vertical_divider_columns"] = {str(x): n for x, n in sorted(tall.items())}
    return out


def main(argv):
    args = [a for a in argv if not a.startswith("--")]
    out_json = None
    if "--json" in argv:
        out_json = Path(argv[argv.index("--json") + 1])
        args = [a for a in args if a != str(out_json)]
    results = [measure(Path(p)) for p in args]
    for r in results:
        print(Path(r["file"]).name, json.dumps({k: v for k, v in r.items() if k != "file"}, ensure_ascii=False))
    if out_json:
        out_json.write_text(json.dumps(results, indent=1, ensure_ascii=False))


if __name__ == "__main__":
    main(sys.argv[1:])
