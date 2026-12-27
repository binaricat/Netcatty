"""Keep only the two unchanged local test packages and their release diagnostics."""
import hashlib
import json
from pathlib import Path
import shutil
import sys
import zipfile


def snapshot(work):
    sources = dict(line.split() for line in (work / "sources.txt").read_text().splitlines())
    if set(sources) != {"database", "monitor"}:
        raise ValueError("Expected both original plugin revisions")
    results = {}
    for name, revision in sources.items():
        package = work / (name + ".ncpkg")
        report = work / (package.name + ".diagnostics.json")
        diagnostics = json.loads(report.read_bytes())
        if diagnostics.get("mode") != "--release" or diagnostics.get("diagnostics") != []:
            raise ValueError(f"{name}: incomplete release diagnostics")
        source = json.loads((work / name / "netcatty.plugin.json").read_bytes())
        with zipfile.ZipFile(package) as archive:
            manifest = json.loads(archive.read("netcatty.plugin.json"))
            if (manifest["id"] != f"com.binaricat.netcatty-{name}"
                    or manifest["id"] != source["id"] or manifest["version"] != source["version"]
                    or manifest["main"]["browser"] != "browser.js"
                    or not archive.getinfo("browser.js").file_size or archive.testzip()):
                raise ValueError(f"{name}: unexpected package identity or contents")
        results[name] = {
            "id": manifest["id"], "version": manifest["version"], "source": revision,
            "hints": len(diagnostics["hints"]),
            "sha256": {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in (package, report)},
        }
    return results


def main(action, work):
    staged = work / "artifacts"
    record = staged / "packages.json"
    if action == "stage":
        packages = snapshot(work)
        staged.mkdir()
        record.write_text(json.dumps(packages, indent=2) + "\n")
        return
    if action != "retain":
        raise ValueError(action)
    packages = snapshot(work)
    if packages != json.loads(record.read_text()):
        raise ValueError("Package or report changed during GPUI checks")
    for package in packages.values():
        for name, digest in package["sha256"].items():
            target = staged / name
            shutil.copyfile(work / name, target)
            if hashlib.sha256(target.read_bytes()).hexdigest() != digest:
                raise ValueError(f"Copy mismatch: {name}")
    (staged / "README.txt").write_text(
        "仅限 GPUI 独立测试配置。保留原版 ID 和版本，不要覆盖已安装插件或用于分发。\n"
        "原版业务缺陷仍可能存在。构建诊断和窗口测试不代表所有真实服务已验收。\n")
    destination = work.parent / "plugin-baseline" / ("original." + work.name.split(".")[-1])
    destination.parent.mkdir(exist_ok=True)
    if destination.exists():
        raise FileExistsError(destination)
    staged.rename(destination)
    print("Original packages for isolated GPUI test profiles only")
    print(destination)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]))
