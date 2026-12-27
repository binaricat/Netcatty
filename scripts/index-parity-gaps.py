"""Generate filterable feature and style indexes into the original source audit."""
import csv
import re
from tempfile import TemporaryDirectory
from collections import Counter, defaultdict
from pathlib import Path
from functools import cache

research = Path(__file__).resolve().parents[1] / "research"
# Some handoff entries refer to a short module name. Resolve it only when its
# suffix is unique in the native source tree. Never treat a path as test evidence.
root = research.parent
native_suffixes = defaultdict(set)
for directory in ("app", "crates"):
    for source in sorted((root / directory).rglob("*.rs")):
        relative = source.relative_to(root)
        for start in range(len(relative.parts)):
            native_suffixes["/".join(relative.parts[start:])].add(relative)

rust_reference = re.compile(r"(?<![\w./-])([A-Za-z0-9_./-]+\.rs)\b(?::(\d+)(?:[-–](\d+))?)?", re.ASCII)

@cache
def native_line_count(path):
    return len((root / path).read_bytes().splitlines())

def check_native_references(detail):
    detail = re.sub(r"([\w./-]+/)\{([\w.,/-]+)\}", lambda m: " ".join(
        m[1] + member for member in m[2].split(",")
    ), detail, flags=re.ASCII)
    detail = re.sub(r"([A-Za-z0-9_./-]+\.rs):([0-9]+(?:[-–][0-9]+)?(?:,[0-9]+(?:[-–][0-9]+)?)+)",
                    lambda m: " ".join(f"{m[1]}:{span}" for span in m[2].split(",")), detail)
    locations, unresolved = [], []
    for path, first, last in rust_reference.findall(detail):
        path = path.removeprefix("./")
        found = native_suffixes.get(path)
        citation = path + (f":{first}" if first else "") + (f"-{last}" if last else "")
        if not found:
            unresolved.append(f"{citation}（未找到）")
        elif len(found) != 1:
            unresolved.append(f"{citation}（有 {len(found)} 个同名文件）")
        else:
            target = next(iter(found))
            locations.append(str(target))
            if first and (int(first) < 1 or int(last or first) > native_line_count(target)
                          or int(last or first) < int(first)):
                unresolved.append(f"{citation}（行号超出当前文件范围）")
    return ("、".join(dict.fromkeys(locations)) or "—", "、".join(dict.fromkeys(unresolved)) or "—")

references = defaultdict(list)
subledger_status = defaultdict(set)
detail_rows = []
native_evidence = {}
current_requirements = {}
for file in sorted((research / "gap-ledger").glob("[0-9]*.md")):
    for number, line in enumerate(file.read_text().splitlines(), 1):
        match = re.match(r"^\|\s*`?([\w.-]+-\d+[\w.-]*)`?\s*\|", line)
        if match:
            references[match[1]].append(f"{file.relative_to(research)}:{number}")
            tail = re.search(r"\|\s*`?(MATCH|PARTIAL|MISSING|DIVERGENT|BLOCKED-PLATFORM|UNVERIFIED|RETIRED)\b[^|]*\|\s*`?P[012]`?\s*\|?\s*$", line)
            if tail:
                subledger_status[match[1]].add(tail[1])
                fields = line.strip("| ").split(" | ")
                if len(fields) != 7 or match[1] in native_evidence:
                    raise ValueError(f"不能唯一解析分册条目 {file}:{number}")
                native_evidence[match[1]] = fields[4]
                current_requirements[match[1]] = (fields[1], fields[3])
                kind = fields[2].strip("` ")
                if kind not in {"FEATURE", "LOGIC", "INTERACTION", "STYLE"}:
                    raise ValueError(f"分册条目种类未知 {file}:{number}: {kind}")
                detail_rows.append((match[1], kind, fields[-1].strip("` "), tail[1],
                                    fields[1], fields[3], f"{file.relative_to(research)}:{number}"))

rows = {"功能": [], "样式": []}
section = None
for line_number, line in enumerate((research / "PARITY-GAP-LEDGER.md").read_text().splitlines(), 1):
    if line.startswith("## "):
        section = "功能" if line.startswith("## 3.") else "样式" if line.startswith("## 4.") else None
        continue
    if not section or not line.startswith("| `"):
        continue
    cols = line.strip("| ").split(" | ")
    item_id = cols[0].strip("` ")
    # Summaries occasionally contain a literal pipe in a code fragment.
    kind = cols[2] if section == "功能" else "STYLE"
    start = 3 if section == "功能" else 2
    status, priority = cols[start:start+2]
    summary = " | ".join(cols[start+2:])
    # The old master table abbreviates long requirements with an ellipsis.
    # Keep the full requirement and original location from the owning chapter.
    source, description = current_requirements.get(item_id, (cols[1], summary))
    rows[section].append((item_id, kind, priority, status, ", ".join(sorted(subledger_status[item_id])) or "见分册", source, description, ", ".join(references[item_id]), f"PARITY-GAP-LEDGER.md:{line_number}"))

# Stage the complete set before publishing. A malformed chapter must leave the
# last successful indexes usable, including when validation fails mid-table.
with TemporaryDirectory(dir=research, prefix=".parity-index-") as build_directory:
    staging = Path(build_directory)
    indexed_ids = set()
    by_area = defaultdict(Counter)
    for name, output, expected in [("功能", "FEATURE-GAPS.tsv", 9316), ("样式", "STYLE-GAPS.tsv", 673)]:
        items = rows[name]
        if len(items) != expected or any(r[2] not in {"P0","P1","P2"} for r in items):
            raise ValueError(f"{name}索引与原始交接表不符，共 {len(items)} 项")
        legacy = {row[0] for section in rows.values() for row in section}
        additions = [
            (ident, kind, priority, "总表未列入", status, source, description, location, "")
            for ident, kind, priority, status, source, description, location in detail_rows
            if ident not in legacy and (kind == "STYLE") == (name == "样式")
        ]
        # The handoff total only contained reported differences. Keep already matched
        # subledger rows too so later regression checks never disappear from the index.
        additions.sort(key=lambda row: (row[2], row[7]))
        items = items + additions
        for row in items:
            if row[0] in indexed_ids:
                raise ValueError(f"条目重复 {row[0]}")
            indexed_ids.add(row[0])
            area = row[7].split(":", 1)[0]
            by_area[area][name] += 1
            by_area[area][row[4]] += 1
        with (staging / output).open("w", newline="") as stream:
            writer = csv.writer(stream, delimiter="\t", lineterminator="\n")
            writer.writerow(["核对编号", "种类", "优先级", "接手时的结论", "当前分册记载（验收范围见原文）", "原版源码位置", "原版行为或样式", "分册原文位置", "交接总表位置", "新版实现、证据或待核实项（分册记载）", "可定位的新版 Rust 文件", "待修正的新版 Rust 引用"])
            for row in items:
                if row[0] not in native_evidence:
                    raise ValueError(f"分册缺少可解析的验收条目 {row[0]}（{row[7]}）")
                detail = native_evidence[row[0]]
                writer.writerow((*row, detail, *check_native_references(detail)))
        with (staging / output).open(newline="") as complete, (staging / ("OPEN-" + output)).open("w", newline="") as outstanding:
            reader = csv.reader(complete, delimiter="\t")
            writer = csv.writer(outstanding, delimiter="\t", lineterminator="\n")
            writer.writerow(next(reader))
            opened = sorted((row for row in reader if row[4] not in {"MATCH", "RETIRED"}), key=lambda row: (row[2], row[7], row[0]))
            writer.writerows(opened)
        print("OPEN-" + output, len(opened))
        print(output, len(items), "仅见于分册", len(additions), "有分册原文", sum(bool(row[7]) for row in items))


    if indexed_ids != set(native_evidence):
        raise ValueError(f"逐项清单与分册不一致 {sorted(indexed_ids ^ set(native_evidence))}")

    labels = {
        "01": "窗口、标签与导航", "02a": "主机库导航", "02b": "主机列表和分组树",
        "02c": "主机和分组表单", "02d": "串口、监控和远程桌面导入", "03": "主机库各页",
        "04a": "主题", "04b": "终端界面和弹窗", "04c": "终端区域和工作区",
        "04d1": "终端核心", "04d2": "终端运行（一）", "04d3": "终端运行（二）",
        "04d4": "工作区规则", "04e": "自动补全", "05": "终端侧栏",
        "06a": "Catty 输入和会话", "06b": "Catty 消息和附件展示", "06c": "AI 回合和工具调度",
        "06d": "Catty 共用能力", "06e": "模型服务、外部助手和插件", "07": "文件传输与编辑器",
        "08": "设置和同步", "09": "远程桌面和插件", "10a": "资料库和笔记规则",
        "10b": "云同步和状态合并", "10b3": "资料库、跨设备设置和聊天恢复", "10c": "密钥、端口转发和常用命令状态",
        "10d1": "文件浏览和编辑状态", "10d2": "传输队列和文件操作", "10e1": "会话、工作区与标签",
        "10e2": "远程桌面、系统管理、监控、脚本和日志", "10g": "AI 助手会话状态",
        "11a1": "应用接口、存储与基础服务", "11a2": "云同步、加密与存储服务",
        "11b1": "SSH 连接、连接池和通道", "11b2": "SSH 认证、硬件密钥、代理与 X11",
        "11b3": "终端启动和当前目录", "11b4": "其他协议、ZMODEM 与会话日志",
        "11c1": "SFTP 服务", "11c2": "文件传输与压缩", "11c3": "本机文件、编辑器和临时文件",
        "11d1": "窗口、应用锁与操作系统", "11d2": "系统管理、监控、转发和脚本服务",
        "11d3": "远程桌面服务",
    }
    columns = ("功能", "样式", "MISSING", "PARTIAL", "DIVERGENT", "BLOCKED-PLATFORM", "UNVERIFIED", "MATCH", "RETIRED")
    lines = [
        "# 按功能查找迁移差异", "",
        "这里汇总两份逐项清单中的分册标注。一次核对可以只涉及一个按钮、一条规则或一种状态。尚未复验的旧标注也计入本表；这些数量不能用于计算完成比例。原版生产入口已移除的条目记为 RETIRED，保留原始需求及退役依据，不计入待办或已对齐项。", "",
        "| 分册 | 功能和交互 | 样式 | 缺失 | 部分具备 | 行为不同 | 受平台限制 | 尚待验证 | 分册记为一致 | 原版已退役 |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    totals = Counter()
    for location, counts in sorted(by_area.items()):
        prefix = Path(location).stem.split("-", 1)[0]
        label = labels[prefix]
        if sum(counts[key] for key in columns[2:]) != counts["功能"] + counts["样式"]:
            raise ValueError(f"{location} 中的记录含未知标注")
        totals.update(counts)
        lines.append(f"| [{label}]({location}) | " + " | ".join(str(counts[key]) for key in columns) + " |")
    lines.append("| 合计 | " + " | ".join(str(totals[key]) for key in columns) + " |")
    (staging / "GAPS-BY-AREA.md").write_text("\n".join(lines) + "\n")

    for output in staging.iterdir():
        output.replace(research / output.name)
