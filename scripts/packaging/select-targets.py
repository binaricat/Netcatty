"""Partition the native package selection without delaying independent runners."""
import json
import os

TARGETS = {
    "darwin-arm64": "macos-15",
    "darwin-x64": "macos-15-intel",
    "win32-x64": "windows-latest",
    "linux-x64": "ubuntu-24.04",
    "linux-arm64": "ubuntu-24.04-arm",
}


def select(selected, *, successor=False, source=False, signed=False,
           zip_only=False, trusted_lab_ref=False):
    if selected not in ("all", "macos") and selected not in TARGETS:
        raise ValueError("Invalid native package target")
    if (successor or source or zip_only) and not trusted_lab_ref:
        raise ValueError("Lab builds require a trusted manual migration-ref run")
    if source and (successor or selected != "darwin-arm64" or not signed):
        raise ValueError("Native lab source must be a signed ARM64 Mac-only source run")
    if zip_only and (selected != "darwin-arm64" or not signed):
        raise ValueError("ZIP-only is restricted to signed ARM64 Mac update labs")
    if successor and (selected in ("all", "macos") or selected.startswith("darwin-")) and not signed:
        raise ValueError("Mac lab successors must be signed")
    matrix = [dict(os=runner, target=target) for target, runner in TARGETS.items()
              if selected == "all" or selected == target
              or (selected == "macos" and target.startswith("darwin-"))]
    intel = any(row["target"] == "darwin-x64" for row in matrix)
    other = [row for row in matrix if row["target"] != "darwin-x64"]
    return intel, {"include": other}


if __name__ == "__main__":
    try:
        intel, matrix = select(
            os.environ["REQUESTED_TARGET"],
            successor=os.environ["LAB_SUCCESSOR"] == "true",
            source=os.environ["LAB_SOURCE"] == "true",
            signed=os.environ["SIGN_MAC"] == "true",
            zip_only=os.environ["ZIP_ONLY"] == "true",
            trusted_lab_ref=os.environ["TRUSTED_LAB_REF"] == "true",
        )
    except ValueError as error:
        raise SystemExit(str(error)) from None
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        out.write("matrix=" + json.dumps(matrix, separators=(",", ":")) + "\n")
        out.write(f"intel={str(intel).lower()}\n")
        out.write(f"other={str(bool(matrix['include'])).lower()}\n")
