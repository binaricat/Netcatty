#!/usr/bin/env node
// Same-state comparison for the QIS-64 import numbers on the Electron baseline: the isolated
// profile already holds one host (seeded through the UI by seed-electron-hosts.mjs), and this
// script imports one CSV through the real import dialog, then reports what the user is shown.
//
//   node scripts/test-lab/electron-import-stats.mjs <csv-path> <report.json>
//
// The file picker is a hidden `<input type="file">` (`ImportVaultDialog.tsx`), so the file is
// injected with `DOM.setFileInputFiles` instead of driving a native dialog.

import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { connect } from './electron-cdp.mjs';

const positional = process.argv.slice(2).filter((arg) => !arg.startsWith('--'));
const flag = (name) => process.argv.includes(`--${name}`);
const option = (name) => {
  const index = process.argv.indexOf(`--${name}`);
  return index >= 0 ? process.argv[index + 1] : null;
};
const csvPath = positional[0];
const reportPath = positional[1] || 'electron-import-stats.report.json';
// --format csv|rdp|finalshell|securecrt (default csv), --files a,b for a multi-file pick and
// --folder for the folder source of the SecureCRT / FinalShell cards.
const format = option('format') || 'csv';
const files = option('files') ? option('files').split(',').filter(Boolean) : [csvPath];
const folder = flag('folder');
if (!csvPath && files.length === 0) {
  console.error('usage: electron-import-stats.mjs <file> [report.json] [--format rdp] [--files a,b] [--folder]');
  process.exit(2);
}

const cdp = await connect();
const report = { csvPath, format, files, folder, steps: [], toast: null, progress: null, hosts: null, errors: [] };

const waitFor = async (expression, what, timeoutMs = 12000) => {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await cdp.evaljs(expression)) return true;
    await cdp.sleep(150);
  }
  throw new Error(`timed out waiting for ${what}`);
};

const centreOf = (expression) =>
  cdp.evaljs(`(() => {
    const el = ${expression};
    if (!el) return null;
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return null;
    return [r.x + r.width / 2, r.y + r.height / 2];
  })()`);

const visibleText = (text) =>
  cdp.evaljs(`(() => {
    const wanted = ${JSON.stringify(text)};
    return [...document.querySelectorAll('button,[role=button],[role=menuitem],a,span,div')]
      .some((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && (el.innerText || '').trim() === wanted;
      });
  })()`);

const readToast = () =>
  cdp.evaljs(`(() => {
    // ToastContainer is the z-[9999] bottom-right stack; the import progress panel is a
    // different floating panel in the same corner.
    const container = [...document.querySelectorAll('div')]
      .find((el) => el.className && typeof el.className === 'string'
        && el.className.includes('bottom-4') && el.className.includes('right-4')
        && el.className.includes('z-[9999]'));
    if (!container) return null;
    const r = container.getBoundingClientRect();
    const items = [...container.children].map((el) => {
      const ir = el.getBoundingClientRect();
      return { text: (el.innerText || '').trim(), rect: [Math.round(ir.x), Math.round(ir.y), Math.round(ir.width), Math.round(ir.height)] };
    });
    return { rect: [Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)], items };
  })()`);

const readProgressSummary = () =>
  cdp.evaljs(`(() => {
    const hit = [...document.querySelectorAll('p,div,span')]
      .find((el) => /Imported \\d+ hosts; skipped \\d+; duplicates \\d+\\./.test(el.innerText || ''));
    const stage = [...document.querySelectorAll('h2,span,div')]
      .map((el) => (el.innerText || '').trim())
      .find((text) => ['Reading file', 'Parsing hosts', 'Preparing changes', 'Saving hosts', 'Import complete', 'Import failed'].includes(text));
    return { summary: hit ? (hit.innerText || '').trim() : null, stage: stage || null };
  })()`);

const screenshot = async (file) => {
  const reply = await cdp.send('Page.captureScreenshot', { format: 'png' });
  if (reply.result && reply.result.data) writeFileSync(file, Buffer.from(reply.result.data, 'base64'));
};

try {
  // 1. New Host menu (the chevron next to the New Host button) -> Import.
  const dialogOpen = await cdp.evaljs(`!!document.querySelector('[data-import-format="${format}"]')`);
  if (!dialogOpen) {
    const chevron = await centreOf(`(() => {
      const button = [...document.querySelectorAll('button')]
        .find((el) => (el.innerText || '').trim() === 'New Host' && el.getBoundingClientRect().width > 0);
      return button ? button.nextElementSibling : null;
    })()`);
    if (!chevron) throw new Error('no New Host chevron');
    await cdp.click(chevron[0], chevron[1]);
    report.steps.push({ step: 'open-new-host-menu', chevron });
    await cdp.sleep(500);

    const importItem = await centreOf(`(() => [...document.querySelectorAll('button,[role=menuitem]')]
      .find((el) => (el.innerText || '').trim() === 'Import' && el.getBoundingClientRect().width > 0))()`);
    if (!importItem) throw new Error('no Import menu item');
    await cdp.click(importItem[0], importItem[1]);
    report.steps.push({ step: 'open-import-dialog', importItem });
  } else {
    report.steps.push({ step: 'import-dialog-already-open' });
  }
  await waitFor(`!!document.querySelector('[data-import-format="${format}"]')`, 'the import dialog');

  // 2. Pick the format: the card click opens the native picker, the files come from CDP.
  const card = await centreOf(`document.querySelector('[data-import-format="${format}"]')`);
  await cdp.click(card[0], card[1]);
  report.steps.push({ step: 'click-format-card', format, card });
  await cdp.sleep(600);

  if (folder) {
    // SecureCRT / FinalShell ask for a folder or a single file first; take the folder option.
    const prompt = await cdp.evaljs(`!!document.querySelector('[data-import-source-prompt="${format}"]')`);
    if (prompt) {
      const folderOption = await centreOf(`(() => {
        const root = document.querySelector('[data-import-source-prompt="${format}"]');
        return root ? root.querySelector('button') : null;
      })()`);
      if (!folderOption) throw new Error('no folder option in the source prompt');
      await cdp.click(folderOption[0], folderOption[1]);
      report.steps.push({ step: 'click-folder-option', folderOption });
      await cdp.sleep(600);
    }
  }

  const doc = await cdp.send('DOM.getDocument', { depth: -1 });
  const node = await cdp.send('DOM.querySelector', {
    nodeId: doc.result.root.nodeId,
    // The page holds other hidden file inputs (notes import); take the one inside the dialog.
    selector: '[role=dialog] input[type=file]',
  });
  if (!node.result || !node.result.nodeId) throw new Error('no file input in the import dialog');
  await cdp.send('DOM.setFileInputFiles', { files, nodeId: node.result.nodeId });
  report.steps.push({ step: 'set-file-input-files', nodeId: node.result.nodeId, files });

  // The native picker may still be open; close it so the screenshots show the app only.
  try {
    execFileSync('xdotool', ['key', '--clearmodifiers', 'Escape'], {
      env: { ...process.env, DISPLAY: process.env.DISPLAY || ':96' },
      stdio: 'ignore',
    });
  } catch (_) {
    report.errors.push('could not close the native file picker with xdotool');
  }

  // 3. The completion toast: when it appears, what it says, where it sits and how long it stays.
  const toastDeadline = Date.now() + 30000;
  let toast = null;
  while (Date.now() < toastDeadline && !toast) {
    toast = await readToast();
    if (!toast || toast.items.length === 0) toast = null;
    if (!toast) await cdp.sleep(150);
  }
  if (toast) {
    const appeared = Date.now();
    report.toast = { ...toast, appearedAt: appeared };
    report.progress = await readProgressSummary();
    await screenshot(`${reportPath}.toast.png`);
    let gone = null;
    while (Date.now() - appeared < 12000) {
      const now = await readToast();
      if (!now || now.items.length === 0) {
        gone = Date.now() - appeared;
        break;
      }
      await cdp.sleep(100);
    }
    report.toast.lifetimeMs = gone;
    report.toast.autoDismissed = gone !== null;
  } else {
    report.errors.push('no completion toast appeared');
    report.progress = await readProgressSummary();
  }

  // 4. What landed in the vault, read from the Hosts list.
  await cdp.sleep(800);
  report.hosts = await cdp.evaljs(`(() => {
    const text = document.body.innerText;
    const entries = (text.match(/\\d+ entries/) || [null])[0];
    const hostnames = ['alpha.example.com', 'beta.example.com'].filter((name) => text.includes(name));
    return { entries, hostnames, text: text.replace(/\\n+/g, ' | ').slice(0, 1200) };
  })()`);
  await screenshot(`${reportPath}.after.png`);
} catch (error) {
  report.errors.push(String(error && error.message ? error.message : error));
  try {
    await screenshot(`${reportPath}.fail.png`);
  } catch (_) {
    // best effort
  }
} finally {
  writeFileSync(reportPath, JSON.stringify(report, null, 2));
  console.log(`electron import report -> ${reportPath}`);
  cdp.close();
}
