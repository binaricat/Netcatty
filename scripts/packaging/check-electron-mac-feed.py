"""Replay hash-pinned electron-updater JS from the verified official v1.2.4 app.

No Electron process, network requests, app execution or user data. Dependencies
come from that same hash-verified ASAR, not a mutable npm download.
"""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def run(asar):
    with asar.open("rb") as stream, tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        header = stream.read(16)
        base = 8 + int.from_bytes(header[4:8], "little")
        length = int.from_bytes(header[12:16], "little")
        if not 0 < length <= 32 << 20:
            raise ValueError("Invalid ASAR header")
        index = json.loads(stream.read(length))
        size = asar.stat().st_size
        total = 0

        # Only packed module files, never links or executable unpacked files.
        def visit(node, path):
            nonlocal total
            if "files" in node:
                for name, child in node["files"].items():
                    if not name or name in (".", "..") or "/" in name or "\\" in name:
                        raise ValueError("Unsafe ASAR entry")
                    visit(child, path / name)
            elif not node.get("unpacked") and "offset" in node:
                offset, count = base + int(node["offset"]), int(node["size"])
                total += count
                if not (base <= offset <= size and 0 <= count <= size-offset
                        and total <= 1 << 30):
                    raise ValueError("Invalid ASAR member")
                path.parent.mkdir(parents=True, exist_ok=True)
                stream.seek(offset)
                with path.open("xb") as out:
                    left = count
                    while left:
                        chunk = stream.read(min(left, 1 << 20))
                        if not chunk:
                            raise ValueError("Truncated ASAR member")
                        out.write(chunk)
                        left -= len(chunk)

        visit(index["files"]["node_modules"], root / "node_modules")
        (root / "package.json").write_text("{}")
        subprocess.run(["node", Path(__file__).resolve().parents[1] / "test-lab/mac-release-selection.cjs",
                        root, asar, "1.2.4"], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("asar", type=Path)
    args = parser.parse_args()
    run(args.asar)
