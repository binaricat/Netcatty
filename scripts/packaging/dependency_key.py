"""Cache Cargo dependencies across release bumps without ignoring dependency changes."""
import hashlib
import json
import tomllib
from pathlib import Path


def dependency_key(root):
    def read(path):
        return tomllib.loads((root / path).read_text(encoding="utf-8"))

    manifest = read("Cargo.toml")
    workspace = manifest["workspace"]
    version = workspace["package"].pop("version")
    members = {}
    for pattern in workspace["members"]:
        for folder in root.glob(pattern):
            path = folder.relative_to(root) / "Cargo.toml"
            members[str(path)] = read(path)
    inherited = {m["package"]["name"] for m in members.values()
                 if m["package"].get("version") == {"workspace": True}}
    lock = read("Cargo.lock")
    for package in lock["package"]:
        if ("source" not in package and package["name"] in inherited
                and package["version"] == version):
            del package["version"]
    vendor = {str(p.relative_to(root)): read(p.relative_to(root))
              for p in (root / "vendor").glob("*/Cargo.toml")}
    inputs = [manifest, members, vendor, lock, read(".cargo/config.toml")]
    return hashlib.sha256(json.dumps(inputs, sort_keys=True).encode()).hexdigest()


if __name__ == "__main__":
    print(dependency_key(Path.cwd()))
