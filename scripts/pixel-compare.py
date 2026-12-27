#!/usr/bin/env python3
"""Pixel-compare the Electron Netcatty window with the GPUI window on Linux/X11.

Both apps run under one Xvfb display, one after the other. Each window is resized to
the same size, moved to (0,0), driven to the same visible state with window-relative
xdotool clicks, captured with xwd, and compared with ImageMagick.

Outputs in --out:
  electron.png, gpui.png       captured windows (identical size)
  diff.png                     ImageMagick AE diff (differing pixels in red)
  side-by-side.png             electron | gpui
  report.json                  AE count, percent, RMSE, differing bounding box, timings

Requirements: Xvfb, xdotool, xwd (x11-apps), xwininfo (x11-utils), ImageMagick
(convert, compare, identify). Electron side needs a built checkout (npm ci, npm run build,
npm run build:preload). GPUI side needs `cargo +1.100.1 build -p netcatty-gpui --locked`.

Example:
  scripts/pixel-compare.py --scenario ai-sidebar-empty \
    --electron-root ~/.capy/work/qis17/netcatty \
    --gpui-root . --out ~/.capy/work/pixel-compare/ai-sidebar-empty

Electron and GPUI are launched with throwaway profiles (--user-data-dir and
XDG_DATA_HOME inside --out), never the user's live data.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

# Click coordinates are relative to the window's top-left, after it is moved to (0,0).
# Each step is (x, y, seconds to wait after the click). Coordinates are per app because
# the two top bars differ in layout. A step ("key", "Down", wait) sends a key chord to the
# focused window and ("type", "text", wait) types text; both are the same in both apps.
SCENARIOS = {
    "ai-sidebar-empty": {
        "size": (1400, 900),
        "electron": {
            "steps": [(1215, 65, 4.0), (1166, 22, 3.0)],  # Terminal button, AI top-bar button
        },
        "gpui": {
            "steps": [(1192, 73, 4.0), (1284, 22, 3.0)],
        },
        # Like-for-like crops (x, y, w, h). The Electron AI dock is on the left and the GPUI
        # dock on the right in a fresh profile, so the panel is compared as its own region.
        "regions": {
            "ai-panel": {"electron": (0, 0, 420, 900), "gpui": (980, 0, 420, 900)},
        },
    },
    # Hosts page header: the Terminal button on the Vault Hosts toolbar. The Vault nav icon
    # is clicked first, so both apps show the Hosts section with the toolbar at the same size.
    "hosts-toolbar": {
        "size": (1400, 900),
        "electron": {
            "steps": [(27, 22, 3.0)],
        },
        "gpui": {
            "steps": [(27, 22, 3.0)],
        },
        "regions": {
            "hosts-header": {"electron": (0, 0, 1400, 72), "gpui": (0, 0, 1400, 72)},
        },
    },
    # Local terminal, terminal side panel Font tab: Terminal opens the local shell, the palette
    # button opens Theme/Font, then the Font tab. The Font rows are compared as their own region.
    "theme-font": {
        "size": (1400, 900),
        "electron": {
            "steps": [(1215, 65, 4.0), (1260, 50, 2.0), (132, 53, 1.5), (312, 87, 2.0)],
        },
        "gpui": {
            "steps": [(1192, 73, 4.0), (1260, 50, 2.0), (128, 53, 1.5), (312, 87, 2.0)],
        },
        "regions": {
            "font-panel": {"electron": (0, 72, 420, 828), "gpui": (0, 72, 420, 828)},
        },
    },
    "sftp-dual-pane": {
        "size": (1400, 900),
        "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0)]},
        "gpui": {"steps": [(145, 22, 6.0)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "top-chrome": {"electron": (0, 0, 1400, 72), "gpui": (0, 0, 1400, 72)},
        },
    },
    # SFTP interaction scenarios: open the SFTP tab, then one action on the same fixture rows.
    # Each step is (x, y, seconds, op); op is click (default), dbl, right, ctrl, shift, or key.
    "sftp-ix-click": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (110, 225, 1.5)]},
        "gpui": {"steps": [(145, 22, 6.0), (110, 224, 1.5)]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-dblclick": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (110, 225, 2.5, "dbl")]},
        "gpui": {"steps": [(145, 22, 6.0), (110, 224, 2.5, "dbl")]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-ctrl": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (110, 225, 1.0), (110, 269, 1.5, "ctrl")]},
        "gpui": {"steps": [(145, 22, 6.0), (110, 224, 1.0), (110, 268, 1.5, "ctrl")]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-shift": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (110, 225, 1.0), (110, 313, 1.5, "shift")]},
        "gpui": {"steps": [(145, 22, 6.0), (110, 224, 1.0), (110, 312, 1.5, "shift")]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-keyboard": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (110, 225, 1.0), ("key", "Down", 1.5)]},
        "gpui": {"steps": [(145, 22, 6.0), (110, 224, 1.0), ("key", "Down", 1.5)]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-sort": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (370, 141, 1.5)]},
        "gpui": {"steps": [(145, 22, 6.0), (300, 141, 1.5)]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-refresh": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (224, 111, 1.5)]},
        "gpui": {"steps": [(145, 22, 6.0), (202, 111, 1.5)]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-context": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (110, 225, 1.0, "right")]},
        "gpui": {"steps": [(145, 22, 6.0), (110, 224, 1.0, "right")]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    "sftp-ix-pathedit": {
        "size": (1400, 900), "home_fixture": True,
        "electron": {"steps": [(145, 22, 6.0), (600, 82, 1.5, "dbl")]},
        "gpui": {"steps": [(145, 22, 6.0), (600, 82, 1.5, "dbl")]},
        "regions": {"left-pane": {"electron": (0, 0, 700, 900), "gpui": (0, 0, 700, 900)}},
    },
    # Both apps in their default state (AI dock Left, first local tab "Local Terminal"),
    # so the whole window, top chrome included, is compared like for like.
    "ai-sidebar-full": {
        "size": (1400, 900),
        "electron": {
            "steps": [(1215, 65, 4.0), (1166, 22, 3.0)],
        },
        "gpui": {
            "steps": [(1209, 65, 4.0), (1167, 22, 3.0)],
        },
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "top-chrome": {"electron": (0, 0, 1400, 72), "gpui": (0, 0, 1400, 72)},
            "ai-panel": {"electron": (0, 0, 420, 900), "gpui": (0, 0, 420, 900)},
        },
    },
    # Vault > New Host aside (HostDetailsPanel "新建主机") opened from the Hosts page with an
    # empty vault, in both apps. The aside is 420px wide on the right edge.
    "host-new-aside": {
        "size": (1400, 900),
        "electron": {
            # Dismisses the "Credential Protection Unavailable" toast (close button at 1360,781), which
            # Electron shows on Linux without a keyring and GPUI never draws.
            "steps": [(1050, 65, 3.0), (1360, 781, 1.5)],
            "args": ["--password-store=basic"],
        },
        "gpui": {
            "steps": [(1075, 66, 3.0)],
        },
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "aside": {"electron": (970, 36, 420, 864), "gpui": (970, 36, 420, 864)},
        },
    },
}

# Scenario "ai-artifact-chat": both apps send one prompt to the same local OpenAI-compatible
# mock (`AI_MOCK_PORT`), which answers with a `scripts_runs_list` tool call, so both chats show the
# same artifact card. The mock and the provider configuration live only in the harness output dir.
AI_MOCK_PORT = int(os.environ.get("PIXEL_AI_MOCK_PORT", "18080"))
MOCK_LLM_SERVER = Path(os.environ.get("PIXEL_MOCK_LLM_SERVER", Path(__file__).parent / "test-lab/pixel-mock-llm.py"))
AI_MOCK_PROVIDER = {
    "id": "mock-prov",
    "providerType": "openai-compatible",
    "name": "Mock",
    "apiKey": "sk-mock",
    "baseUrl": f"http://127.0.0.1:{AI_MOCK_PORT}/v1",
    "defaultModel": "mock-model",
    "models": ["mock-model"],
    "enabled": True,
}
AI_MOCK_PROVIDER_ELECTRON = {
    "id": "mock-prov",
    "providerId": "custom",
    "name": "Mock",
    "apiKey": "sk-mock",
    "baseURL": f"http://127.0.0.1:{AI_MOCK_PORT}/v1",
    "defaultModel": "mock-model",
    "enabled": True,
}
AI_CHAT_PROMPT = "list script runs"
AI_VAULT_SEED_HOST = {
    "id": "qis33-host",
    "label": "QIS33 Host",
    "hostname": "qis33.example.invalid",
    "port": 22,
    "username": "root",
    "tags": [],
    "os": "linux",
}
AI_VAULT_SEED_NOTE = {
    "id": "qis33-note",
    "title": "QIS33 Note",
    "content": "Seeded for the pixel harness.",
    "tags": [],
    "createdAt": 1767225600000,
    "updatedAt": 1767225600000,
}
NOTES_NAV_ELECTRON = (73, 351)  # Vault sidebar Notes item (light theme probe)
NOTES_NAV_GPUI = (68, 352)
LIVE_NOTE_SEED = [{
    "id": "live-note-1",
    "title": "Production Edge Rollback Runbook",
    "content": "# Edge Rollback\n\n1. Drain traffic via `envoy-drain --grace 30s`\n2. Verify `systemctl status edge-proxy`\n3. Tail `/var/log/edge/access.log`\n\n```bash\nsudo systemctl reload nginx\n```\n\n> Confirm **zero 5xx spikes** across edge nodes before re-enabling health checks.\n",
    "tags": [],
    "createdAt": 1767225600000,
    "updatedAt": 1767225600000,
}]
QUOTE_NOTE_CONTENTS = {
    "paragraph": "Before quote\n\n> Quote line\n\nAfter quote\n",
    "first": "> Quote line\n\nAfter quote\n",
    "multi": "Before quote\n\n> First quote\n>\n> Second quote\n\nAfter quote\n",
    "code": "```bash\necho hello\n```\n\n> Quote line\n\nAfter quote\n",
    "code-para": "```bash\necho hello\n```\n\nAfter code\n",
    "first-paragraph": "First paragraph\n\nSecond paragraph\n",
    "first-list": "- one\n- two\n",
    "first-quote": "> Quote first\n\nAfter quote\n",
    "first-h2": "## Second level\n\nAfter heading\n",
    "nested": "Before quote\n\n> Outer quote\n>\n> > Nested quote\n>\n> Outer after\n\nAfter quote\n",
    # One long paragraph that wraps to several lines: the pitch between its
    # ink bands is the body line box itself, with no block gap in between.
    "wrap": ("The quick brown fox jumps over the lazy dog. " * 12).strip() + "\n",
    # The same wrapped paragraph followed by a second one: the jump from its
    # last line to the next paragraph is the line box plus the paragraph gap.
    "wrap-para": ("The quick brown fox jumps over the lazy dog. " * 12).strip() + "\n\nAfter wrap\n",
    # Four plain list items: the pitch between them is the item padding plus
    # the row height.
    "list-plain": "- one\n- two\n- three\n- four\n",
    # One list item that wraps: the pitch between its lines is the row height.
    "list-wrap": "- " + ("The quick brown fox jumps over the lazy dog. " * 12).strip() + "\n",
    # One block pair per note, to measure the gap between every kind of
    # neighbouring blocks rather than only the ones the first note covers.
    "para-code": "Before code\n\n```bash\necho hello\n```\n",
    "para-list": "Before list\n\n- one\n- two\n",
    "list-para": "- one\n- two\n\nAfter list\n",
    "list-quote": "- one\n- two\n\n> Quote line\n",
    "quote-code": "Before quote\n\n> Quote line\n\n```bash\necho hello\n```\n",
    "code-list": "```bash\necho hello\n```\n\n- one\n- two\n",
    "code-h2": "```bash\necho hello\n```\n\n## Second level\n\nAfter heading\n",
    "para-h1": "Before heading\n\n# Top level\n\nAfter heading\n",
    "para-h2": "Before heading\n\n## Second level\n\nAfter heading\n",
    "para-h3": "Before heading\n\n### Third level\n\nAfter heading\n",
    "h1-h2": "# Top level\n\n## Second level\n\nAfter heading\n",
    # A quote after a paragraph that is not the first block, so its top gap
    # is measured without Electron's first-paragraph `min-height`.
    "para2-quote": "Before quote\n\nMiddle paragraph\n\n> Quote line\n\nAfter quote\n",
}
AI_VAULT_SEED_SNIPPETS = [
    {"id": "1", "label": "Check Disk Space", "command": "df -h", "tags": []},
    {"id": "2", "label": "Tail System Log", "command": "tail -f /var/log/syslog", "tags": []},
    {"id": "3", "label": "Update Ubuntu", "command": "sudo apt update && sudo apt upgrade -y", "tags": []},
]


def ai_chat_steps(prompt, click=None):
    steps = [(1215, 65, 4.0), (1166, 22, 3.0), (200, 800, 1.0), ("type", prompt, 1.0), ("key", "Return", 9.0)]
    if click:
        steps.append(click)
    return steps
SCENARIOS_AI_CHAT_STEPS = [(1215, 65, 4.0), (1166, 22, 3.0), (200, 800, 1.0), ("type", AI_CHAT_PROMPT, 1.0), ("key", "Return", 9.0)]
ELECTRON_AI_SEED = """
const port = process.argv[1];
const items = JSON.parse(process.argv[2]);
const deadline = Date.now() + 30000;
(async () => {
  let page;
  while (!page) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      page = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
    } catch (_) {}
    if (!page) {
      if (Date.now() > deadline) throw new Error('no Electron page target');
      await new Promise((r) => setTimeout(r, 300));
    }
  }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  const expression = Object.entries(items).map(([k, v]) => `localStorage.setItem(${JSON.stringify(k)}, ${JSON.stringify(v)});`).join('') + 'location.reload();';
  const reply = new Promise((resolve) => { ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id === 1) resolve(m); }; });
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression } }));
  const m = await reply;
  ws.close();
  if (m.result && m.result.exceptionDetails) throw new Error(JSON.stringify(m.result.exceptionDetails));
})().catch((e) => { console.error(e); process.exit(1); });
"""
SCENARIOS.update({
    "ai-artifact-chat": {
        "size": (1400, 900),
        "electron": {"steps": ai_chat_steps('list script runs'), "ai_seed": True, "vault_seed": False},
        "gpui": {"steps": ai_chat_steps('list script runs'), "ai_settings": True, "vault_seed": False},
        "mock_llm": True,
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "ai-panel": {"electron": (0, 0, 420, 900), "gpui": (0, 0, 420, 900)},
        },
    },
    "ai-artifact-click": {
        "size": (1400, 900),
        "electron": {"steps": ai_chat_steps('list script runs', (210, 180, 3.0)), "ai_seed": True, "vault_seed": False},
        "gpui": {"steps": ai_chat_steps('list script runs', (200, 186, 3.0)), "ai_settings": True, "vault_seed": False},
        "mock_llm": True,
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "ai-panel": {"electron": (0, 0, 420, 900), "gpui": (0, 0, 420, 900)},
        },
    },
    "ai-artifact-note-click": {
        "size": (1400, 900),
        "electron": {"steps": ai_chat_steps('open note', (210, 180, 3.0)), "ai_seed": True, "vault_seed": True},
        "gpui": {"steps": ai_chat_steps('open note', (200, 186, 3.0)), "ai_settings": True, "vault_seed": True},
        "mock_llm": True,
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "ai-panel": {"electron": (0, 0, 420, 900), "gpui": (0, 0, 420, 900)},
        },
    },
    "ai-artifact-host-click": {
        "size": (1400, 900),
        "electron": {"steps": ai_chat_steps('open host', (210, 180, 3.0)), "ai_seed": True, "vault_seed": True},
        "gpui": {"steps": ai_chat_steps('open host', (200, 186, 3.0)), "ai_settings": True, "vault_seed": True},
        "mock_llm": True,
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "ai-panel": {"electron": (0, 0, 420, 900), "gpui": (0, 0, 420, 900)},
        },
    },
    "ai-artifact-snippet-click": {
        "size": (1400, 900),
        "electron": {"steps": ai_chat_steps('open snippet', (210, 180, 3.0)), "ai_seed": True, "vault_seed": True},
        "gpui": {"steps": ai_chat_steps('open snippet', (200, 186, 3.0)), "ai_settings": True, "vault_seed": True},
        "mock_llm": True,
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "ai-panel": {"electron": (0, 0, 420, 900), "gpui": (0, 0, 420, 900)},
        },
    },
})

# Scenario "sftp-dual-pane" opens the SFTP root tab with no host connected. Both apps get the same
# throwaway HOME, so the local pane lists the same directory tree on each side.
SFTP_FIXTURE = {
    "dirs": ["Documents", "Downloads", "projects"],
    "files": {
        "README.md": "fixture\n",
        "notes.txt": "sftp pixel fixture\n" * 40,
        "archive-2026-long-file-name-for-truncation-check.tar.gz": "x" * 4096,
    },
}


def make_fixture(home):
    shutil.rmtree(home, ignore_errors=True)
    for d in SFTP_FIXTURE["dirs"]:
        (home / d).mkdir(parents=True)
    for name, body in SFTP_FIXTURE["files"].items():
        (home / name).write_text(body)
    return home

QUICK_SWITCH_OPEN = [(700, 450, 1.0), ("key", "ctrl+j", 2.5)]  # focus content, Ctrl+J (default quick-switch)

PANE_ZOOM_SETUP = [
    (700, 450, 1.0),
    ("key", "ctrl+j", 2.0),
    ("key", "Down", 0.5),
    ("key", "Down", 0.5),
    ("key", "Return", 4.0),
    (700, 450, 1.0),
    ("key", "ctrl+shift+d", 2.5),
    ("key", "ctrl+j", 2.5),
]

SCENARIOS.update({
    "quick-switch-empty": {
        "size": (1400, 900),
        "electron": {"steps": QUICK_SWITCH_OPEN},
        "gpui": {"steps": QUICK_SWITCH_OPEN},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "switcher": {"electron": (364, 48, 672, 520), "gpui": (364, 48, 672, 520)},
        },
    },
    "quick-switch-filter": {
        "size": (1400, 900),
        "electron": {"steps": QUICK_SWITCH_OPEN + [("type", "bash", 1.5)]},
        "gpui": {"steps": QUICK_SWITCH_OPEN + [("type", "bash", 1.5)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "switcher": {"electron": (364, 48, 672, 520), "gpui": (364, 48, 672, 520)},
        },
    },
    "quick-switch-direct": {
        "size": (1400, 900),
        "electron": {"steps": QUICK_SWITCH_OPEN + [("type", "10.9.9.9", 1.5)]},
        "gpui": {"steps": QUICK_SWITCH_OPEN + [("type", "10.9.9.9", 1.5)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "switcher": {"electron": (364, 48, 672, 520), "gpui": (364, 48, 672, 520)},
        },
    },
    "pane-zoom-row": {
        "size": (1400, 900),
        "electron": {"steps": PANE_ZOOM_SETUP},
        "gpui": {"steps": PANE_ZOOM_SETUP},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "switcher": {"electron": (364, 48, 672, 520), "gpui": (364, 48, 672, 520)},
        },
    },
    "quick-switch-arrow": {
        "size": (1400, 900),
        "electron": {"steps": QUICK_SWITCH_OPEN + [("key", "Down", 1.0)]},
        "gpui": {"steps": QUICK_SWITCH_OPEN + [("key", "Down", 1.0)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "switcher": {"electron": (364, 48, 672, 520), "gpui": (364, 48, 672, 520)},
        },
    },
})

SCENARIOS.update({
    "notes-live-preview": {
        "size": (1400, 900),
        "electron": {"steps": [(27, 22, 3.0), (NOTES_NAV_ELECTRON[0], NOTES_NAV_ELECTRON[1], 3.0)], "note_seed": True},
        "gpui": {"steps": [(27, 22, 3.0), (NOTES_NAV_GPUI[0], NOTES_NAV_GPUI[1], 3.0)], "vault_seed": True, "note_seed": True},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "editor": {"electron": (420, 72, 980, 828), "gpui": (420, 72, 980, 828)},
            # Note header: title row + tags row + format toolbar.
            "header": {"electron": (420, 72, 980, 140), "gpui": (420, 72, 980, 140)},
        },
    },
})

for name in ("default", "body", "code", "both", "focus", "reset", "menu", "search", "family"):
    original = SCENARIOS["notes-live-preview"]
    scenario = {**original}
    for side in ("electron", "gpui"):
        steps = list(original[side]["steps"])
        if name != "default":
            steps.append((601, 144, 1.0))
            if name not in ("code", "menu", "search"):
                steps.append((798, 477, 0.5))
            if name not in ("body", "menu", "search"):
                steps.append((711, 589, 0.5))
            if name == "reset":
                steps += [(703, 477, 0.5), (711, 563, 0.5)]
            if name in ("search", "family"):
                steps += [(665, 205, 0.5), ("type", "dEjAvU", 1.0)]
            if name == "family":
                steps.append((665, 235, 0.7))
            if name not in ("menu", "search"):
                steps.append((601, 144, 1.0))
        if name == "focus":
            steps += [(619, 322, 0.5), ("key", "End", 0.5), ("type", "X", 3.0)]
        scenario[side] = {
            **original[side],
            "steps": steps,
            "note_content": "# Alpha Title\n\nNormal Body\n\n`inline_test`\n\n```bash\nprintf hello\n```\n\nAfter code\n",
        }
    SCENARIOS[f"notes-live-font-{name}"] = scenario

for name in ("mixed", "mixed-narrow"):
    original = SCENARIOS["notes-live-preview"]
    scenario = {**original}
    if name.endswith("narrow"):
        scenario.update(size=(900, 700), regions={})
    for side in ("electron", "gpui"):
        scenario[side] = {
            **original[side],
            "steps": SCENARIOS["notes-live-font-both"][side]["steps"],
        }
    SCENARIOS[f"notes-live-font-{name}"] = scenario

for name, content in QUOTE_NOTE_CONTENTS.items():
    original = SCENARIOS["notes-live-preview"]
    SCENARIOS[f"notes-live-quote-{name}"] = {
        **original,
        "electron": {**original["electron"], "note_content": content},
        "gpui": {**original["gpui"], "note_content": content},
    }

for name, steps in (
    ("rest", []),
    ("first", [(620, 185, 1.0)]),
    ("down", [(620, 185, 1.0), ("key", "Down", 1.0)]),
    ("second", [(620, 185, 1.0), (620, 274, 1.0)]),
    ("paragraph", [(620, 185, 1.0), (620, 235, 1.0)]),
):
    original = SCENARIOS["notes-live-preview"]
    SCENARIOS[f"notes-live-code-{name}"] = {
        **original,
        **{
            side: {
                **original[side],
                "note_content": "```bash\nprintf first\nprintf second\n```\n\nPlain separator text\n\n```bash\nprintf third\nprintf fourth\n```\n\nAfter\n",
                "steps": original[side]["steps"] + steps,
            }
            for side in ("electron", "gpui")
        },
    }

for name, electron_point, gpui_point in (
    ("notes-live-edit-heading", (550, 196), (550, 196)),
    ("notes-live-edit-code", (600, 330), (600, 324)),
):
    original = SCENARIOS["notes-live-preview"]
    SCENARIOS[name] = {
        **original,
        **{
            side: {
                **original[side],
                "steps": original[side]["steps"] + [
                    (point[0], point[1], 1.0), ("key", "End", 0.5),
                    ("type", " QIS52_EDIT", 4.0),
                ],
            }
            for side, point in (("electron", electron_point), ("gpui", gpui_point))
        },
    }

# Source Mode (raw Markdown editor with line numbers): opens the mode dropdown after
# Notes so the dropdown items can be located, then picks "Source Mode".
SCENARIOS["notes-source-probe"] = {
    "size": (1400, 900),
    "electron": {"steps": [(27, 22, 3.0), (NOTES_NAV_ELECTRON[0], NOTES_NAV_ELECTRON[1], 3.0), (1150, 76, 1.5)], "note_seed": True},
    "gpui": {"steps": [(27, 22, 3.0), (NOTES_NAV_GPUI[0], NOTES_NAV_GPUI[1], 3.0), (1150, 76, 1.5)], "vault_seed": True, "note_seed": True},
    "regions": {},
}

SCENARIOS["notes-source"] = {
    "size": (1400, 900),
    "electron": {"steps": [(27, 22, 3.0), (NOTES_NAV_ELECTRON[0], NOTES_NAV_ELECTRON[1], 3.0), (1150, 76, 1.5), (1174, 155, 3.0)], "note_seed": True},
    "gpui": {"steps": [(27, 22, 3.0), (NOTES_NAV_GPUI[0], NOTES_NAV_GPUI[1], 3.0), (1150, 76, 1.5), (1143, 151, 3.0)], "vault_seed": True, "note_seed": True},
    "regions": {
        "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
        "header": {"electron": (420, 72, 980, 140), "gpui": (420, 72, 980, 140)},
        "source": {"electron": (420, 200, 980, 500), "gpui": (420, 200, 980, 500)},
    },
}

# The same Source Mode note in a narrow window, where line 11 is wider than the
# editor: Electron clips it behind a horizontal scroll, so GPUI must not wrap.
_NARROW_W = 900
SCENARIOS["notes-source-narrow"] = {
    "size": (_NARROW_W, 700),
    "electron": {"steps": [(27, 22, 3.0), (NOTES_NAV_ELECTRON[0], NOTES_NAV_ELECTRON[1], 3.0), (_NARROW_W - 250, 76, 1.5), (_NARROW_W - 226, 155, 3.0)], "note_seed": True},
    "gpui": {"steps": [(27, 22, 3.0), (NOTES_NAV_GPUI[0], NOTES_NAV_GPUI[1], 3.0), (_NARROW_W - 250, 76, 1.5), (_NARROW_W - 257, 151, 3.0)], "vault_seed": True, "note_seed": True},
    "regions": {
        "window": {"electron": (0, 0, _NARROW_W, 700), "gpui": (0, 0, _NARROW_W, 700)},
        "source": {"electron": (420, 200, _NARROW_W - 420, 400), "gpui": (420, 200, _NARROW_W - 420, 400)},
    },
}

for source in ("notes-source", "notes-source-narrow"):
    original = SCENARIOS[source]
    width = original["size"][0]
    for action in ("edit", "scroll"):
        scenario = {**original}
        for side in ("electron", "gpui"):
            params = original[side]
            steps = params["steps"] + [(601, 144, 1.0)]
            steps += [(798, 477, 0.5), (711, 589, 0.5)]
            steps += [(601, 144, 0.5), (614, 356, 0.5)]
            if action == "scroll":
                params = {**params, "note_content": "# Edge Rollback\n" + "\n".join(
                    f"row {i:03} abc123" for i in range(2, 106)
                )}
                steps += [("key", "ctrl+End", 1.0), (615, 356, 0.5)]
            steps += [("key", "End", 0.4), ("type", " ROWTEST", 3.5)]
            if action == "edit":
                x = width - (226 if side == "electron" else 257)
                steps += [(width - 250, 76, 0.7), (x, 117, 1.5)] + original[side]["steps"][-2:]
            scenario[side] = {**params, "steps": steps}
        SCENARIOS[f"{source}-{action}"] = scenario

for source, name in (("ai-sidebar-full", "ai-sidebar-after-notes"),
                     ("ai-artifact-chat", "ai-artifact-after-notes")):
    original = SCENARIOS[source]
    SCENARIOS[name] = {
        **original,
        "gpui": {
            **original["gpui"],
            "note_seed": True,
            "vault_seed": True,
            "steps": [(27, 22, 3.0), (NOTES_NAV_GPUI[0], NOTES_NAV_GPUI[1], 3.0),
                      (68, 130, 3.0)] + original["gpui"]["steps"],
        },
    }

ISOLATION_FORBIDDEN = ("/root/.local", "/root/.config")


def isolation_env(out, side, data_home=None):
    """Absolute, independent HOME / XDG_* test paths for one side, with a printed precheck.

    The run aborts before launch when any path is not absolute, is not under --out, or falls
    under the real user profile (/root/.local, /root/.config)."""
    root = (out / f"iso-{side}").resolve()
    shutil.rmtree(root, ignore_errors=True)
    paths = {
        "HOME": root / "home",
        "XDG_DATA_HOME": Path(data_home).resolve() if data_home else root / "data",
        "XDG_CONFIG_HOME": root / "config",
        "XDG_CACHE_HOME": root / "cache",
    }
    for path in paths.values():
        path.mkdir(parents=True, exist_ok=True)
    env = {name: str(path) for name, path in paths.items()}
    ok = True
    for name, path in paths.items():
        absolute = path.is_absolute()
        under_out = str(path).startswith(str(out) + "/")
        outside_user_profile = not any(str(path).startswith(bad) for bad in ISOLATION_FORBIDDEN)
        print(f"[isolation] {side} {name}={path} absolute={absolute} under_out={under_out} "
              f"outside_user_profile={outside_user_profile}")
        ok = ok and absolute and under_out and outside_user_profile
    if not ok:
        sys.exit("isolation precheck failed; aborting before launch")
    return env


# QIS-27 region 1-4 real-window checks. Isolated test environment, no user data, no network hosts.
QIS27_ELECTRON_ARGS = ["--password-store=basic"]
QIS27_TOAST_CLOSE = (1360, 781)  # Electron "Credential Protection Unavailable" toast close button
SCENARIOS.update({
    "qis27-known-hosts": {
        "size": (1400, 900), "isolated_env": True,
        "electron": {"steps": [(27, 22, 3.0), (90, 394, 3.0), (*QIS27_TOAST_CLOSE, 1.5)], "args": QIS27_ELECTRON_ARGS},
        "gpui": {"steps": [(27, 22, 3.0), (90, 394, 3.0)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "header": {"electron": (200, 36, 1200, 80), "gpui": (200, 36, 1200, 80)},
            "subtabs": {"electron": (545, 40, 330, 50), "gpui": (542, 40, 330, 50)},
        },
    },
    "qis27-port-forwarding": {
        "size": (1400, 900), "isolated_env": True,
        "electron": {"steps": [(27, 22, 3.0), (100, 262, 3.0), (*QIS27_TOAST_CLOSE, 1.5)], "args": QIS27_ELECTRON_ARGS},
        "gpui": {"steps": [(27, 22, 3.0), (100, 262, 3.0)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "header": {"electron": (200, 36, 1200, 80), "gpui": (200, 36, 1200, 80)},
        },
    },
})

QIS27_SETTINGS_WINDOW = "netcatty Settings"  # Electron opens Settings in its own window
QIS27_SETTINGS_SIZE = (980, 720)
SCENARIOS.update({
    "qis27-port-forwarding-wizard": {
        "size": (1400, 900), "isolated_env": True,
        "electron": {"steps": [(27, 22, 3.0), (100, 262, 3.0), (*QIS27_TOAST_CLOSE, 1.5), (300, 62, 2.5),
                               (325, 128, 3.0)], "args": QIS27_ELECTRON_ARGS},
        "gpui": {"steps": [(27, 22, 3.0), (100, 262, 3.0), (300, 65, 2.0), (350, 130, 3.0)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "drawer": {"electron": (1032, 36, 368, 864), "gpui": (1032, 36, 368, 864)},
            "type-segment": {"electron": (1048, 140, 327, 46), "gpui": (1048, 140, 327, 46)},
        },
    },
    "qis27-serial-modal": {
        "size": (1400, 900), "isolated_env": True,
        "electron": {"steps": [(27, 22, 3.0), (*QIS27_TOAST_CLOSE, 1.5), (1335, 65, 3.0)], "args": QIS27_ELECTRON_ARGS},
        "gpui": {"steps": [(27, 22, 3.0), (1330, 65, 3.0)]},
        "regions": {
            "window": {"electron": (0, 0, 1400, 900), "gpui": (0, 0, 1400, 900)},
            "modal": {"electron": (400, 150, 600, 600), "gpui": (400, 150, 600, 600)},
        },
    },
})

# Settings pages: Electron opens Settings in its own 980x720 window, GPUI draws it inside the main
# window, so the settings scenarios compare same-size crops placed on each side's own coordinates.
QIS27_SETTINGS_NAV = {"plugins": (75, 176), "appearance": (75, 217)}
QIS27_SETTINGS_NAV_GPUI = {"plugins": (390, 316), "appearance": (390, 356)}


def qis27_settings_steps(side, page):
    if side == "electron":
        return [(27, 22, 3.0), (60, 862, 3.0), ("window", QIS27_SETTINGS_WINDOW, 3.0),
                (*QIS27_SETTINGS_NAV[page], 3.0)]
    return [(27, 22, 3.0), (60, 862, 3.0), (*QIS27_SETTINGS_NAV_GPUI[page], 3.0)]


SCENARIOS.update({
    "qis27-plugins-landing": {
        "size": (1400, 900), "isolated_env": True,
        "electron": {"steps": qis27_settings_steps("electron", "plugins"), "args": QIS27_ELECTRON_ARGS,
                     "window_size": QIS27_SETTINGS_SIZE},
        "gpui": {"steps": qis27_settings_steps("gpui", "plugins")},
        "regions": {
            "manager-card": {"electron": (252, 127, 700, 62), "gpui": (560, 267, 700, 62)},
        },
    },
    "qis27-appearance-theme": {
        "size": (1400, 900), "isolated_env": True,
        "electron": {"steps": qis27_settings_steps("electron", "appearance"), "args": QIS27_ELECTRON_ARGS,
                     "window_size": QIS27_SETTINGS_SIZE},
        "gpui": {"steps": qis27_settings_steps("gpui", "appearance")},
        "regions": {
            "theme-control": {"electron": (702, 452, 226, 30), "gpui": (1007, 692, 226, 30)},
        },
    },
})

ELECTRON_DEBUG_PORT = int(os.environ.get("NETCATTY_PC_ELECTRON_PORT", "9229"))
PARK_X, PARK_Y = 700, 450  # pointer parked on blank content so no hover tooltip is captured
DISPLAY_SIZE = "1600x1000x24"
READY_TIMEOUT = 90.0
STABLE_ATTEMPTS = 4


def run(cmd, **kwargs):
    return subprocess.run(cmd, check=False, capture_output=True, text=True, **kwargs)


def need(tools):
    missing = [t for t in tools if shutil.which(t) is None]
    if missing:
        sys.exit(f"missing tools: {', '.join(missing)} (apt install xvfb xdotool x11-apps x11-utils imagemagick)")


def free_display():
    for n in range(90, 200):
        if not Path(f"/tmp/.X11-unix/X{n}").exists() and not Path(f"/tmp/.X{n}-lock").exists():
            return f":{n}"
    sys.exit("no free X display number")


class Session:
    """One Xvfb display plus the child processes started on it."""

    def __init__(self):
        self.display = free_display()
        self.env = {**os.environ, "DISPLAY": self.display}
        self.env.pop("WAYLAND_DISPLAY", None)
        self.procs = []
        self.xvfb = subprocess.Popen(
            ["Xvfb", self.display, "-screen", "0", DISPLAY_SIZE, "-nolisten", "tcp"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True,
        )
        deadline = time.time() + 15
        while time.time() < deadline:
            if run(["xdotool", "getdisplaygeometry"], env=self.env).returncode == 0:
                return
            time.sleep(0.2)
        sys.exit(f"Xvfb {self.display} did not start")

    def launch(self, cmd, cwd, env_extra, log_path):
        env = {**self.env, **env_extra}
        env.pop("ELECTRON_RUN_AS_NODE", None)
        log = open(log_path, "w")
        proc = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT,
                                start_new_session=True)
        self.procs.append(proc)
        return proc

    def close(self):
        for proc in self.procs:
            kill_group(proc)
        kill_group(self.xvfb)


def kill_group(proc):
    if proc.poll() is not None:
        return
    try:
        os.killpg(proc.pid, 15)
        proc.wait(timeout=10)
    except (ProcessLookupError, subprocess.TimeoutExpired):
        try:
            os.killpg(proc.pid, 9)
        except ProcessLookupError:
            pass


def find_main_window(session, pid):
    """Largest visible X window owned by pid, as (wid, width, height)."""
    out = run(["xdotool", "search", "--onlyvisible", "--pid", str(pid)], env=session.env).stdout.split()
    best = None
    for wid in out:
        geo = run(["xdotool", "getwindowgeometry", wid], env=session.env).stdout
        m = re.search(r"Geometry: (\d+)x(\d+)", geo)
        if not m:
            continue
        w, h = int(m.group(1)), int(m.group(2))
        if best is None or w * h > best[1] * best[2]:
            best = (wid, w, h)
    return best


def wait_for_window(session, proc, min_size):
    deadline = time.time() + READY_TIMEOUT
    while time.time() < deadline:
        if proc.poll() is not None:
            sys.exit(f"app exited early with code {proc.returncode}")
        win = find_main_window(session, proc.pid)
        if win and win[1] >= min_size[0] and win[2] >= min_size[1]:
            return win[0]
        time.sleep(0.5)
    sys.exit("timed out waiting for the app window")


def capture(session, wid, out_png, size):
    xwd = subprocess.run(["xwd", "-id", wid, "-silent"], env=session.env, capture_output=True, check=False)
    if xwd.returncode != 0 or not xwd.stdout:
        sys.exit(f"xwd failed for window {wid}: {xwd.stderr.decode(errors='replace')}")
    conv = subprocess.run(["convert", "xwd:-", f"png:{out_png}"], input=xwd.stdout, capture_output=True, check=False)
    if conv.returncode != 0:
        sys.exit(f"convert failed: {conv.stderr.decode(errors='replace')}")
    dims = run(["identify", "-format", "%wx%h", str(out_png)]).stdout.strip()
    if dims != f"{size[0]}x{size[1]}":
        sys.exit(f"{out_png}: captured {dims}, expected {size[0]}x{size[1]}")


def stable_capture(session, wid, out_png, size):
    """Capture until two consecutive captures are byte-identical in pixels (animations settled)."""
    prev = None
    for attempt in range(STABLE_ATTEMPTS):
        capture(session, wid, out_png, size)
        cur = Path(out_png).read_bytes()
        if prev is not None and cur == prev:
            return attempt + 1, True
        prev = cur
        time.sleep(1.0)
    return STABLE_ATTEMPTS, False


ELECTRON_THEME_SEED = """
const port = process.argv[1];
const deadline = Date.now() + 30000;
(async () => {
  let page;
  while (!page) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      page = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
    } catch (_) {}
    if (!page) {
      if (Date.now() > deadline) throw new Error('no Electron page target');
      await new Promise((r) => setTimeout(r, 300));
    }
  }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  const expression = "localStorage.setItem('netcatty_theme_v1','dark');"
    + "localStorage.setItem('netcatty_ui_theme_dark_v1','midnight');location.reload();";
  const reply = new Promise((resolve) => { ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id === 1) resolve(m); }; });
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression } }));
  const m = await reply;
  ws.close();
  if (m.result && m.result.exceptionDetails) throw new Error(JSON.stringify(m.result.exceptionDetails));
})().catch((e) => { console.error(e); process.exit(1); });
"""


def gpui_vault_seed(notes=None):
    empty = {key: [] for key in ("keys", "identities", "proxyProfiles", "snippetPackages", "customGroups", "noteGroups", "groupConfigs", "portForwardingRules", "knownHosts", "remoteDesktopCerts")}
    payload = dict(empty, hosts=[AI_VAULT_SEED_HOST], snippets=AI_VAULT_SEED_SNIPPETS, notes=notes or [AI_VAULT_SEED_NOTE], syncedAt=0)
    return {"schemaVersion": 1, "payload": payload, "connectionLogs": [], "shellHistory": [], "completionHistory": [], "completionSeededHosts": [], "completionHistoryCleared": False}


def notes_for_scenario(side):
    content = side.get("note_content")
    return [{**note, "content": content} for note in LIVE_NOTE_SEED] if content is not None else LIVE_NOTE_SEED


def isolated_env(root, profile_root):
    """Absolute HOME / XDG_* paths for one app, all inside `root`."""
    root = Path(root).resolve()
    env = {
        "HOME": str(root / "home"),
        "XDG_DATA_HOME": str(root / "xdg-data"),
        "XDG_CONFIG_HOME": str(root / "xdg-config"),
        "XDG_CACHE_HOME": str(root / "xdg-cache"),
    }
    for path in env.values():
        Path(path).mkdir(parents=True, exist_ok=True)
    return env, Path(profile_root).resolve()


def preflight(label, env, profile_root, containment=True):
    """Print the launch environment and refuse to run against a personal profile root."""
    print(f"preflight[{label}] " + " ".join(f"{k}={v}" for k, v in sorted(env.items())))
    print(f"preflight[{label}] profile_root={profile_root}")
    real = str(profile_root)
    for forbidden in ("/root/.local", "/root/.config", "/root/.cache"):
        if real == forbidden or real.startswith(forbidden + "/"):
            sys.exit(f"preflight[{label}] profile root {real} falls under {forbidden}; aborting")
    if containment and not real.startswith(str(Path(env["XDG_DATA_HOME"]).resolve())):
        sys.exit(f"preflight[{label}] profile root {real} is outside XDG_DATA_HOME {env['XDG_DATA_HOME']}")
    print(f"preflight[{label}] ok")


def mock_already_listening():
    import socket
    try:
        with socket.create_connection(("127.0.0.1", AI_MOCK_PORT), timeout=1):
            return True
    except OSError:
        return False


def start_mock(out):
    if mock_already_listening():
        return None
    pid_file = out / "mock-llm.pid"
    log = open(out / "mock-llm.log", "w")
    proc = subprocess.Popen([sys.executable, str(MOCK_LLM_SERVER), str(AI_MOCK_PORT)], stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    pid_file.write_text(str(proc.pid))
    time.sleep(1.0)
    return proc


def stop_mock(out, proc):
    if proc is None:
        return
    kill_group(proc)
    pid_file = out / "mock-llm.pid"
    if pid_file.exists() and pid_file.read_text().strip() == str(proc.pid):
        pid_file.unlink()


def seed_electron_ai(port, vault_seed=False):
    items = {
        "netcatty_ai_providers_v1": json.dumps([AI_MOCK_PROVIDER_ELECTRON]),
        "netcatty_ai_active_provider_v1": AI_MOCK_PROVIDER_ELECTRON["id"],
        "netcatty_ai_active_model_v1": AI_MOCK_PROVIDER_ELECTRON["defaultModel"],
        "netcatty_ai_permission_mode_v1": "auto",
    }
    if vault_seed:
        items["netcatty_hosts_v1"] = json.dumps([AI_VAULT_SEED_HOST])
        items["netcatty_notes_v1"] = json.dumps([AI_VAULT_SEED_NOTE])
    subprocess.run(["node", "-e", ELECTRON_AI_SEED, str(port), json.dumps(items)], check=True, timeout=90)


def seed_electron_notes(port, notes):
    subprocess.run(["node", "-e", ELECTRON_AI_SEED, str(port), json.dumps({"netcatty_notes_v1": json.dumps(notes)})], check=True, timeout=90)


def seed_electron_dark(port):
    subprocess.run(["node", "-e", ELECTRON_THEME_SEED, str(port)], check=True, timeout=90)


def find_named_window(session, pid, name):
    """Visible X window owned by pid whose title is exactly name."""
    for candidate in run(["xdotool", "search", "--onlyvisible", "--pid", str(pid)], env=session.env).stdout.split():
        if run(["xdotool", "getwindowname", candidate], env=session.env).stdout.strip() == name:
            return candidate
    return None


def drive(session, wid, steps, size, pid=None, window_size=None):
    """Drive the window to a visible state and return the window to capture.

    A step ("window", name, wait) switches the target to the window titled `name` (owned by
    `pid`), moves it to (0,0) and sizes it to `window_size` or `size`; later steps are relative
    to that window."""
    run(["xdotool", "windowmove", wid, "0", "0"], env=session.env)
    run(["xdotool", "windowsize", wid, str(size[0]), str(size[1])], env=session.env)
    time.sleep(1.5)
    for step in steps:
        x, y, wait, *op = step
        op = op[0] if op else "click"
        if x == "window":
            target = find_named_window(session, pid, y) if pid is not None else None
            if target is None:
                sys.exit(f"window {y!r} was not found")
            wid = target
            w, h = window_size or size
            run(["xdotool", "windowmove", wid, "0", "0"], env=session.env)
            run(["xdotool", "windowsize", wid, str(w), str(h)], env=session.env)
            time.sleep(wait)
        elif x == "key":
            run(["xdotool", "key", "--clearmodifiers", y], env=session.env)
        elif x == "type":
            run(["xdotool", "type", "--delay", "60", y], env=session.env)
        elif op == "dbl":
            run(["xdotool", "mousemove", "--window", wid, str(x), str(y), "click", "--repeat", "2", "--delay", "120", "1"], env=session.env)
        elif op == "right":
            run(["xdotool", "mousemove", "--window", wid, str(x), str(y), "click", "3"], env=session.env)
        elif op in ("ctrl", "shift"):
            run(["xdotool", "mousemove", "--window", wid, str(x), str(y)], env=session.env)
            run(["xdotool", "keydown", op, "click", "1", "keyup", op], env=session.env)
        else:
            run(["xdotool", "mousemove", "--window", wid, str(x), str(y), "click", "1"], env=session.env)
        time.sleep(wait)
    run(["xdotool", "mousemove", "--window", wid, str(PARK_X), str(PARK_Y)], env=session.env)
    time.sleep(1.5)
    return wid


def pixel_stats(left, right, diff_png, total):
    ae = run(["compare", "-metric", "AE", "-fuzz", "0", str(left), str(right), str(diff_png)])
    ae_count = int(float(ae.stderr.strip().split()[0])) if ae.stderr.strip() else 0
    rmse = run(["compare", "-metric", "RMSE", str(left), str(right), "null:"])
    m = re.search(r"\(([0-9.eE+-]+)\)", rmse.stderr)
    bbox = None
    if ae_count:
        bbox = run([
            "convert", str(left), str(right), "-compose", "difference", "-composite",
            "-threshold", "0", "-format", "%@", "info:",
        ]).stdout.strip() or None
    return {
        "total_pixels": total,
        "differing_pixels": ae_count,
        "differing_percent": round(100.0 * ae_count / total, 4),
        "rmse_normalized": float(m.group(1)) if m else None,
        "differing_bbox_wxh_xy": bbox,
        "identical": ae_count == 0,
    }


def image_size(png):
    m = re.match(r"(\d+)x(\d+)", run(["identify", "-format", "%wx%h", str(png)]).stdout.strip())
    return (int(m.group(1)), int(m.group(2))) if m else None


def compare(electron_png, gpui_png, out_dir, size, regions):
    e_size, g_size = image_size(electron_png), image_size(gpui_png)
    result = {"width": size[0], "height": size[1],
              "electron_capture": list(e_size or []), "gpui_capture": list(g_size or [])}
    run(["convert", str(electron_png), str(gpui_png), "+append", str(out_dir / "side-by-side.png")])
    if e_size and e_size == g_size:
        result.update(pixel_stats(electron_png, gpui_png, out_dir / "diff.png", e_size[0] * e_size[1]))
    else:
        result.update({"differing_pixels": None, "differing_percent": None, "rmse_normalized": None,
                       "differing_bbox_wxh_xy": None, "identical": None,
                       "skipped": "captures differ in size; compare the regions"})
    result["regions"] = {}
    for name, boxes in regions.items():
        e_box, g_box = boxes["electron"], boxes["gpui"]
        e_crop, g_crop = out_dir / f"electron-{name}.png", out_dir / f"gpui-{name}.png"
        for src, dst, box in ((electron_png, e_crop, e_box), (gpui_png, g_crop, g_box)):
            x, y, w, h = box
            run(["convert", str(src), "-crop", f"{w}x{h}+{x}+{y}", "+repage", str(dst)])
        if image_size(e_crop) != image_size(g_crop):
            result["regions"][name] = {"electron_box": list(e_box), "gpui_box": list(g_box),
                                       "skipped": "crop falls outside a capture"}
            continue
        result["regions"][name] = {
            "electron_box": list(e_box),
            "gpui_box": list(g_box),
            **pixel_stats(e_crop, g_crop, out_dir / f"diff-{name}.png", e_box[2] * e_box[3]),
        }
    return result


def git_info(root):
    sha = run(["git", "-C", str(root), "rev-parse", "HEAD"]).stdout.strip() or None
    return sha


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--scenario", required=True, choices=sorted(SCENARIOS))
    p.add_argument("--electron-root", required=True, type=Path)
    p.add_argument("--gpui-root", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--gpui-bin", type=Path, help="defaults to <gpui-root>/target/debug/netcatty-gpui")
    p.add_argument("--isolated-env", action="store_true",
                   help="set HOME, XDG_DATA_HOME, XDG_CONFIG_HOME and XDG_CACHE_HOME to independent paths "
                        "under --out for both apps, print the precheck, and abort when it fails")
    p.add_argument("--skip-electron", action="store_true", help="reuse electron.png from --out")
    p.add_argument("--skip-gpui", action="store_true", help="reuse gpui.png from --out")
    p.add_argument("--theme", choices=["light", "dark"], default="light",
                   help="dark sets both apps to their dark theme (Electron via CDP localStorage, GPUI via settings.json)")
    args = p.parse_args()

    need(["Xvfb", "xdotool", "xwd", "xwininfo", "convert", "compare", "identify"])
    scenario = SCENARIOS[args.scenario]
    size = scenario["size"]
    electron_root = args.electron_root.resolve()
    gpui_root = args.gpui_root.resolve()
    gpui_bin = (args.gpui_bin or gpui_root / "target/debug/netcatty-gpui").resolve()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)

    electron_bin = electron_root / "node_modules/electron/dist/electron"
    if not args.skip_electron:
        if not electron_bin.exists() or not (electron_root / "dist/index.html").exists():
            sys.exit(f"Electron build missing under {electron_root}: run npm ci, npm run build, npm run build:preload")
    if not args.skip_gpui and not gpui_bin.exists():
        sys.exit(f"GPUI binary missing: {gpui_bin} (run cargo +1.100.1 build -p netcatty-gpui --locked)")

    report = {
        "scenario": args.scenario,
        "generated_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "electron_root": str(electron_root),
        "electron_sha": git_info(electron_root),
        "gpui_root": str(gpui_root),
        "gpui_sha": git_info(gpui_root),
        "gpui_bin": str(gpui_bin),
        "stable_captures": {},
    }

    home_envs = {}
    if scenario.get("home_fixture"):
        # One identical fixture per side: each app writes its own dot-directories into HOME.
        for side in ("electron", "gpui"):
            home_envs[side] = {"HOME": str(make_fixture(out / f"home-{side}"))}

    iso_envs = {}
    if args.isolated_env or scenario.get("isolated_env"):
        iso_envs["electron"] = isolation_env(out, "electron")
        iso_envs["gpui"] = isolation_env(out, "gpui", data_home=out / "profile-gpui")
        udir = (out / "profile-electron").resolve()
        udir_ok = udir.is_absolute() and not any(str(udir).startswith(bad) for bad in ISOLATION_FORBIDDEN)
        print(f"[isolation] electron --user-data-dir={udir} absolute={udir.is_absolute()} "
              f"outside_user_profile={udir_ok}")
        if not udir_ok:
            sys.exit("isolation precheck failed; aborting before launch")

    session = Session()
    mock_proc = start_mock(out) if scenario.get("mock_llm") else None
    try:
        if not args.skip_electron:
            profile = out / "profile-electron"
            shutil.rmtree(profile, ignore_errors=True)
            needs_cdp = args.theme == "dark" or any(scenario["electron"].get(k) for k in ("ai_seed", "note_seed"))
            electron_args = [f"--remote-debugging-port={ELECTRON_DEBUG_PORT}"] if needs_cdp else []
            electron_env, electron_profile_root = isolated_env(profile, profile)
            preflight("electron", electron_env, electron_profile_root, containment=False)
            proc = session.launch(
                [str(electron_bin), "--no-sandbox", "--disable-gpu", f"--user-data-dir={profile}",
                 *electron_args, *scenario["electron"].get("args", []), "."],
                cwd=electron_root,
                env_extra={**electron_env, **home_envs.get("electron", {}), **iso_envs.get("electron", {})},
                log_path=out / "electron.log",
            )
            wid = wait_for_window(session, proc, (800, 520))
            if args.theme == "dark":
                seed_electron_dark(ELECTRON_DEBUG_PORT)
                time.sleep(4.0)
            if scenario["electron"].get("note_seed"):
                seed_electron_notes(ELECTRON_DEBUG_PORT, notes_for_scenario(scenario["electron"]))
                time.sleep(4.0)
            if scenario["electron"].get("ai_seed"):
                seed_electron_ai(ELECTRON_DEBUG_PORT, scenario["electron"].get("vault_seed", False))
                time.sleep(4.0)
            wid = drive(session, wid, scenario["electron"]["steps"], size, pid=proc.pid,
                        window_size=scenario["electron"].get("window_size"))
            n, ok = stable_capture(session, wid, out / "electron.png",
                                   scenario["electron"].get("window_size", size))
            report["stable_captures"]["electron"] = {"attempts": n, "settled": ok}
            kill_group(proc)
            session.procs.remove(proc)
            time.sleep(1.0)

        if not args.skip_gpui:
            data = out / "profile-gpui"
            shutil.rmtree(data, ignore_errors=True)
            data.mkdir(parents=True)
            gpui_env, _ = isolated_env(data, data / "xdg-data" / "netcatty-gpui")
            # `--isolated-env` (or a scenario's `isolated_env`) may point XDG_DATA_HOME
            # elsewhere inside --out; the profile root follows the effective value.
            gpui_env = {**gpui_env, **iso_envs.get("gpui", {})}
            profile_root = Path(gpui_env["XDG_DATA_HOME"]).resolve() / "netcatty-gpui"
            profile_root.mkdir(parents=True, exist_ok=True)
            preflight("gpui", gpui_env, profile_root)
            if args.theme == "dark":
                settings = {"theme": "dark"}
                if scenario["gpui"].get("ai_settings"):
                    settings["ai"] = {
                        "providers": [AI_MOCK_PROVIDER],
                        "activeProviderId": AI_MOCK_PROVIDER["id"],
                        "activeModelId": AI_MOCK_PROVIDER["defaultModel"],
                        "globalPermissionMode": "auto",
                    }
                (profile_root / "settings.json").write_text(json.dumps({"settings": settings}))
            if scenario["gpui"].get("vault_seed") or scenario["gpui"].get("note_seed"):
                notes = notes_for_scenario(scenario["gpui"]) if scenario["gpui"].get("note_seed") else None
                (profile_root / "vault.json").write_text(json.dumps(gpui_vault_seed(notes)))
            proc = session.launch(
                [str(gpui_bin)], cwd=gpui_root,
                env_extra={**gpui_env, **home_envs.get("gpui", {}), **iso_envs.get("gpui", {})},
                log_path=out / "gpui.log",
            )
            wid = wait_for_window(session, proc, (800, 520))
            wid = drive(session, wid, scenario["gpui"]["steps"], size, pid=proc.pid,
                        window_size=scenario["gpui"].get("window_size"))
            n, ok = stable_capture(session, wid, out / "gpui.png",
                                   scenario["gpui"].get("window_size", size))
            report["stable_captures"]["gpui"] = {"attempts": n, "settled": ok}
            kill_group(proc)
            session.procs.remove(proc)
    finally:
        session.close()
        stop_mock(out, mock_proc)

    e_png, g_png = out / "electron.png", out / "gpui.png"
    if not (e_png.exists() and g_png.exists()):
        sys.exit("both electron.png and gpui.png are required for the comparison")
    report["comparison"] = compare(e_png, g_png, out, size, scenario.get("regions", {}))
    (out / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    c = report["comparison"]
    print(f"scenario={args.scenario} size={size[0]}x{size[1]} differing_pixels={c['differing_pixels']} "
          f"({c['differing_percent']}%) rmse={c['rmse_normalized']} bbox={c['differing_bbox_wxh_xy']}")
    for name, r in c["regions"].items():
        print(f"region={name} differing_pixels={r.get('differing_pixels')} ({r.get('differing_percent')}%) "
              f"rmse={r.get('rmse_normalized')} bbox={r.get('differing_bbox_wxh_xy')}"
              + (f" skipped={r['skipped']}" if r.get("skipped") else ""))
    print(f"outputs: {out}")


if __name__ == "__main__":
    main()
