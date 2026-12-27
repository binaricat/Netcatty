// Probe the Electron New Host panel and dump its fields, so seeding scripts can target
// real selectors instead of guessed coordinates. New Host opens an aside panel
// (`[data-section="host-details-panel"]`), not a dialog.
//
//   node scripts/test-lab/electron-host-dialog-probe.mjs [out.json]
//
// Requires Electron running with a loopback CDP port (see electron-cdp.mjs).

import { writeFileSync } from 'node:fs';
import { connect } from './electron-cdp.mjs';

const out = process.argv[2] || 'electron-host-dialog.json';
const cdp = await connect();
try {
  await cdp.sleep(1500);
  const before = await cdp.evaljs(`JSON.stringify([...document.querySelectorAll('button')]
    .map((b) => (b.innerText || b.getAttribute('aria-label') || '').trim())
    .filter(Boolean).slice(0, 60))`);
  const clicked = await cdp.clickText('New Host');
  await cdp.sleep(2000);
  const hasDialog = await cdp.evaljs(`!!document.querySelector('[data-section="host-details-panel"]')`);
  if (!hasDialog) {
    writeFileSync(out, JSON.stringify({ buttonsBefore: JSON.parse(before), clicked, error: 'no host panel after clicking New Host' }, null, 2));
    console.log('no host panel opened -> ' + out);
    cdp.close();
    process.exit(2);
  }
  const dialog = await cdp.evaljs(`(() => {
    const root = document.querySelector('[data-section="host-details-panel"]') || document.body;
    const rect = (el) => { const r = el.getBoundingClientRect(); return [Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)]; };
    const labelFor = (el) => {
      if (el.id) {
        const l = root.querySelector('label[for="' + el.id + '"]');
        if (l) return l.innerText.trim();
      }
      const wrapper = el.closest('label');
      if (wrapper) return wrapper.innerText.trim();
      const parent = el.parentElement;
      if (parent) {
        const l = parent.querySelector('label');
        if (l) return l.innerText.trim();
      }
      return '';
    };
    const fields = [...root.querySelectorAll('input,textarea,select,button,[role=combobox],[role=switch],[role=radio]')]
      .map((el) => ({
        tag: el.tagName.toLowerCase(),
        type: el.getAttribute('type') || '',
        id: el.id || '',
        name: el.getAttribute('name') || '',
        placeholder: el.getAttribute('placeholder') || '',
        ariaLabel: el.getAttribute('aria-label') || '',
        role: el.getAttribute('role') || '',
        text: (el.innerText || '').trim().slice(0, 60),
        label: labelFor(el),
        value: el.value === undefined ? '' : String(el.value).slice(0, 60),
        rect: rect(el),
      }));
    const labels = [...root.querySelectorAll('label,h1,h2,h3,p')]
      .map((el) => (el.innerText || '').trim().slice(0, 80))
      .filter(Boolean);
    return JSON.stringify({ dialogRect: rect(root), fields, labels });
  })()`);
  const payload = { buttonsBefore: JSON.parse(before), dialog: JSON.parse(dialog) };
  writeFileSync(out, JSON.stringify(payload, null, 2));
  console.log(`fields=${payload.dialog.fields.length} labels=${payload.dialog.labels.length} -> ${out}`);
} finally {
  cdp.close();
}
