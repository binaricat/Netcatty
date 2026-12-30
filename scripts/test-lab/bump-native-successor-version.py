#!/usr/bin/env python3
"""Create the immediate patch successor in an isolated CI checkout only.

Never edit Git tags or publish. Preserve locked third-party versions; only
workspace packages inheriting workspace.package.version are advanced.
"""
import argparse
import json
import pathlib
import re
import tomllib


def bump(root):
    manifest = root / "Cargo.toml"
    lockfile = root / "Cargo.lock"
    original = manifest.read_text(encoding="utf-8")
    workspace = tomllib.loads(original)["workspace"]
    old = workspace["package"]["version"]
    if not re.fullmatch(r"(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)", old):
        raise ValueError("lab requires a canonical stable workspace version")
    major, minor, patch = map(int, old.split("."))
    new = f"{major}.{minor}.{patch + 1}"
    member_names = set()
    for pattern in workspace["members"]:
        for member in root.glob(pattern):
            p = tomllib.loads((member / "Cargo.toml").read_text(encoding="utf-8"))["package"]
            if p["version"] != {"workspace": True}:
                raise ValueError(f"non-inherited member version: {p['name']}")
            member_names.add(p["name"])
    if not member_names:
        raise ValueError("empty workspace")
    stanza = re.compile(r"(?ms)^(\[workspace\.package\]\n)(.*?)(?=^\[|\Z)")
    def change_section(match):
        body, count = re.subn(rf'(?m)^version = "{re.escape(old)}"$', f'version = "{new}"', match[2])
        if count != 1:
            raise ValueError("unexpected workspace version line")
        return match[1] + body
    edited, count = stanza.subn(change_section, original)
    if count != 1 or tomllib.loads(edited)["workspace"]["package"]["version"] != new:
        raise ValueError("could not update workspace version")
    raw_lock = lockfile.read_text(encoding="utf-8")
    blocks = raw_lock.split("[[package]]")
    seen = set()
    for i in range(1, len(blocks)):
        entry = tomllib.loads("[[package]]" + blocks[i])["package"][0]
        if entry["name"] in member_names and "source" not in entry:
            if entry["version"] != old or entry["name"] in seen:
                raise ValueError("unexpected or duplicate locked workspace version")
            seen.add(entry["name"])
            blocks[i], count = re.subn(rf'(?m)^version = "{re.escape(old)}"$', f'version = "{new}"', blocks[i])
            if count != 1:
                raise ValueError("unexpected lockfile version line")
    if seen != member_names:
        raise ValueError("workspace membership differs from lockfile")
    next_lock = "[[package]]".join(blocks)
    # Handle explicit Cargo.lock references if a workspace crate ever has a
    # same-name registry counterpart; do not touch registry dependencies.
    for name in member_names:
        next_lock = next_lock.replace(f'"{name} {old}"', f'"{name} {new}"')
    before = tomllib.loads(raw_lock)["package"]
    after = tomllib.loads(next_lock)["package"]
    for a, b in zip(before, after, strict=True):
        expected = dict(a)
        if a["name"] in member_names and "source" not in a:
            expected["version"] = new
        if "dependencies" in expected:
            expected["dependencies"] = [
                next((f"{name} {new}" for name in member_names if dep == f"{name} {old}"), dep)
                for dep in expected["dependencies"]
            ]
        if b != expected:
            raise ValueError("unexpected dependency change")
    manifest.write_text(edited, encoding="utf-8")
    lockfile.write_text(next_lock, encoding="utf-8")
    return {"source_version": old, "successor_version": new, "workspace_packages": len(seen)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--checkout", type=pathlib.Path, default=pathlib.Path.cwd())
    args = parser.parse_args()
    print(json.dumps(bump(args.checkout.resolve()), sort_keys=True))
