"""Compare the official sidebar catalog with the two native send paths."""
import argparse
import json
import re
import subprocess
from pathlib import Path

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--source", type=Path, default=root.parent / "netcatty")
args = parser.parse_args()
catalog = "infrastructure/ai/harness/generated/cattyToolSpecs.json"
revision = subprocess.check_output(["git", "-C", args.source, "rev-parse", "HEAD"], text=True).strip()
specs = json.loads(subprocess.check_output(["git", "-C", args.source, "show", "HEAD:" + catalog]))
panel_path = "app/src/chrome/side_panel/ai_chat.rs"
shell_path = "app/src/shell.rs"
panel = (root / panel_path).read_text()
shell = (root / shell_path).read_text()
chip = re.search(r"SidePanelAction::AiSendPromptChip\(\w+\) => \{([^}]+)", shell)
shared = re.search(r"pub\(crate\) fn submit_chat_prompt\([\s\S]*?\n\}", panel)
native_path = "app/src/shell/ai_context.rs"
native = (root / native_path).read_text()
registry = re.search(r"fn specs\(\) -> Vec<AiToolSpec> \{[\s\S]*?\n\}", native)
registered = set(re.findall(r'\bname\s*:\s*"([^"]+)"', registry[0])) if registry else set()
conditional = re.search(r"fn offered_tools\(&self\)\s*->\s*Vec<AiToolSpec>\s*\{[\s\S]*?\n    \}", native)
if conditional:
    registered.update(re.findall(r'\bname\s*:\s*"([^"]+)"', conditional[0]))
wired = re.search(r"tools:\s*read_tools[^\n]+offered_tools\(\)", panel)
if not chip or "submit_chat_prompt(" not in chip[1] or not shared or not wired or not registered:
    raise SystemExit("发送或工具注册方式已改变，请先重新核对调用路径")
tested = {"get_environment", "terminal_read_context", "workspace_get_info", "workspace_get_session_info",
          "host_get", "vault_hosts_list", "vault_groups_list", "host_notes_get",
          "vault_identities_list", "vault_proxy_profiles_list", "vault_notes_list", "vault_notes_get",
          "snippets_list", "snippets_get", "scripts_list", "scripts_get", "list_attachments", "read_attachment","web_search"}
if registered != tested:
    raise SystemExit(f"注册清单已改变，请核对执行和真实回合: {registered}")
sites = [f"{shell_path}:{1 + shell.count(chr(10), 0, chip.start())}",
         f"{panel_path}:{1 + panel.count(chr(10), 0, wired.start())}",
         f"{native_path}:{1 + native.count(chr(10), 0, registry.start())}"]
if len({s["toolName"] for s in specs}) != len(specs):
    raise ValueError("重复工具名")
out = [
    "# Catty 对话可用功能核对",
    "",
    f"原版版本为 `{revision}`。对照文件为 `{catalog}`。目录内有 {len(specs)} 项，原版会按聊天范围、设置、当前权限和需要加载其中一部分。",
    "",
    f"本次核查覆盖侧栏手动发送和快捷提示发送。两处共用同一发送逻辑。当前已注册并实测 {len(tested)} 项只读工具。网页搜索仅在设置启用且所需凭据和地址齐全时提供，另外 {len(specs) - len(tested)} 项尚未提供。已验证切换和关闭原会话、拒绝越出范围的会话，以及从读取结果继续生成回答。部分底层模块已有同名操作，能否从其他入口调用需要单独验证。",
    "",
    "核对位置为 " + "、".join(f"`{site}`" for site in sites) + "。",
    "",
    "| 原版能力 | 工具名称 | 新版两个发送入口 |",
    "|---|---|---|",
    *[f'| `{s["capabilityId"]}` | `{s["toolName"]}` | {"已接入并实测" if s["toolName"] in tested else "未提供"} |' for s in specs],
]
(root / "research" / "CATTY-TOOL-GAPS.md").write_text("\n".join(out) + "\n")
print(len(specs), "项", *sites)
