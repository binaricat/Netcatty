#!/usr/bin/env node
/**
 * Captures the supplemental official Electron Netcatty ground-truth baselines for `/plan`:
 *   1. New Host Aside Panel (top, mid, bottom) — Light + Dark
 *   2. Catty AI Side Panel (empty + populated chat with thinking/tool call/markdown) — Light + Dark
 *   3. All 9 Settings Tabs (Application..System) — Light + Dark
 *   4. TopTabs Overflow (7 open tabs at 1280px width) — Light + Dark
 *
 * Uses isolated --user-data-dir=/tmp/netcatty-baseline-full (live user data untouched).
 */
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const ELECTRON_REPO = process.env.NETCATTY_ELECTRON_ROOT;
const GPUI_REPO = process.cwd();
const OUT_DIR = path.join(GPUI_REPO, "evidence/baseline-full");
const SETTINGS_DIR = path.join(OUT_DIR, "electron-settings-all-tabs");
const VISUAL_SH = path.join(GPUI_REPO, "scripts/visual-compare.sh");
const PROFILE_DIR = "/tmp/netcatty-baseline-full";
const CDP_PORT = 9232;

fs.mkdirSync(OUT_DIR, { recursive: true });
fs.mkdirSync(SETTINGS_DIR, { recursive: true });
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
fs.mkdirSync(PROFILE_DIR, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function fetchTargets() {
  const res = await fetch(`http://127.0.0.1:${CDP_PORT}/json`);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

async function waitForTarget(predicate, timeoutMs = 25000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const targets = await fetchTargets();
      const found = targets.find(predicate);
      if (found) return found;
    } catch {}
    await sleep(250);
  }
  throw new Error("Timed out waiting for CDP target");
}

class CDPClient {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.nextId = 1;
    this.pending = new Map();
  }
  async connect() {
    this.ws = new WebSocket(this.wsUrl);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve, { once: true });
      this.ws.addEventListener("error", reject, { once: true });
    });
    this.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(ev.data.toString());
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message || JSON.stringify(msg.error)));
        else resolve(msg.result);
      }
    });
  }
  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async eval(expression) {
    const res = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error(JSON.stringify(res.exceptionDetails));
    }
    return res.result?.value;
  }
  close() {
    try { this.ws?.close(); } catch {}
  }
}

function getElectronPid() {
  const out = execFileSync(VISUAL_SH, ["list", "--owner", "Electron"], { encoding: "utf8" });
  const wins = JSON.parse(out);
  return wins[0]?.pid || null;
}

function snapWindow(pid, outPath, index = 0) {
  const out = execFileSync(VISUAL_SH, ["snap", "--pid", String(pid), "--index", String(index), "--out", outPath], {
    encoding: "utf8",
  }).trim();
  console.log("[snap]", path.basename(outPath), "->", out);
}

const SEED_AI_SESSION = [
  {
    id: "ai-sess-baseline-1",
    title: "Diagnose Nginx upstream latency",
    agentId: "catty",
    scope: { type: "global" },
    messages: [
      {
        id: "m-1",
        role: "user",
        content: "Nginx upstream latency spiked on edge-proxy. Check active workers and reload cleanly if safe.",
        timestamp: 1733300000000,
      },
      {
        id: "m-2",
        role: "assistant",
        thinking: "First inspect active nginx worker connections and validate configuration syntax before reloading.",
        thinkingDurationMs: 1420,
        toolCalls: [
          {
            id: "tc-1",
            name: "terminal_execute",
            arguments: { command: "sudo nginx -t && ss -s" },
          },
        ],
        toolResults: [
          {
            toolCallId: "tc-1",
            toolName: "terminal_execute",
            content: "nginx: the configuration file /etc/nginx/nginx.conf syntax is ok\nTCP: 1024 (estab 840)",
            isError: false,
          },
        ],
        content:
          "I inspected `/etc/nginx/nginx.conf` and socket stats.\n\n- Configuration syntax is valid (`nginx -t` passed)\n- Worker connections are capped at **1024** (`840` active)\n\n```bash\nsudo systemctl reload nginx\n```\n\nReady to reload cleanly with zero dropped sockets.",
        timestamp: 1733300004000,
        model: "gpt-5.4-mini",
        providerId: "openai",
        usage: { inputTokens: 1240, outputTokens: 186, totalTokens: 1426 },
      },
    ],
    createdAt: 1733300000000,
    updatedAt: 1733300004000,
  },
];

async function captureTheme(cdp, pid, themeMode, suffix) {
  console.log(`\n=== Capturing Plan Baselines: ${themeMode} (${suffix || "light"}) ===`);
  await cdp.eval(`(() => {
    localStorage.setItem('netcatty_theme_v1', ${JSON.stringify(themeMode)});
    localStorage.setItem('netcatty_ui_theme_light_v1', 'snow');
    localStorage.setItem('netcatty_ui_theme_dark_v1', 'midnight');
    localStorage.setItem('netcatty_ai_sessions_v1', '[]');
    localStorage.removeItem('netcatty_ai_active_session_map_v1');
    location.reload();
  })()`);
  await sleep(1700);

  execFileSync(VISUAL_SH, ["resize", "--pid", String(pid), "--width", "1280", "--height", "800", "--x", "120", "--y", "60"]);
  await sleep(400);

  // Ensure Vaults -> Hosts
  execFileSync(VISUAL_SH, ["click", "211", "82"]);
  await sleep(400);

  // 1. New Host Aside Panel (top, mid, bottom) — make sure Hosts page is active first!
  await cdp.eval(`(() => {
    const hostsBtn = Array.from(document.querySelectorAll('button, a, div')).find((b) => (b.innerText || '').trim() === 'Hosts' && b.getBoundingClientRect().left < 200);
    if (hostsBtn) hostsBtn.click();
  })()`);
  await sleep(350);
  const openedAside = await cdp.eval(`(() => {
    const btn = Array.from(document.querySelectorAll('button')).find((b) => (b.innerText || '').trim().includes('New Host'));
    if (btn) { btn.click(); return true; }
    return false;
  })()`);
  console.log("[open New Host aside]", openedAside);
  await sleep(650);
  snapWindow(pid, path.join(OUT_DIR, `electron-new-host-aside-top${suffix}.png`));

  // Scroll aside ScrollArea viewport to mid (~45%) and bottom (100%)
  await cdp.eval(`(() => {
    const viewports = Array.from(document.querySelectorAll('[data-radix-scroll-area-viewport], [class*="overflow-y-auto"]'))
      .filter((el) => el.getBoundingClientRect().left > 700 && el.scrollHeight > el.clientHeight + 50);
    const vp = viewports[0];
    if (vp) vp.scrollTop = Math.round((vp.scrollHeight - vp.clientHeight) * 0.48);
    return vp ? { scrollTop: vp.scrollTop, scrollHeight: vp.scrollHeight, clientHeight: vp.clientHeight } : null;
  })()`);
  await sleep(350);
  snapWindow(pid, path.join(OUT_DIR, `electron-new-host-aside-mid${suffix}.png`));

  await cdp.eval(`(() => {
    const viewports = Array.from(document.querySelectorAll('[data-radix-scroll-area-viewport], [class*="overflow-y-auto"]'))
      .filter((el) => el.getBoundingClientRect().left > 700 && el.scrollHeight > el.clientHeight + 50);
    const vp = viewports[0];
    if (vp) vp.scrollTop = vp.scrollHeight;
  })()`);
  await sleep(350);
  snapWindow(pid, path.join(OUT_DIR, `electron-new-host-aside-bottom${suffix}.png`));

  // Close New Host aside
  await cdp.eval(`(() => {
    const closeBtn = Array.from(document.querySelectorAll('button')).find((b) => {
      const r = b.getBoundingClientRect();
      return r.left > 1200 && r.top > 36 && r.top < 110 && r.width <= 40;
    });
    if (closeBtn) closeBtn.click();
  })()`);
  await sleep(350);

  // 2. Catty AI Side Panel — MUST open a Terminal tab first so AI button is enabled!
  await cdp.eval(`(() => {
    const btn = Array.from(document.querySelectorAll('button')).find((b) => (b.innerText || '').trim() === 'Terminal');
    if (btn) btn.click();
  })()`);
  await sleep(1400);

  const openedAi = await cdp.eval(`(() => {
    const topRight = Array.from(document.querySelectorAll('button')).filter((b) => {
      const r = b.getBoundingClientRect();
      return r.top < 44 && r.left > 1100;
    }).sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
    if (topRight[1]) {
      topRight[1].click();
      return { clicked: true, title: topRight[1].getAttribute('title') || topRight[1].getAttribute('aria-label') || 'idx1', disabled: topRight[1].disabled };
    }
    return { clicked: false };
  })()`);
  console.log("[open AI side panel empty]", JSON.stringify(openedAi));
  await sleep(900);
  snapWindow(pid, path.join(OUT_DIR, `electron-ai-sidepanel-empty${suffix}.png`));

  // 2b. Catty AI Side Panel — Populated Chat State (seed AISession bound to active terminal + global!)
  await cdp.eval(`(() => {
    localStorage.setItem('netcatty_ai_sessions_v1', ${JSON.stringify(JSON.stringify(SEED_AI_SESSION))});
    localStorage.setItem('netcatty_ai_active_session_map_v1', JSON.stringify({ global: 'ai-sess-baseline-1' }));
    location.reload();
  })()`);
  await sleep(1700);
  execFileSync(VISUAL_SH, ["resize", "--pid", String(pid), "--width", "1280", "--height", "800", "--x", "120", "--y", "60"]);
  await sleep(350);
  // Launch Local Terminal again if reload landed on Vaults, then open AI panel & select our seeded chat from history!
  await cdp.eval(`(() => {
    const termBtn = Array.from(document.querySelectorAll('button')).find((b) => (b.innerText || '').trim() === 'Terminal');
    if (termBtn) termBtn.click();
  })()`);
  await sleep(1200);
  await cdp.eval(`(() => {
    const hasAi = document.body.innerText.includes('Catty') && document.body.innerText.includes('Ask');
    if (!hasAi) {
      const topRight = Array.from(document.querySelectorAll('button')).filter((b) => {
        const r = b.getBoundingClientRect();
        return r.top < 44 && r.left > 1100;
      }).sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
      if (topRight[1]) topRight[1].click();
    }
  })()`);
  await sleep(800);
  // Click chat history icon inside AI panel header if seeded session isn't already displayed
  const chatPick = await cdp.eval(`(() => {
    if (document.body.innerText.includes('Nginx upstream latency')) return 'already-visible';
    const histBtn = Array.from(document.querySelectorAll('button')).find((b) => {
      const t = ((b.getAttribute('title') || '') + ' ' + (b.getAttribute('aria-label') || '')).toLowerCase();
      return (t.includes('history') || t.includes('session') || t.includes('chats')) && b.getBoundingClientRect().top > 36 && b.getBoundingClientRect().top < 120;
    });
    if (histBtn) { histBtn.click(); return 'opened-history:' + (histBtn.getAttribute('title') || ''); }
    return 'no-history-btn';
  })()`);
  await sleep(500);
  const pickedSess = await cdp.eval(`(() => {
    const item = Array.from(document.querySelectorAll('button, div')).find((el) => (el.innerText || '').includes('Diagnose Nginx upstream latency') && el.getBoundingClientRect().height < 80);
    if (item) { item.click(); return true; }
    return false;
  })()`);
  console.log("[AI chat pick]", chatPick, pickedSess);
  await sleep(700);
  snapWindow(pid, path.join(OUT_DIR, `electron-ai-sidepanel-chat${suffix}.png`));

  // Close AI panel before Settings & TopTabs
  await cdp.eval(`(() => {
    const topRight = Array.from(document.querySelectorAll('button')).filter((b) => {
      const r = b.getBoundingClientRect();
      return r.top < 44 && r.left > 1100;
    }).sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
    if (topRight[1]) topRight[1].click();
  })()`);
  await sleep(350);

  // 3. Settings Window — All 9 Tabs
  await cdp.eval(`window.netcatty?.openSettingsWindow?.()`);
  const settingsTarget = await waitForTarget((t) => t.type === "page" && t.url.includes("settings"), 10000);
  const scdp = new CDPClient(settingsTarget.webSocketDebuggerUrl);
  await scdp.connect();
  await scdp.send("Page.enable");
  await sleep(1000);

  const settingsTabs = [
    ["01-application", "Application"],
    ["02-plugins", "Plugins"],
    ["03-appearance", "Appearance"],
    ["04-terminal", "Terminal"],
    ["05-shortcuts", "Shortcuts"],
    ["06-sftp", "SFTP"],
    ["07-ai", "AI"],
    ["08-sync", "Sync & Cloud"],
    ["09-system", "System"],
  ];

  for (const [slug, label] of settingsTabs) {
    const clicked = await scdp.eval(`(() => {
      const els = Array.from(document.querySelectorAll('button, [role="tab"], [role="button"], a, div')).filter((el) => {
        const r = el.getBoundingClientRect();
        return r.left < 220 && r.width > 40 && r.height >= 24 && r.height <= 48 && (el.innerText || '').trim() === ${JSON.stringify(label)};
      });
      if (els[0]) { els[0].click(); return true; }
      return false;
    })()`);
    console.log(`[settings ${slug}${suffix}]`, clicked);
    await sleep(450);
    snapWindow(pid, path.join(SETTINGS_DIR, `${slug}${suffix}.png`), 0);
  }
  await scdp.eval(`window.close()`);
  scdp.close();
  await sleep(500);

  // 4. TopTabs Overflow (open 7 Local Terminal tabs at 1280px width!)
  execFileSync(VISUAL_SH, ["resize", "--pid", String(pid), "--width", "1280", "--height", "800", "--x", "120", "--y", "60"]);
  await sleep(300);
  for (let i = 0; i < 7; i++) {
    execFileSync(VISUAL_SH, ["click", "211", "82"]); // Vaults tab
    await sleep(250);
    await cdp.eval(`(() => {
      const btn = Array.from(document.querySelectorAll('button')).find((b) => (b.innerText || '').trim() === 'Terminal');
      if (btn) btn.click();
    })()`);
    await sleep(450);
  }
  await sleep(600);
  snapWindow(pid, path.join(OUT_DIR, `electron-toptabs-overflow${suffix}.png`), 0);
}

async function main() {
  const electronBin = path.join(ELECTRON_REPO, "node_modules/.bin/electron");
  const child = spawn(
    electronBin,
    [".", `--user-data-dir=${PROFILE_DIR}`, `--remote-debugging-port=${CDP_PORT}`],
    { cwd: ELECTRON_REPO, stdio: ["ignore", "pipe", "pipe"] },
  );
  const cleanup = () => { try { child.kill("SIGTERM"); } catch {} };
  process.on("exit", cleanup);
  process.on("SIGINT", () => { cleanup(); process.exit(130); });

  try {
    const mainTarget = await waitForTarget(
      (t) => t.type === "page" && t.url.includes("index.html") && !t.url.includes("#/tray"),
    );
    const cdp = new CDPClient(mainTarget.webSocketDebuggerUrl);
    await cdp.connect();
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    for (let i = 0; i < 40; i++) {
      const ready = await cdp.eval(`Boolean(document.querySelector('#root') && document.querySelector('#root').children.length > 0)`);
      if (ready) break;
      await sleep(250);
    }
    await sleep(900);
    const pid = getElectronPid();
    console.log("[electron pid]", pid);

    // Seed basic groups + hosts so New Host aside has groups to show
    await cdp.eval(`(() => {
      localStorage.setItem('netcatty_groups_v1', JSON.stringify(['Production', 'Staging', 'Test Lab']));
      localStorage.setItem('netcatty_hosts_v1', JSON.stringify([
        { id: 'h-1', label: 'prod-eu-01', hostname: '10.24.8.14', port: 22, username: 'ops', os: 'linux', distro: 'ubuntu', group: 'Production', protocol: 'ssh', createdAt: 1733300000000 }
      ]));
    })()`);

    await captureTheme(cdp, pid, "light", "");
    await captureTheme(cdp, pid, "dark", "-dark");

    cdp.close();
  } finally {
    cleanup();
    await sleep(400);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
