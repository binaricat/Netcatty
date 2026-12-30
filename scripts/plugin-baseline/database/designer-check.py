"""Compare original drawer state, button positions and actual ink in 2x captures."""
from argparse import ArgumentParser
from hashlib import sha256
from itertools import groupby, product
import json
from pathlib import Path
import re
from PIL import Image

STAGES = ("design-initial", "design-columns", "design-key")
MARKERS = ("id:INTEGER:1|caption:TEXT:0|memo:TEXT:0", "memo->customers.id")


def widgets(node, kind):
    attrs = node.get("attributes", {})
    if attrs.get("data-plugin-widget") == kind:
        yield json.loads(attrs["data-plugin-widget-props"])
    for child in node.get("children", []):
        yield from widgets(child, kind)


def ink(path, width, theme, button_y, rows):
    """Unfocused column name/type only. Exclude the caret and borders.

    The V1 sheet is 380 or 520 wide, with the first field 37px from its
    left edge. Find each field's actual sides on the plain strip just below
    its upper border. This works with overlay or inset scrollbars.
    """
    with Image.open(path) as raw:
        assert raw.size == (width * 2, 1520), path
        im = raw.convert("RGB")
    x0 = 2 * (width - (380 if width == 760 else 520) + 29)
    counts = []
    for row in range(rows):
        y = round(2 * (button_y + 44 + 94 * row))
        probe = im.crop((x0, y - 24, x0 + 448, y - 23))
        x = x0
        borders = []
        for _, strip in groupby(probe.getdata()):
            size = len(list(strip))
            if size <= 3:
                borders.append((x, x + size))
            x += size
            if len(borders) == 4:
                break
        assert len(borders) == 4, (path, row, borders)
        for i, name in enumerate(("name", "type")):
            start, end = borders[i * 2][1], borders[i * 2 + 1][0]
            assert 40 <= end - start < 220, (path, row, borders)
            pixels = im.crop((start, y - 16, end, y + 16)).getdata()
            count = sum(sum(p) < 480 if theme == "light" else sum(p) > 420 for p in pixels)
            counts.append(dict(row=row + 1, field=name, ink=count, inner_width=(end - start) / 2))
    return counts


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def check(ref, run, locale, width, theme, failures):
    reference = ref / locale / "electron-database"
    fixtures = ref / locale / "database" / theme
    records = {r["name"]: r for r in json.loads((reference / "electron.json").read_text())["records"]}
    log = (run / f"{locale}-{width}-{theme}.log").read_text()
    assert "test result: ok. 1 passed;" in log
    assert "designer released 16 fields" in log
    assert "designer SQLite readback " + " ".join(MARKERS) in log
    actions = json.loads((fixtures.parent / (theme + "-actions.json")).read_text())
    result = json.loads((fixtures / "design-readback.json").read_text())
    assert any(all(m in json.dumps(w) for m in MARKERS) for w in widgets(result, "data-grid"))
    native = [json.loads(s) for s in re.findall(r"designer frame (.+)", log)]
    assert tuple(f["stage"] for f in native) == STAGES
    pairs = []
    for frame in native:
        stage = frame["stage"]
        tree = fixtures / (stage + ".json")
        preview = [w["value"] for w in widgets(json.loads(tree.read_text()), "code-editor") if w.get("readOnly")]
        assert preview == [frame["ddl"]], (stage, preview, frame["ddl"])
        electron = reference / f"{theme}-{width}-{stage}.png"
        meta = records[electron.name]
        assert meta["locale"] == locale and meta["image"] == digest(electron) and meta["fixture"] == digest(tree)
        step = next(i for i, s in enumerate(actions) if s.get("snapshot") == stage)
        click = next(s["event"] for s in actions[step + 1:] if s.get("event", {}).get("type") == "click")
        assert meta["clicked"] == click["nodeId"]
        suffix = "" if locale == "en" else "-zh-CN"
        gpui = run / f"database-{stage}-{width}-{theme}{suffix}.png"
        delta = [max(abs(x-y) for x, y in zip(a, b)) for a, b in zip(frame["buttons"], meta["buttons"])]
        assert len(delta) == 3 and max(delta) < 12, (gpui, delta)
        # Last edited text field has a caret in design-columns. Its value
        # must be visible after focus leaves that row in design-key.
        rows = 3 if stage == "design-key" else 2
        expected = ink(electron, width, theme, meta["buttons"][0][1], rows)
        actual = ink(gpui, width, theme, frame["buttons"][0][1], rows)
        for a, b in zip(expected, actual):
            assert a["ink"] >= 24, (electron, a)
            if b["ink"] < 24:
                failures.append(dict(image=gpui.name, expected=a, observed=b))
        pairs.append(dict(stage=stage, preview=preview[0], control_delta=delta,
                          electron=electron.name, reference_ink=expected,
                          gpui=gpui.name, gpui_hash=digest(gpui), gpui_ink=actual))
    return dict(locale=locale, width=width, theme=theme, sqlite=MARKERS, frames=pairs)


if __name__ == "__main__":
    parser = ArgumentParser()
    parser.add_argument("reference", type=Path)
    parser.add_argument("run", type=Path)
    parser.add_argument("--one", nargs=3, metavar=("LOCALE", "WIDTH", "THEME"))
    args = parser.parse_args()
    failures = []
    cases = ([args.one] if args.one else product(("en", "zh-CN"), (760, 1100), ("light", "dark")))
    report = [check(args.reference, args.run, lang, int(width), theme, failures) for lang, width, theme in cases]
    kind = "-".join(args.one) if args.one else "matrix"
    data = dict(reference=str(args.reference.resolve()), cases=report, failures=failures)
    (args.run / f"designer-{kind}.json").write_text(json.dumps(data, indent=2) + "\n")
    print(f"{len(report)} real SQLite schema checks, {len(report)*len(STAGES)} frame pairs, {len(failures)} missing or clipped field values")
    if failures:
        raise SystemExit(1)
