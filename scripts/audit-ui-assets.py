"""Index original graphics, icon bundles and fonts against shipped native resource directories."""
import argparse
import csv
import hashlib
import subprocess
from collections import defaultdict
from pathlib import Path

root = Path(__file__).resolve().parent.parent
args = argparse.ArgumentParser(description=__doc__)
args.add_argument("--source", type=Path, default=root.parent / "netcatty")
source = args.parse_args().source
extensions = {".svg", ".ttf", ".otf", ".woff", ".woff2", ".icns", ".ico", ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".tif", ".tiff"}
target_paths = defaultdict(list)
names = defaultdict(list)
for prefix in ("app/assets", "resources", "crates"):
    for path in (root / prefix).rglob("*"):
        if not path.is_file() or path.suffix.lower() not in extensions:
            continue
        data = path.read_bytes()
        blob = hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()
        rel = str(path.relative_to(root))
        target_paths[blob].append(rel)
        names[path.name.lower()].append(rel)
entries = []
tree = subprocess.check_output(["git", "-C", str(source), "ls-tree", "-rz", "HEAD"])
for line in tree.split(b"\0"):
    if not line:
        continue
    meta, path = line.decode().split("\t", 1)
    original = Path(path)
    if original.suffix.lower() not in extensions:
        continue
    blob = meta.split()[2]
    identical = sorted(target_paths[blob])
    same_name = sorted(set(names[original.name.lower()]) - set(identical))
    category = "文档" if path.startswith(("docs/", ".github/", "screenshots/")) else "测试" if "fixtures" in original.parts else "示例" if path.startswith("examples/") else "安装包" if path.startswith("build/") else "产品"
    entries.append((path, blob, original.suffix[1:], ", ".join(identical) or "—", ", ".join(same_name) or "—", category))
with (root / "research" / "UI-ASSET-SOURCE-INVENTORY.tsv").open("w", newline="") as out:
    writer = csv.writer(out, delimiter="\t", lineterminator="\n")
    writer.writerow(("原版文件", "原版文件版本", "格式", "内容完全一致的原生资源", "同名但内容不同的原生资源", "原版用途"))
    writer.writerows(entries)
exact = sum(row[3] != "—" for row in entries)
print(f"核对 {len(entries)} 个原版资源，{exact} 个在原生资源目录中有逐字节一致的副本")
