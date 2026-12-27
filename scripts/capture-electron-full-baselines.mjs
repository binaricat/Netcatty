#!/usr/bin/env node
/**
 * Captures comprehensive ground-truth native macOS Retina screenshots of official
 * Electron Netcatty across ALL 8 Vault pages, Terminal View (seamless topbar +
 * HostTreeSidebar + right-click context menu), Host Browser Side Panel, and Dual-Pane SFTP
 * in BOTH Light ("snow") and Dark ("midnight") modes.
 *
 * Uses a 100% isolated --user-data-dir=/tmp/netcatty-baseline-full so user data is untouched.
 */
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const ELECTRON_REPO = process.env.NETCATTY_ELECTRON_ROOT;
const GPUI_REPO = process.cwd();
const OUT_DIR = path.join(GPUI_REPO, "evidence/baseline-full");
const VISUAL_SH = path.join(GPUI_REPO, "scripts/visual-compare.sh");
const PROFILE_DIR = "/tmp/netcatty-baseline-full";
const CDP_PORT = 9231;

fs.mkdirSync(OUT_DIR, { recursive: true });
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
    try {
      this.ws?.close();
    } catch {}
  }
}

function getElectronPid() {
  const out = execFileSync(VISUAL_SH, ["list", "--owner", "Electron"], { encoding: "utf8" });
  const wins = JSON.parse(out);
  return wins[0]?.pid || null;
}

function snapWindow(pid, outPath) {
  const out = execFileSync(VISUAL_SH, ["snap", "--pid", String(pid), "--index", "0", "--out", outPath], {
    encoding: "utf8",
  }).trim();
  console.log("[snap]", path.basename(outPath), "->", out);
}

const SEED_DATA = {
  netcatty_groups_v1: ["Production", "Staging", "Test Lab"],
  netcatty_hosts_v1: [
    {
      id: "h-prod-1",
      label: "prod-eu-01",
      hostname: "10.24.8.14",
      port: 22,
      username: "ops",
      os: "linux",
      distro: "ubuntu",
      group: "Production",
      tags: ["edge"],
      protocol: "ssh",
      createdAt: 1733300000000,
    },
    {
      id: "h-prod-2",
      label: "db-replica-02",
      hostname: "10.24.12.22",
      port: 22,
      username: "postgres",
      os: "linux",
      distro: "debian",
      group: "Production",
      tags: ["db"],
      protocol: "ssh",
      createdAt: 1733300001000,
    },
    {
      id: "h-stg-1",
      label: "stg-api-01",
      hostname: "10.30.4.11",
      port: 22,
      username: "deploy",
      os: "linux",
      distro: "arch",
      group: "Staging",
      tags: ["api"],
      protocol: "ssh",
      createdAt: 1733300002000,
    },
    {
      id: "h-lab-ssh",
      label: "OrbStack Test Lab",
      hostname: "127.0.0.1",
      port: 22222,
      username: "testuser",
      os: "linux",
      distro: "alpine",
      group: "Test Lab",
      tags: ["lab"],
      protocol: "ssh",
      createdAt: 1733300003000,
    },
    {
      id: "h-lab-telnet",
      label: "Telnet Lab",
      hostname: "127.0.0.1",
      port: 22223,
      username: "testuser",
      os: "linux",
      group: "Test Lab",
      tags: ["lab"],
      protocol: "telnet",
      createdAt: 1733300004000,
    },
    {
      id: "h-lab-vnc",
      label: "VNC Desktop Lab",
      hostname: "127.0.0.1",
      port: 15900,
      username: "",
      os: "linux",
      distro: "ubuntu",
      group: "Test Lab",
      tags: ["vnc"],
      protocol: "vnc",
      createdAt: 1733300005000,
    },
    {
      id: "h-win-rdp",
      label: "win-jump-01",
      hostname: "10.24.2.50",
      port: 3389,
      username: "administrator",
      os: "windows",
      group: "Production",
      tags: ["rdp"],
      protocol: "rdp",
      createdAt: 1733300006000,
    },
  ],
  netcatty_keys_v1: [
    {
      id: "k-ed25519",
      label: "prod-ops-ed25519",
      type: "ED25519",
      keySize: 256,
      category: "key",
      fingerprint: "SHA256:9xK2mP7vQ4nR1tL8wY5zA3bC6dE0fG2hJ4k",
      publicKey: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKeyForBaselineCapture ops@netcatty",
      privateKey: "-----BEGIN OPENSSH PRIVATE KEY-----\nTEST\n-----END OPENSSH PRIVATE KEY-----",
      created: "2026-12-01",
    },
    {
      id: "k-rsa",
      label: "network-switches-rsa4096",
      type: "RSA",
      keySize: 4096,
      category: "key",
      fingerprint: "SHA256:RsaLegacy4096KeyFingerprintAbCdEfGh",
      publicKey: "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQTestBaseline ops@netcatty",
      privateKey: "-----BEGIN RSA PRIVATE KEY-----\nTEST\n-----END RSA PRIVATE KEY-----",
      created: "2026-11-18",
    },
  ],
  netcatty_proxy_profiles_v1: [
    {
      id: "px-1",
      label: "Local SOCKS5",
      config: { type: "socks5", host: "127.0.0.1", port: 7890 },
      createdAt: 1733300000000,
    },
    {
      id: "px-2",
      label: "Corp Egress HTTP",
      config: { type: "http", host: "proxy.corp.internal", port: 8080 },
      createdAt: 1733300001000,
    },
  ],
  netcatty_port_forwarding_v1: [
    {
      id: "pf-1",
      label: "Postgres Replica",
      type: "local",
      localAddress: "127.0.0.1",
      localPort: 15432,
      remoteHost: "127.0.0.1",
      remotePort: 5432,
      hostId: "h-prod-2",
      status: "inactive",
      autoStart: false,
      createdAt: 1733300000000,
    },
    {
      id: "pf-2",
      label: "Edge SOCKS5 Proxy",
      type: "dynamic",
      localAddress: "127.0.0.1",
      localPort: 10808,
      hostId: "h-prod-1",
      status: "inactive",
      autoStart: false,
      createdAt: 1733300001000,
    },
  ],
  netcatty_snippet_packages_v1: ["Operations", "Operations/Nginx", "Diagnostics"],
  netcatty_snippets_v1: [
    {
      id: "sn-1",
      label: "Check Disk & Inodes",
      command: "df -h {{mount_point}} && df -i {{mount_point}}",
      package: "Operations",
      tags: ["disk"],
      kind: "snippet",
    },
    {
      id: "sn-2",
      label: "Validate & Reload Nginx",
      command: "sudo nginx -t && sudo systemctl reload {{service_name}}",
      package: "Operations/Nginx",
      tags: ["nginx"],
      kind: "snippet",
    },
    {
      id: "sn-3",
      label: "Auto Env Setup",
      command: "await terminal.sendLine('export EDITOR=vim');\nawait terminal.waitForPrompt();",
      package: "Operations",
      kind: "script",
      scriptLanguage: "javascript",
      triggerMode: "onConnect",
    },
  ],
  netcatty_note_groups_v1: ["Runbooks", "Architecture"],
  netcatty_notes_v1: [
    {
      id: "nt-1",
      title: "Production Edge Rollback Runbook",
      content: "# Edge Rollback\n\n1. Drain traffic via `envoy-drain --grace 30s`\n2. Verify `systemctl status edge-proxy`\n3. Tail `/var/log/edge/access.log`\n\n```bash\nsudo systemctl reload nginx\n```",
      group: "Runbooks",
      pinned: true,
      linkedHostIds: ["h-prod-1"],
      createdAt: 1733300000000,
      updatedAt: 1733300500000,
    },
    {
      id: "nt-2",
      title: "Postgres Replica Promotion",
      content: "## Steps\n\n- Check replication lag with `pg_stat_replication`\n- Run `pg_ctl promote`",
      group: "Runbooks",
      pinned: false,
      createdAt: 1733300001000,
      updatedAt: 1733300400000,
    },
  ],
  netcatty_known_hosts_v1: [
    {
      id: "kh-1",
      hostname: "10.24.8.14",
      port: 22,
      keyType: "ssh-ed25519",
      publicKey: "AAAAC3NzaC1lZDI1NTE5AAAAITestKnownHost1",
      fingerprint: "SHA256:uNiVztksCsDhccOu9e8BujQXVUpKZIDTMczCvj3tD2s",
      discoveredAt: 1733300000000,
    },
    {
      id: "kh-2",
      hostname: "127.0.0.1",
      port: 22222,
      keyType: "ssh-ed25519",
      publicKey: "AAAAC3NzaC1lZDI1NTE5AAAAITestKnownHost2",
      fingerprint: "SHA256:JMlqFCQEqclG3Q9vZBytfpoH8WhZenjgmW0LXvSDDYY",
      discoveredAt: 1733300100000,
    },
  ],
  netcatty_connection_logs_v1: [
    {
      id: "log-1",
      hostId: "h-prod-1",
      hostLabel: "prod-eu-01",
      hostname: "10.24.8.14",
      username: "ops",
      protocol: "ssh",
      startTime: 1733300000000,
      endTime: 1733300862000,
      saved: true,
      localUsername: "chenqi",
      localHostname: "MacBook-Pro",
    },
    {
      id: "log-2",
      hostId: "h-win-rdp",
      hostLabel: "win-jump-01",
      hostname: "10.24.2.50",
      username: "administrator",
      protocol: "rdp",
      startTime: 1733290000000,
      endTime: 1733290368000,
      saved: false,
      localUsername: "chenqi",
      localHostname: "MacBook-Pro",
    },
  ],
};

async function clickByText(cdp, labels, containerSelector = "body") {
  const res = await cdp.eval(`(() => {
    const root = document.querySelector(${JSON.stringify(containerSelector)}) || document.body;
    const wanted = ${JSON.stringify(labels.map((s) => s.toLowerCase()))};
    const candidates = Array.from(root.querySelectorAll('button, [role="button"], a, div[class*="cursor-pointer"]'));
    for (const w of wanted) {
      const el = candidates.find((c) => {
        const txt = (c.innerText || '').trim().toLowerCase();
        const title = (c.getAttribute('title') || c.getAttribute('aria-label') || '').trim().toLowerCase();
        const rect = c.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0 && (txt === w || title === w || title.includes(w));
      });
      if (el) {
        el.click();
        return { clicked: true, text: (el.innerText || el.getAttribute('title') || '').trim(), rect: el.getBoundingClientRect().toJSON() };
      }
    }
    return { clicked: false };
  })()`);
  return res;
}

async function captureSuiteForTheme(cdp, pid, themeMode, suffix) {
  console.log(`\n=== Capturing Electron Baseline Suite: ${themeMode} (${suffix || "light"}) ===`);
  await cdp.eval(`(() => {
    localStorage.setItem('netcatty_theme_v1', ${JSON.stringify(themeMode)});
    localStorage.setItem('netcatty_ui_theme_light_v1', 'snow');
    localStorage.setItem('netcatty_ui_theme_dark_v1', 'midnight');
    location.reload();
  })()`);
  await sleep(1800);

  // Ensure window is frontmost and 1280x800
  execFileSync(VISUAL_SH, ["resize", "--pid", String(pid), "--width", "1280", "--height", "800", "--x", "120", "--y", "60"]);
  await sleep(450);

  // Ensure we are on the Vaults root tab via real mouse click on TopTabs Vaults (x=120+91=211, y=60+22=82)
  execFileSync(VISUAL_SH, ["click", "211", "82"]);
  await sleep(600);

  // Also ensure Vault left sidebar is expanded (not icon-only collapsed)
  await cdp.eval(`(() => {
    localStorage.setItem('netcatty_vault_sidebar_collapsed_v1', 'false');
  })()`);

  const vaultPages = [
    { file: `electron-vault-hosts${suffix}.png`, labels: ["Hosts"] },
    { file: `electron-vault-keychain${suffix}.png`, labels: ["Keychain"] },
    { file: `electron-vault-proxies${suffix}.png`, labels: ["Proxies"] },
    { file: `electron-vault-port-forwarding${suffix}.png`, labels: ["Port Forwarding"] },
    { file: `electron-vault-snippets${suffix}.png`, labels: ["Scripts", "Snippets"] },
    { file: `electron-vault-notes${suffix}.png`, labels: ["Notes"] },
    { file: `electron-vault-known-hosts${suffix}.png`, labels: ["Known Hosts"] },
    { file: `electron-vault-logs${suffix}.png`, labels: ["Logs"] },
  ];

  for (const p of vaultPages) {
    const r = await clickByText(cdp, p.labels, "aside, nav, #root");
    console.log(`[nav ${p.file}]`, JSON.stringify(r));
    await sleep(550);
    snapWindow(pid, path.join(OUT_DIR, p.file));
  }

  // Dual-pane SFTP view
  const sftpNav = await clickByText(cdp, ["SFTP"]);
  console.log("[nav sftp]", JSON.stringify(sftpNav));
  await sleep(800);
  snapWindow(pid, path.join(OUT_DIR, `electron-sftp-view${suffix}.png`));

  // Return to Vaults -> Hosts and launch Local Terminal
  await clickByText(cdp, ["Vaults"]);
  await sleep(400);
  await clickByText(cdp, ["Hosts"]);
  await sleep(400);
  const termClick = await clickByText(cdp, ["Terminal"]);
  console.log("[launch terminal]", JSON.stringify(termClick));
  await sleep(1800);

  // Ensure Host Tree Sidebar is open via clicking the Menu icon in TopTabs (x=120+150=270, y=60+22=82) if not already open
  const hasTree = await cdp.eval(`Boolean(Array.from(document.querySelectorAll('*')).some((el) => (el.innerText || '').trim() === 'Test Lab' && el.getBoundingClientRect().left < 240 && el.getBoundingClientRect().top > 40))`);
  if (!hasTree) {
    execFileSync(VISUAL_SH, ["click", "270", "82"]);
    await sleep(600);
  }
  // Click Test Lab & Production rows in left HostTreeSidebar to expand them so SSH/Telnet/VNC/RDP rows are visible!
  await cdp.eval(`(() => {
    for (const name of ['Production', 'Test Lab']) {
      const el = Array.from(document.querySelectorAll('div, button, span')).find((e) => {
        const r = e.getBoundingClientRect();
        return (e.innerText || '').trim() === name && r.left < 200 && r.top > 50 && r.height > 10 && r.height < 36;
      });
      if (el) el.click();
    }
  })()`);
  await sleep(500);

  snapWindow(pid, path.join(OUT_DIR, `electron-terminal-view${suffix}.png`));

  // Light mode extras: Right-click context menu on terminal canvas + Host Browser Side Panel
  if (suffix === "") {
    // Dispatch contextmenu on xterm screen to capture official TerminalContextMenu!
    const ctxRes = await cdp.eval(`(() => {
      const target = document.querySelector('.xterm-screen') || document.querySelector('.xterm') || document.querySelector('[class*="terminal"]');
      if (!target) return { ok: false };
      const r = target.getBoundingClientRect();
      const ev = new MouseEvent('contextmenu', {
        bubbles: true,
        cancelable: true,
        button: 2,
        clientX: Math.round(r.left + r.width * 0.45),
        clientY: Math.round(r.top + r.height * 0.35),
      });
      target.dispatchEvent(ev);
      return { ok: true, cls: target.className };
    })()`);
    console.log("[terminal context menu]", JSON.stringify(ctxRes));
    await sleep(500);
    snapWindow(pid, path.join(OUT_DIR, "electron-terminal-context-menu.png"));
    // Dismiss context menu with Escape
    await cdp.eval(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await sleep(300);
  }

  // Open Host Browser Side Panel (find Globe / Host Browser button in terminal toolbar)
  const hbRes = await cdp.eval(`(() => {
    const btns = Array.from(document.querySelectorAll('button'));
    const hb = btns.find((b) => {
      const t = ((b.getAttribute('title') || '') + ' ' + (b.getAttribute('aria-label') || '') + ' ' + (b.innerText || '')).toLowerCase();
      return t.includes('browser') || t.includes('浏览器');
    });
    if (hb) {
      hb.click();
      return { clicked: true, title: hb.getAttribute('title') || hb.getAttribute('aria-label') || hb.innerText };
    }
    return {
      clicked: false,
      toolbarButtons: btns.filter((b) => b.getBoundingClientRect().top > 30 && b.getBoundingClientRect().top < 90).map((b) => b.getAttribute('title') || b.getAttribute('aria-label') || b.innerText),
    };
  })()`);
  console.log("[host-browser]", JSON.stringify(hbRes));
  await sleep(900);
  snapWindow(pid, path.join(OUT_DIR, `electron-terminal-host-browser${suffix}.png`));
}

async function main() {
  const electronBin = path.join(ELECTRON_REPO, "node_modules/.bin/electron");
  const child = spawn(
    electronBin,
    [".", `--user-data-dir=${PROFILE_DIR}`, `--remote-debugging-port=${CDP_PORT}`],
    { cwd: ELECTRON_REPO, stdio: ["ignore", "pipe", "pipe"] },
  );

  const cleanup = () => {
    try { child.kill("SIGTERM"); } catch {}
  };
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
    await sleep(1000);

    const pid = getElectronPid();
    console.log("[electron pid]", pid);

    // Seed isolated localStorage with realistic data across all Vault pages!
    await cdp.eval(`(() => {
      const data = ${JSON.stringify(SEED_DATA)};
      for (const [k, v] of Object.entries(data)) {
        localStorage.setItem(k, JSON.stringify(v));
      }
      localStorage.setItem('netcatty_auto_import_system_known_hosts_v1', 'false');
    })()`);

    await captureSuiteForTheme(cdp, pid, "light", "");
    await captureSuiteForTheme(cdp, pid, "dark", "-dark");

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
