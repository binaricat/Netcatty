#!/usr/bin/env node
// Connect one seeded host in the isolated Electron baseline and capture the terminal side
// panel's SSH history in its states, for a same-state comparison against GPUI.
//
//   node scripts/test-lab/electron-ssh-history-states.mjs <spec.json> <out-dir> [rows|empty]
//
// The spec is the same file seed-electron-hosts.mjs takes; the host whose history is
// expected to have rows is the first one, the empty-history host is the last one. The
// script seeds first (it runs the seeder against the same CDP port), then connects through
// the UI: select the host row, Connect, accept the host key, open the side panel, switch to
// History, capture the settled state, then hit Refresh and capture the loading frames.
//
// Preconditions: the loopback target from ssh-target.sh is running, and Electron was
// started with a loopback remote debugging port (see electron-cdp.mjs).

import { spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { connect } from './electron-cdp.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const specPath = process.argv[2] || process.env.NETCATTY_TESTLAB_HOST_SPEC;
const outDir = process.argv[3] || process.env.NETCATTY_TESTLAB_OUT || '.';
const state = process.argv[4] || process.env.NETCATTY_TESTLAB_STATE || 'rows';
if (!specPath) {
  console.error('usage: electron-ssh-history-states.mjs <spec.json> <out-dir> [rows|empty]');
  process.exit(2);
}
mkdirSync(outDir, { recursive: true });

const seedReport = join(outDir, `electron-seed-${state}.json`);
const seeded = spawnSync(process.execPath, [join(here, 'seed-electron-hosts.mjs'), specPath, seedReport], {
  stdio: 'inherit',
});
if (seeded.status !== 0) {
  console.error(`seeding failed with status ${seeded.status}`);
  process.exit(3);
}

const spec = JSON.parse(readFileSync(specPath, 'utf8'));
const hosts = spec.hosts || [];
// Each spec entry names the state (or states) it serves; fall back to position for older
// specs. The loading state is taken on the empty-history host on purpose: with rows on
// screen a refresh only spins the icon, while an empty panel shows the loading placeholder.
const host = hosts.find((h) => h.state === state || (Array.isArray(h.states) && h.states.includes(state)))
  || (state === 'empty' ? hosts[hosts.length - 1] : hosts[0]);

const cdp = await connect();
const report = { state, host, steps: [], viewport: null, buttons: [], panelText: '' };
const step = (name, extra = {}) => {
  report.steps.push({ ...extra, name, at: new Date().toISOString() });
  console.log(name);
};

const shot = async (name) => {
  const reply = await cdp.send('Page.captureScreenshot', { format: 'png' });
  if (!reply.result || !reply.result.data) throw new Error(`screenshot ${name} returned no data`);
  const file = join(outDir, name);
  writeFileSync(file, Buffer.from(reply.result.data, 'base64'));
  return file;
};

const rectOfExact = (text, scope = 'document.body') =>
  cdp.evaljs(`(() => {
    const root = document.querySelector(${JSON.stringify(scope)}) || document.body;
    const hits = [...root.querySelectorAll('button,[role=button],[role=option],[role=menuitem],[role=tab],a,span,div')]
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

const waitForText = async (text, scope = 'document.body', timeoutMs = 20000) => {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await rectOfExact(text, scope)) return true;
    await cdp.sleep(200);
  }
  throw new Error(`timed out waiting for text ${JSON.stringify(text)}`);
};

const clickText = async (text, scope = 'document.body', timeoutMs = 10000) => {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const rect = await rectOfExact(text, scope);
    if (rect) {
      await cdp.click(rect[0], rect[1]);
      return rect;
    }
    await cdp.sleep(200);
  }
  throw new Error(`no visible element with text ${JSON.stringify(text)} in ${scope}`);
};

// Tool buttons in the terminal chrome carry an accessible name rather than visible text.
const rectOfTool = (needle) =>
  cdp.evaljs(`(() => {
    const wanted = ${JSON.stringify(needle.toLowerCase())};
    const hits = [...document.querySelectorAll('button,[role=button],[role=tab]')]
      .filter((el) => {
        const r = el.getBoundingClientRect();
        if (r.width <= 0 || r.height <= 0) return false;
        const names = [el.getAttribute('aria-label'), el.getAttribute('title'), (el.innerText || '').trim()]
          .filter(Boolean).map((s) => s.toLowerCase());
        return names.some((n) => n === wanted || n.includes(wanted));
      })
      .sort((a, b) => {
        const ra = a.getBoundingClientRect();
        const rb = b.getBoundingClientRect();
        return ra.width * ra.height - rb.width * rb.height;
      });
    if (!hits.length) return null;
    const r = hits[0].getBoundingClientRect();
    return [r.x + r.width / 2, r.y + r.height / 2, (hits[0].getAttribute('aria-label') || hits[0].getAttribute('title') || (hits[0].innerText || '').trim()).slice(0, 40)];
  })()`);

const clickTool = async (needle, fallback, timeoutMs = 15000) => {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const rect = await rectOfTool(needle);
    if (rect) {
      await cdp.click(rect[0], rect[1]);
      return { via: 'dom', name: rect[2], at: [rect[0], rect[1]] };
    }
    await cdp.sleep(250);
  }
  if (fallback) {
    await cdp.click(fallback[0], fallback[1]);
    return { via: 'coordinates', at: fallback };
  }
  throw new Error(`no tool button matching ${JSON.stringify(needle)}`);
};

try {
  report.viewport = await cdp.evaljs(`[window.innerWidth, window.innerHeight]`);

  await clickText(host.label);
  step('host-selected');

  // Clicking a host row starts the connection on its own; a Connect button is only the
  // fallback for a build where the row merely selects.
  let dialogSeen = false;
  let connectClicked = false;
  const dialogDeadline = Date.now() + 25000;
  while (Date.now() < dialogDeadline && !dialogSeen) {
    if (await rectOfExact('Add and continue')) {
      dialogSeen = true;
      break;
    }
    if (!connectClicked && (await rectOfExact('Connect'))) {
      await clickText('Connect');
      connectClicked = true;
      step('connect-clicked');
      await cdp.sleep(3000);
    }
    await cdp.sleep(300);
  }
  if (!dialogSeen) throw new Error('the host key dialog never appeared');
  await clickText('Add and continue');
  step('host-key-accepted');
  await cdp.sleep(6000);
  report.connectedShot = await shot(`electron-${state}-connected.png`);

  report.buttons = await cdp.evaljs(`[...document.querySelectorAll('button,[role=button],[role=tab]')]
    .filter((el) => el.getBoundingClientRect().width > 0)
    .slice(0, 120)
    .map((el) => {
      const r = el.getBoundingClientRect();
      return {
        name: (el.getAttribute('aria-label') || el.getAttribute('title') || (el.innerText || '').trim()).slice(0, 40),
        rect: [Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)],
      };
    })`);
  step('terminal-buttons-dumped', { count: report.buttons.length });

  report.panelTool = await clickTool('scripts', [1357, 53]);
  await cdp.sleep(2500);
  step('side-panel-opened', report.panelTool);
  report.historyTool = await clickTool('history', [98, 53]);
  await cdp.sleep(2500);
  step('history-opened', report.historyTool);

  report.panelText = await cdp.evaljs(`document.body.innerText.slice(0, 3000)`);
  report.settled = await shot(`electron-${state}-settled.png`);
  step('settled-captured');

  if (state === 'loading') {
    // Rows are on screen. Swap the history file for a FIFO with no writer and refresh: both
    // apps read history with `tail -n` over an exec channel, so the read stays open and the
    // panel holds its loading state until the fixture is released into the FIFO.
    report.hold = spawnSync('bash', [join(here, 'ssh-target.sh'), 'hold', host.username], { stdio: 'inherit' }).status;
    step('history-held', { status: report.hold });
    await cdp.sleep(800);
    const heldRefresh = await rectOfTool('refresh');
    if (heldRefresh) {
      await cdp.click(heldRefresh[0], heldRefresh[1]);
      step('refresh-clicked', { at: [heldRefresh[0], heldRefresh[1]] });
    } else {
      await cdp.click(398, 87);
      step('refresh-clicked-by-coordinates');
    }
    await cdp.sleep(2500);
    report.loadingShot = await shot(`electron-${state}-held.png`);
    report.loadingText = await cdp.evaljs(`document.body.innerText.slice(0, 3000)`);
    step('loading-captured');
    report.release = spawnSync('bash', [join(here, 'ssh-target.sh'), 'release', host.username], {
      stdio: 'inherit',
      timeout: 200000,
    }).status;
    step('fifo-released', { status: report.release });
    await cdp.sleep(4000);
    report.afterRelease = await shot(`electron-${state}-released.png`);
    report.afterReleaseText = await cdp.evaljs(`document.body.innerText.slice(0, 3000)`);
    step('released-captured');
    // Leave the target as it was: a drained FIFO would stall the next connection to it.
    report.restore = spawnSync('bash', [join(here, 'ssh-target.sh'), 'restore', host.username], { stdio: 'inherit' }).status;
    step('history-restored', { status: report.restore });
    writeFileSync(join(outDir, `electron-${state}-report.json`), JSON.stringify(report, null, 2));
    console.log(`report -> ${join(outDir, `electron-${state}-report.json`)}`);
    cdp.close();
    process.exit(0);
  }

  const refresh = await rectOfTool('refresh');
  if (refresh) {
    await cdp.click(refresh[0], refresh[1]);
    step('refresh-clicked', { at: [refresh[0], refresh[1]] });
  } else {
    await cdp.click(398, 87);
    step('refresh-clicked-by-coordinates');
  }
  report.loading = [];
  for (let i = 0; i < 4; i += 1) {
    report.loading.push(await shot(`electron-${state}-loading-${i}.png`));
    await cdp.sleep(120);
  }
  step('loading-captured', { frames: report.loading.length });
} catch (error) {
  report.error = String(error && error.message ? error.message : error);
  try {
    report.failureShot = await shot(`electron-${state}-failure.png`);
  } catch (_) {
    // best effort
  }
} finally {
  const file = join(outDir, `electron-${state}-report.json`);
  writeFileSync(file, JSON.stringify(report, null, 2));
  console.log(`report -> ${file}`);
  cdp.close();
}
