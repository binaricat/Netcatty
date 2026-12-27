"""Index every tracked reference file and its living per-area coverage-table entries.

Run from any directory. An entry in a coverage table is a pointer, not verification.
"""
import argparse
import csv
import re
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--source", type=Path, default=ROOT.parent / "netcatty")
parser.add_argument("--output", type=Path, default=ROOT / "research" / "SOURCE-COVERAGE.tsv")
args = parser.parse_args()

audits = defaultdict(list)
row = re.compile(r"^\|\s*`([^`]+)`\s*\|\s*[\d,]+\s*\|\s*yes\s*\|", re.I)
for ledger in sorted((ROOT / "research" / "gap-ledger").glob("[0-9]*.md")):
    for number, line in enumerate(ledger.read_text().splitlines(), 1):
        match = row.match(line)
        if match:
            audits[match[1]].append(f"{ledger.stem}:{number}")

# Enumerate auxiliary files too, so that a missing audit never causes an
# unexamined directory, shared asset or build input to disappear from the index.
tree = subprocess.check_output(["git", "-C", args.source, "ls-tree", "-rz", "HEAD"])
tracked = {}
for entry in tree.split(b"\0"):
    if entry:
        metadata, path = entry.split(b"\t", 1)
        tracked[path.decode()] = metadata.split()[2].decode()

# The arrival audit used a file table and a separate list of source citations.
# Some modules appear only in the latter, including active terminal themes.
direct_rows = defaultdict(set)
for index in ("FEATURE-GAPS.tsv", "STYLE-GAPS.tsv"):
    with (ROOT / "research" / index).open(newline="") as stream:
        for item in csv.DictReader(stream, delimiter="\t"):
            for reference in re.findall(r"(?<![\w/.-])([\w@./+-]+\.[a-zA-Z0-9]+)(?=[:` ,;)])", item["原版源码位置"] + " "):
                if reference in tracked:
                    direct_rows[reference].add(item["核对编号"])

def declaration_counts(filename):
    with (ROOT / "research" / filename).open(newline="") as stream:
        rows = csv.reader(stream, delimiter="\t")
        next(rows)
        linked = Counter()
        declarations = Counter()
        unlinked_lines = defaultdict(set)
        for row in rows:
            declarations[row[0]] += 1
            if row[-1] != "—":
                linked[row[0]] += 1
            else:
                unlinked_lines[row[0]].add(int(row[1]))
        return declarations, linked, unlinked_lines


behavior, linked_behavior, missing_behavior = declaration_counts("BEHAVIOR-SOURCE-INVENTORY.tsv")
styles, linked_styles, missing_styles = declaration_counts("UI-SOURCE-INVENTORY.tsv")
with args.output.open("w", newline="") as stream:
    writer = csv.writer(stream, delimiter="\t", lineterminator="\n")
    writer.writerow(["原版路径", "原版文件版本", "当前分册文件覆盖表位置（文件名及行号）", "行为索引条数", "界面索引条数", "起始行已有分册定位的行为", "起始行已有分册定位的界面声明", "逐项功能或样式清单直接引用（编号）"])
    for path, blob in sorted(tracked.items()):
        writer.writerow([path, blob, ", ".join(audits[path]) or "未列入分册文件覆盖表", behavior[path], styles[path], linked_behavior[path], linked_styles[path], ", ".join(sorted(direct_rows[path])) or "—"])

def line_ranges(numbers):
    """List exact source starts compactly. Multiple declarations may share a start."""
    ranges = []
    for number in sorted(numbers):
        if ranges and number == ranges[-1][1] + 1:
            ranges[-1][1] = number
        else:
            ranges.append([number, number])
    return ", ".join(str(lo) if lo == hi else f"{lo}-{hi}" for lo, hi in ranges)


unmapped = sorted(missing_behavior.keys() | missing_styles.keys())
unmapped_output = args.output.with_name("UNMAPPED-SOURCE-LINES.tsv")
with unmapped_output.open("w", newline="") as stream:
    writer = csv.writer(stream, delimiter="\t", lineterminator="\n")
    writer.writerow(["原版文件", "原版文件版本", "文件引用情况", "未关联行为条数", "未关联行为起始行", "未关联界面声明条数", "未关联界面声明起始行"])
    for path in unmapped:
        cited = "分册已引用文件" if audits[path] or direct_rows[path] else "分册未点名文件"
        writer.writerow([path, tracked[path], cited, behavior[path] - linked_behavior[path],
                         line_ranges(missing_behavior[path]), styles[path] - linked_styles[path],
                         line_ranges(missing_styles[path])])
print(f"未逐行关联清单共 {len(unmapped)} 个文件：{sum(behavior.values()) - sum(linked_behavior.values())} 条行为、{sum(styles.values()) - sum(linked_styles.values())} 条界面声明")

covered = sum(bool(audits[path]) for path in tracked)
print(f"原版文件 {len(tracked)}，分册文件覆盖表列有 {covered}，未列入 {len(tracked) - covered}")
cited = {path for path in tracked if audits[path] or direct_rows[path]}
print(f"分册文件表或逐项清单直接点名 {len(cited)} 个，仅逐项清单直接点名 {len(cited)-covered} 个，两处均未点名 {len(tracked)-len(cited)} 个")
omitted = [p for p in tracked if not audits[p] and (behavior[p] or styles[p])]
print(f"未列入且含行为或界面声明 {len(omitted)} 个文件，涉及 {sum(behavior[p] for p in omitted)} 条行为、{sum(styles[p] for p in omitted)} 条界面声明")
unknown = sorted(set(audits) - tracked.keys())
if unknown:
    print(f"交接表还有 {len(unknown)} 个路径未在当前原版版本找到")
