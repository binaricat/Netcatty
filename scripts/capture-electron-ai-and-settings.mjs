#!/usr/bin/env node
/**
 * Focused capture of:
 *   1. Official Electron Catty AI Side Panel (empty + populated chat) in Light & Dark
 *   2. All 9 official Electron Settings tabs (Application..System) in Light & Dark
 */
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const ELECTRON_REPO = process.env.NETCATTY_ELECTRON_ROOT;
const GPUI_REPO = process.cwd();
const OUT_DIR = path.join(GPUI_REPO, "evidence/baseline-full");
const SETTINGS_DIR = path.join(OUT_DIR, "electron-settings-all-tabs");
const VISUAL_SH = path.join(GPUI_REPO, "scripts/visual-compare.sh");
const PROFILE_DIR = "/tmp/netcatty-baseline-ai-settings";
const CDP_PORT = 9233;

fs.mkdirSync(SETTINGS_DIR, { recursive: true });
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
fs.mkdirSync(PROFILE_DIR, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function fetchTargets() {
  const res = await fetch(`http://127.0.0.1:${CDP_PORT}/json`);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}
async function waitForTarget(predicate, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const found = (await fetchTargets()).find(predicate);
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
    if (res.exceptionDetails) throw new Error(JSON.stringify(res.exceptionDetails));
    return res.result?.value;
  }
  close() { try { this.ws?.close(); } catch {} }
}

function getElectronPid() {
  const wins = JSON.parse(execFileSync(VISUAL_SH, ["list", "--owner", "Electron"], { encoding: "utf8" }));
  return wins[0]?.pid || null;
}

function snapMain(pid, outPath) {
  const wins = JSON.parse(execFileSync(VISUAL_SH, ["list", "--pid", String(pid)], { encoding: "utf8" }));
  const mainWin = wins.find((w) => w.w >= 1100) || wins[0];
  execFileSync(VISUAL_SH, ["snap-wid", String(mainWin.wid), outPath]);
  console.log("[snap-main]", path.basename(outPath), `(${mainWin.w}x${mainWin.h})`);
}

function snapSettings(pid, outPath) {
  const wins = JSON.parse(execFileSync(VISUAL_SH, ["list", "--pid", String(pid)], { encoding: "utf8" }));
  const setWin = wins.find((w) => w.w >= 900 && w.w <= 1050) || wins[0];
  execFileSync(VISUAL_SH, ["snap-wid", String(setWin.wid), outPath]);
  console.log("[snap-settings]", path.basename(outPath), `(${setWin.w}x${setWin.h})`);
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

async function runTheme(cdp, pid, themeMode, suffix) {
  console.log(`\n=== ${themeMode} ===`);
  await cdp.eval(`(() => {
    localStorage.setItem('netcatty_theme_v1', ${JSON.stringify(themeMode)});
    localStorage.setItem('netcatty_ui_theme_light_v1', 'snow');
    localStorage.setItem('netcatty_ui_theme_dark_v1', 'midnight');
    localStorage.setItem('netcatty_ai_sessions_v1', '[]');
    localStorage.removeItem('netcatty_ai_active_session_map_v1');
    location.reload();
  })()`);
  await sleep(1600);
  try {
    execFileSync(VISUAL_SH, ["resize", "--pid", String(pid), "--width", "1280", "--height", "800", "--x", "120", "--y", "60"]);
  } catch {}
  await sleep(300);

  // Open Local Terminal tab so AI button becomes active
  execFileSync(VISUAL_SH, ["click", "211", "82"]); // Vaults
  await sleep(350);
  await cdp.eval(`(() => {
    const b = Array.from(document.querySelectorAll('button')).find((el) => (el.innerText || '').trim() === 'Terminal');
    if (b) b.click();
  })()`);
  await sleep(1400);

  // Inspect top-right buttons and click the AI button (right after File Transfers!)
  const aiClick = await cdp.eval(`(() => {
    const btns = Array.from(document.querySelectorAll('button')).filter((b) => {
      const r = b.getBoundingClientRect();
      return r.top >= 0 && r.bottom <= 44 && r.left > 1050 && r.width > 12;
    }).sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
    const info = btns.map((b, i) => ({
      i,
      l: Math.round(b.getBoundingClientRect().left),
      t: b.getAttribute('title') || b.getAttribute('aria-label') || '',
      disabled: b.disabled,
    }));
    const ftIdx = info.findIndex((x) => x.t.toLowerCase().includes('transfer'));
    const aiBtn = ftIdx >= 0 ? btns[ftIdx + 1] : btns[1];
    if (aiBtn) aiBtn.click();
    return { info, clickedIdx: ftIdx >= 0 ? ftIdx + 1 : 1 };
  })()`);
  console.log("[AI empty click]", JSON.stringify(aiClick));
  await sleep(800);
  snapMain(pid, path.join(OUT_DIR, `electron-ai-sidepanel-empty${suffix}.png`));

  // Now seed a rich AI session bound to the ACTIVE terminal session id!
  const seedRes = await cdp.eval(`(() => {
    // Also bind to global + any active terminal session key found in localStorage or default
    const sess = ${JSON.stringify(SEED_AI_SESSION)};
    localStorage.setItem('netcatty_ai_sessions_v1', JSON.stringify(sess));
    localStorage.setItem('netcatty_ai_active_session_map_v1', JSON.stringify({ global: 'ai-sess-baseline-1' }));
    return true;
  })()`);
  await cdp.eval(`location.reload()`);
  await sleep(1700);

  // Open Local Terminal + AI panel + click History -> pick seeded session!
  execFileSync(VISUAL_SH, ["click", "211", "82"]);
  await sleep(300);
  await cdp.eval(`(() => {
    const b = Array.from(document.querySelectorAll('button')).find((el) => (el.innerText || '').trim() === 'Terminal');
    if (b) b.click();
  })()`);
  await sleep(1300);
  await cdp.eval(`(() => {
    const btns = Array.from(document.querySelectorAll('button')).filter((b) => {
      const r = b.getBoundingClientRect();
      return r.top >= 0 && r.bottom <= 44 && r.left > 1050 && r.width > 12;
    }).sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
    const ftIdx = btns.findIndex((b) => (b.getAttribute('title') || '').toLowerCase().includes('transfer'));
    const aiBtn = ftIdx >= 0 ? btns[ftIdx + 1] : btns[1];
    if (aiBtn) aiBtn.click();
  })()`);
  await sleep(800);

  // Click History icon inside left-docked AI panel header (x = 120 + 373 = 493, y = 60 + 88 = 148)
  execFileSync(VISUAL_SH, ["click", "493", "148"]);
  await sleep(600);
  const pickedItem = await cdp.eval(`(() => {
    const item = Array.from(document.querySelectorAll('button, div')).find((el) => (el.innerText || '').includes('Diagnose Nginx upstream latency') && el.getBoundingClientRect().height < 80);
    if (item) {
      const r = item.getBoundingClientRect();
      return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
    }
    return null;
  })()`);
  console.log("[AI chat item rect]", JSON.stringify(pickedItem));
  if (pickedItem) {
    execFileSync(VISUAL_SH, ["click", String(120 + pickedItem.x), String(60 + pickedItem.y)]);
    await sleep(700);
  }
  snapMain(pid, path.join(OUT_DIR, `electron-ai-sidepanel-chat${suffix}.png`));

  // Open Settings Window and capture ALL 9 tabs cleanly via REAL mouse clicks!
  await cdp.eval(`window.netcatty?.openSettingsWindow?.()`);
  const settingsTarget = await waitForTarget((t) => t.type === "page" && t.url.includes("settings"), 10000);
  const scdp = new CDPClient(settingsTarget.webSocketDebuggerUrl);
  await scdp.connect();
  await scdp.send("Page.enable");
  await sleep(1000);

  const wins = JSON.parse(execFileSync(VISUAL_SH, ["list", "--pid", String(pid)], { encoding: "utf8" }));
  const setWin = wins.find((w) => w.w >= 900 && w.w <= 1050) || wins[0];

  const tabs = [
    ["01-application", 152],
    ["02-plugins", 192],
    ["03-appearance", 232],
    ["04-terminal", 272],
    ["05-shortcuts", 312],
    ["06-sftp", 352],
    ["07-ai", 392],
    ["08-sync", 432],
    ["09-system", 472],
  ];

  for (const [slug, relY] of tabs) {
    execFileSync(VISUAL_SH, ["click", String(setWin.x + 90), String(setWin.y + relY)]);
    await sleep(450);
    snapSettings(pid, path.join(SETTINGS_DIR, `${slug}${suffix}.png`));
  }

  await scdp.eval(`window.close()`);
  scdp.close();
  await sleep(400);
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
    const mainTarget = await waitForTarget((t) => t.type === "page" && t.url.includes("index.html") && !t.url.includes("#/tray"));
    const cdp = new CDPClient(mainTarget.webSocketDebuggerUrl);
    await cdp.connect();
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    for (let i = 0; i < 40; i++) {
      if (await cdp.eval(`Boolean(document.querySelector('#root')?.children.length > 0)`)) break;
      await sleep(250);
    }
    await sleep(900);
    const pid = getElectronPid();
    await runTheme(cdp, pid, "light", "");
    await runTheme(cdp, pid, "dark", "-dark");
    cdp.close();
  } finally {
    cleanup();
    await sleep(400);
  }
}

main().catch((e) => { console.error(e); process.exit(1); });
