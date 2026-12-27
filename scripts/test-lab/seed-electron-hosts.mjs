#!/usr/bin/env node
// Seed synthetic hosts into the isolated Electron baseline through the real UI, so the
// Electron side of a same-state comparison holds the same data as the GPUI side without
// touching any real profile or host.
//
//   node scripts/test-lab/seed-electron-hosts.mjs <spec.json> [report.json]
//
// spec.json:
//   { "hosts": [ { "label": "QIS69 SSH", "hostname": "127.0.0.1", "port": 23069,
//                  "username": "qis69ssh", "keyPath": "/tmp/qis69-ssh/client_key" } ] }
//
// Preconditions:
//   - Electron started with `--remote-debugging-port=<port> --remote-debugging-address=127.0.0.1`
//     and `NETCATTY_ELECTRON_CDP_PORT` pointing at it (see electron-cdp.mjs);
//   - an isolated `--user-data-dir` that contains no real hosts;
//   - the loopback SSH target from ssh-target.sh already running when `keyPath` is used.
//
// The host is created exactly the way a person creates it: New Host → fill the aside panel →
// Local Key File → Save. Login method stays on Automatic, which makes the client try the
// listed key files before any password, so no credential has to be stored (an isolated
// profile without a Secret Service cannot decrypt saved credentials anyway).

import { readFileSync, writeFileSync } from 'node:fs';
import { connect } from './electron-cdp.mjs';

// Arguments win; the environment keeps the entry usable from a harness that runs
// `node <script>` without arguments.
const specPath = process.argv[2] || process.env.NETCATTY_TESTLAB_HOST_SPEC;
const reportPath = process.argv[3] || process.env.NETCATTY_TESTLAB_REPORT || 'seed-electron-hosts.report.json';
if (!specPath) {
  console.error('usage: seed-electron-hosts.mjs <spec.json> [report.json]  (or NETCATTY_TESTLAB_HOST_SPEC / NETCATTY_TESTLAB_REPORT)');
  process.exit(2);
}
const spec = JSON.parse(readFileSync(specPath, 'utf8'));
const hosts = Array.isArray(spec.hosts) ? spec.hosts : [];

const PANEL = '[data-section="host-details-panel"]';
const PORT = Number(process.env.NETCATTY_ELECTRON_CDP_PORT || 9347);
const pageUrls = async () => {
  try {
    const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
    return targets.filter((t) => t.type === 'page').map((t) => t.url.replace('app://netcatty/index.html', ''));
  } catch (_) {
    return [];
  }
};

const cdp = await connect();
const report = { spec: specPath, viewport: null, windowsAtStart: await pageUrls(), hosts: [], finalListText: '' };

const panelOpen = () => cdp.evaljs(`!!document.querySelector(${JSON.stringify(PANEL)})`);
const waitFor = async (expression, what, timeoutMs = 8000) => {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await cdp.evaljs(expression)) return true;
    await cdp.sleep(150);
  }
  throw new Error(`timed out waiting for ${what}`);
};

// Set a React-controlled input through the native setter so the change reaches onChange.
const fill = (placeholder, value, scope = PANEL) =>
  cdp.evaljs(`(() => {
    const root = document.querySelector(${JSON.stringify(scope)}) || document.body;
    const el = [...root.querySelectorAll('input,textarea')]
      .find((e) => (e.getAttribute('placeholder') || '') === ${JSON.stringify(placeholder)});
    if (!el) throw new Error('no input with placeholder ' + ${JSON.stringify(placeholder)});
    const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, ${JSON.stringify(String(value))});
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);

const fillPort = (port) =>
  cdp.evaljs(`(() => {
    const root = document.querySelector(${JSON.stringify(PANEL)});
    const el = root && root.querySelector('input[type=number]');
    if (!el) throw new Error('no port input in the host panel');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, ${JSON.stringify(String(port))});
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);

// Rect of the smallest visible element whose trimmed text matches exactly, inside `scope`.
const rectOfExact = (text, scope = 'document.body') =>
  cdp.evaljs(`(() => {
    const root = document.querySelector(${JSON.stringify(scope)}) || document.body;
    const hits = [...root.querySelectorAll('button,[role=button],[role=option],[role=menuitem],a,span,div')]
      .filter((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && (el.innerText || '').trim() === ${JSON.stringify(text)};
      })
      .sort((a, b) => {
        const ra = a.getBoundingClientRect();
        const rb = b.getBoundingClientRect();
        return ra.width * ra.height - rb.width * rb.height;
      });
    if (!hits.length) return null;
    const r = hits[0].getBoundingClientRect();
    return [r.x + r.width / 2, r.y + r.height / 2];
  })()`);

// The aside panel slides in, so a rect read too early points at where the control used to
// be. Wait until the rect stops moving, then click where it actually is.
const clickExact = async (text, scope = 'document.body', { settleMs = 300, timeoutMs = 8000 } = {}) => {
  const deadline = Date.now() + timeoutMs;
  let last = null;
  let stableSince = Date.now();
  while (Date.now() < deadline) {
    const rect = await rectOfExact(text, scope);
    if (rect) {
      if (last && Math.abs(last[0] - rect[0]) < 0.5 && Math.abs(last[1] - rect[1]) < 0.5) {
        if (Date.now() - stableSince >= settleMs) {
          await cdp.click(rect[0], rect[1]);
          return rect;
        }
      } else {
        stableSince = Date.now();
      }
      last = rect;
    } else {
      last = null;
      stableSince = Date.now();
    }
    await cdp.sleep(100);
  }
  throw new Error(`no stable element with text ${JSON.stringify(text)} in ${scope}`);
};

// The credential popover is the one control that does not always open on the first click of
// a freshly mounted panel, so retry the real click and only then fall back to a DOM click.
const openCredentialPopover = async () => {
  for (let attempt = 1; attempt <= 4; attempt += 1) {
    try {
      await clickExact('Key, Certificate, Local Key File', PANEL, { timeoutMs: 3000 });
    } catch (_) {
      // the trigger itself was not found yet; keep trying
    }
    const deadline = Date.now() + 1500;
    while (Date.now() < deadline) {
      if (await rectOfExact('Local Key File')) return { via: 'click', attempt };
      await cdp.sleep(150);
    }
  }
  await cdp.evaljs(`(() => {
    const panel = document.querySelector(${JSON.stringify(PANEL)});
    const button = panel && [...panel.querySelectorAll('button')]
      .find((b) => (b.innerText || '').trim() === 'Key, Certificate, Local Key File');
    if (!button) throw new Error('no credential trigger in the host panel');
    button.click();
    return true;
  })()`);
  await waitForText('Local Key File', 'document.body', 4000);
  return { via: 'dom-click', attempt: 5 };
};

const screenshot = async (file) => {
  const reply = await cdp.send('Page.captureScreenshot', { format: 'png' });
  if (reply.result && reply.result.data) writeFileSync(file, Buffer.from(reply.result.data, 'base64'));
};

const textVisible = (text, scope = 'document.body') =>
  cdp.evaljs(`(() => {
    const root = document.querySelector(${JSON.stringify(scope)}) || document.body;
    return [...root.querySelectorAll('button,[role=button],[role=option],[role=menuitem],a,span,div')]
      .some((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && (el.innerText || '').trim() === ${JSON.stringify(text)};
      });
  })()`);

const waitForText = async (text, scope = 'document.body', timeoutMs = 5000) => {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await textVisible(text, scope)) return true;
    await cdp.sleep(150);
  }
  throw new Error(`timed out waiting for text ${JSON.stringify(text)} in ${scope}`);
};

// A failed host leaves its panel (and maybe a popover) open; close both before the next one.
const closePanel = async () => {
  await cdp.key('Escape', 27);
  await cdp.sleep(300);
  if (!(await panelOpen())) return true;
  const rect = await cdp.evaljs(`(() => {
    const panel = document.querySelector(${JSON.stringify(PANEL)});
    const svg = panel && panel.querySelector('svg.lucide-x');
    const button = svg && svg.closest('button');
    if (!button) return null;
    const r = button.getBoundingClientRect();
    return [r.x + r.width / 2, r.y + r.height / 2];
  })()`);
  if (rect) {
    await cdp.click(rect[0], rect[1]);
    await cdp.sleep(500);
  }
  return !(await panelOpen());
};

const pressEnter = async (placeholder) => {
  await cdp.evaljs(`(() => {
    const el = [...document.querySelectorAll('input')].find((e) => (e.getAttribute('placeholder') || '') === ${JSON.stringify(placeholder)});
    if (!el) throw new Error('no input with placeholder ' + ${JSON.stringify(placeholder)});
    el.focus();
    return true;
  })()`);
  await cdp.key('Enter', 13);
};

try {
  // The Vault can be on another page; Hosts is where New Host lives.
  const hasNewHost = await cdp.evaljs(`(() => [...document.querySelectorAll('button')]
    .some((el) => (el.innerText || '').trim() === 'New Host' && el.getBoundingClientRect().width > 0))()`);
  if (!hasNewHost) {
    await cdp.clickText('Hosts', { exact: true });
    await cdp.sleep(1200);
  }

  for (const host of hosts) {
    const entry = { label: host.label, saved: false, keyPathListed: false, rowVisible: false };
    report.hosts.push(entry);
    try {
      if (await panelOpen() && !(await closePanel())) {
        throw new Error('a previous host panel is still open');
      }
      await cdp.clickText('New Host', { exact: true });
      await waitFor(`!!document.querySelector(${JSON.stringify(PANEL)})`, 'the New Host panel');
      await cdp.sleep(400);

      await fill('Label (e.g., Production Server)', host.label);
      await fill('IP or Hostname', host.hostname);
      await fillPort(host.port);
      await fill('Username', host.username);

      if (host.keyPath) {
        entry.credentialTrigger = await openCredentialPopover();
        await clickExact('Local Key File');
        await waitFor(`[...document.querySelectorAll('input')].some((e) => (e.getAttribute('placeholder') || '') === '~/.ssh/id_ed25519')`, 'the key path input');
        await fill('~/.ssh/id_ed25519', host.keyPath);
        await pressEnter('~/.ssh/id_ed25519');
        await waitFor(
          `[...document.querySelectorAll(${JSON.stringify(PANEL)} + ' *')].some((el) => (el.textContent || '').trim() === ${JSON.stringify(host.keyPath)})`,
          'the key path row',
        );
        entry.keyPathListed = true;
      }

      await clickExact('Save', PANEL);
      await waitFor(`!document.querySelector(${JSON.stringify(PANEL)})`, 'the panel to close');
      entry.saved = true;

      await cdp.sleep(600);
      entry.rowVisible = await cdp.evaljs(`document.body.innerText.includes(${JSON.stringify(host.label)})`);
      entry.windows = await pageUrls();
    } catch (error) {
      entry.error = String(error && error.message ? error.message : error);
      // Keep the frame that failed; it is the only evidence of what the panel looked like.
      try {
        await screenshot(`${reportPath}.fail-${report.hosts.length}.png`);
      } catch (_) {
        // a screenshot is best effort
      }
    }
  }

  report.viewport = await cdp.evaljs(`[window.innerWidth, window.innerHeight]`);
  report.finalListText = await cdp.evaljs(`document.body.innerText.slice(0, 2000)`);
} finally {
  writeFileSync(reportPath, JSON.stringify(report, null, 2));
  console.log(`seeded ${report.hosts.filter((h) => h.saved).length}/${hosts.length} hosts -> ${reportPath}`);
  cdp.close();
}
