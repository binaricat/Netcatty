#!/usr/bin/env node
/**
 * Captures baseline screenshots + DOM geometry metrics from official Electron Netcatty
 * running with a clean, isolated --user-data-dir (never touches user's live data).
 *
 * Uses CDP (Page.captureScreenshot + Runtime.evaluate) AND, when macOS Screen Recording
 * permission is granted, native `screencapture -l <wid>` captures (including real macOS
 * traffic-light buttons) + a short .mp4 baseline clip.
 */
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const ELECTRON_REPO = process.env.NETCATTY_ELECTRON_ROOT;
const GPUI_REPO = process.cwd();
const OUT_DIR = path.join(GPUI_REPO, "evidence/baseline");
const VISUAL_SH = path.join(GPUI_REPO, "scripts/visual-compare.sh");
const PROFILE_DIR = "/tmp/netcatty-baseline-profile";
const CDP_PORT = 9229;

fs.mkdirSync(OUT_DIR, { recursive: true });
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
fs.mkdirSync(PROFILE_DIR, { recursive: true });

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function checkPreflight() {
  try {
    const out = execFileSync(VISUAL_SH, ["preflight"], { encoding: "utf8" }).trim();
    return JSON.parse(out);
  } catch (e) {
    const out = (e.stdout || "").toString().trim();
    try {
      return JSON.parse(out);
    } catch {
      return { screenCapture: false, accessibility: false };
    }
  }
}

async function fetchTargets() {
  const res = await fetch(`http://127.0.0.1:${CDP_PORT}/json`);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

async function waitForTarget(predicate, timeoutMs = 20000) {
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
  async screenshot(outPath) {
    const res = await this.send("Page.captureScreenshot", { format: "png" });
    fs.writeFileSync(outPath, Buffer.from(res.data, "base64"));
    return outPath;
  }
  close() {
    try {
      this.ws?.close();
    } catch {}
  }
}

function tryNativeSnap(pid, index, outPath, size) {
  try {
    const args = ["snap", "--pid", String(pid), "--index", String(index), "--out", outPath];
    if (size) args.push("--size", size, "--pos", "120,60");
    const out = execFileSync(VISUAL_SH, args, { encoding: "utf8" }).trim();
    console.log("[native-snap]", out);
    return true;
  } catch (e) {
    console.warn("[native-snap skipped]", (e.stderr || e.message).toString().trim());
    return false;
  }
}

function getElectronWindowPid() {
  try {
    const out = execFileSync(VISUAL_SH, ["list", "--owner", "Electron"], { encoding: "utf8" });
    const wins = JSON.parse(out);
    return wins[0]?.pid || null;
  } catch {
    return null;
  }
}

async function main() {
  const preflight = checkPreflight();
  console.log("[preflight]", JSON.stringify(preflight));

  const electronBin = path.join(ELECTRON_REPO, "node_modules/.bin/electron");
  const child = spawn(
    electronBin,
    [".", `--user-data-dir=${PROFILE_DIR}`, `--remote-debugging-port=${CDP_PORT}`],
    {
      cwd: ELECTRON_REPO,
      stdio: ["ignore", "pipe", "pipe"],
      detached: false,
    },
  );

  const cleanup = () => {
    try {
      child.kill("SIGTERM");
    } catch {}
  };
  process.on("exit", cleanup);
  process.on("SIGINT", () => {
    cleanup();
    process.exit(130);
  });

  try {
    const mainTarget = await waitForTarget(
      (t) => t.type === "page" && t.url.includes("index.html") && !t.url.includes("#/tray"),
    );
    console.log("[main target]", mainTarget.url);

    const cdp = new CDPClient(mainTarget.webSocketDebuggerUrl);
    await cdp.connect();
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");

    // Wait for React app to hydrate
    for (let i = 0; i < 40; i++) {
      const ready = await cdp.eval(`Boolean(document.querySelector('#root') && document.querySelector('#root').children.length > 0)`);
      if (ready) break;
      await sleep(250);
    }
    await sleep(1200);

    const electronPid = getElectronWindowPid();
    console.log("[electron window pid]", electronPid);

    if (electronPid && preflight.accessibility) {
      try {
        execFileSync(VISUAL_SH, ["resize", "--pid", String(electronPid), "--width", "1280", "--height", "800", "--x", "120", "--y", "60"]);
        await sleep(500);
      } catch {}
    }

    // Set dark theme cleanly via localStorage + reload
    await cdp.eval(`(() => {
      localStorage.setItem('netcatty_theme_v1', 'dark');
      location.reload();
    })()`);
    await sleep(1500);

    const darkMetrics = await cdp.eval(`(() => {
      const bodyStyle = getComputedStyle(document.body);
      const topBar = document.querySelector('[class*="app-drag"]') || document.querySelector('header') || document.querySelector('#root > div > div');
      const topBarRect = topBar ? topBar.getBoundingClientRect() : null;
      const topBarStyle = topBar ? getComputedStyle(topBar) : null;
      const buttons = Array.from(document.querySelectorAll('button')).map((b) => ({
        text: (b.innerText || '').trim().slice(0, 40),
        title: b.getAttribute('title') || b.getAttribute('aria-label') || '',
        rect: b.getBoundingClientRect(),
      }));
      return {
        innerWidth: window.innerWidth,
        innerHeight: window.innerHeight,
        devicePixelRatio: window.devicePixelRatio,
        htmlClass: document.documentElement.className,
        bodyFontFamily: bodyStyle.fontFamily,
        bodyFontSize: bodyStyle.fontSize,
        bodyBg: bodyStyle.backgroundColor,
        topBarRect,
        topBarPaddingLeft: topBarStyle?.paddingLeft,
        topBarHeight: topBarStyle?.height,
        topButtons: buttons.filter((b) => b.rect.top < 60 && b.rect.width > 0).slice(0, 12),
      };
    })()`);

    await cdp.screenshot(path.join(OUT_DIR, "electron-vault-dark-cdp.png"));
    console.log("[saved] electron-vault-dark-cdp.png");
    if (preflight.screenCapture && electronPid) {
      tryNativeSnap(electronPid, 0, path.join(OUT_DIR, "electron-vault-dark-native.png"));
    }

    // Switch to light theme
    await cdp.eval(`(() => {
      localStorage.setItem('netcatty_theme_v1', 'light');
      location.reload();
    })()`);
    await sleep(1500);
    const lightClass = await cdp.eval(`document.documentElement.className`);
    await cdp.screenshot(path.join(OUT_DIR, "electron-vault-light-cdp.png"));
    console.log("[saved] electron-vault-light-cdp.png");
    if (preflight.screenCapture && electronPid) {
      tryNativeSnap(electronPid, 0, path.join(OUT_DIR, "electron-vault-light-native.png"));
    }

    // Switch back to dark for Settings capture
    await cdp.eval(`(() => {
      localStorage.setItem('netcatty_theme_v1', 'dark');
      location.reload();
    })()`);
    await sleep(1200);

    // Trigger Settings window via netcatty preload bridge or button
    const openedSettings = await cdp.eval(`(() => {
      const api = window.netcatty;
      if (api && typeof api.openSettingsWindow === 'function') {
        api.openSettingsWindow();
        return 'api.openSettingsWindow';
      }
      const btn = Array.from(document.querySelectorAll('button')).find((b) => {
        const t = ((b.getAttribute('title') || '') + ' ' + (b.getAttribute('aria-label') || '') + ' ' + (b.innerText || '')).toLowerCase();
        return t.includes('settings') || t.includes('设置');
      });
      if (btn) { btn.click(); return 'clicked-button'; }
      return 'not-found:' + Object.keys(api || {}).filter((k) => k.toLowerCase().includes('setting')).join(',');
    })()`);
    console.log("[openSettings]", openedSettings);

    let settingsMetrics = null;
    try {
      const settingsTarget = await waitForTarget(
        (t) => t.type === "page" && t.url.includes("settings"),
        8000,
      );
      console.log("[settings target]", settingsTarget.url);
      const scdp = new CDPClient(settingsTarget.webSocketDebuggerUrl);
      await scdp.connect();
      await scdp.send("Page.enable");
      await sleep(1000);
      settingsMetrics = await scdp.eval(`(() => {
        const bodyStyle = getComputedStyle(document.body);
        const h1 = document.querySelector('h1, h2, [class*="font-semibold"]');
        return {
          innerWidth: window.innerWidth,
          innerHeight: window.innerHeight,
          devicePixelRatio: window.devicePixelRatio,
          htmlClass: document.documentElement.className,
          bodyFontFamily: bodyStyle.fontFamily,
          bodyBg: bodyStyle.backgroundColor,
          firstHeading: h1 ? { text: h1.innerText, rect: h1.getBoundingClientRect() } : null,
        };
      })()`);
      await scdp.screenshot(path.join(OUT_DIR, "electron-settings-dark-cdp.png"));
      console.log("[saved] electron-settings-dark-cdp.png");
      if (preflight.screenCapture && electronPid) {
        tryNativeSnap(electronPid, 0, path.join(OUT_DIR, "electron-settings-dark-native.png"));
      }
      scdp.close();
    } catch (e) {
      console.warn("[settings target warning]", e.message);
    }

    const metrics = {
      capturedAt: new Date().toISOString(),
      preflight,
      darkMetrics,
      lightClass,
      openedSettings,
      settingsMetrics,
    };
    fs.writeFileSync(path.join(OUT_DIR, "electron-metrics.json"), JSON.stringify(metrics, null, 2));
    console.log("[saved] electron-metrics.json");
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
