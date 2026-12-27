// Run only the locally built, trusted V1 example in a test DOM.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { setImmediate as tick } from 'node:timers/promises';

const root = resolve(process.argv[2]);
const work = resolve(process.argv[3]);
const require = createRequire(join(root, 'package.json'));
const { JSDOM } = require('jsdom');
const { validatePluginMutationBatch } = require('./packages/plugin-sdk/test/fixtures/pluginRemoteTreePolicy.cjs');
const { extractPluginPackage } = await import(pathToFileURL(join(root, 'packages/plugin-cli/dist/index.js')));
const stage = join(work, 'reference');
await extractPluginPackage(join(work, 'electron.ncpkg'), stage);
const dom = new JSDOM('<!doctype html><body></body>', {
  pretendToBeVisual: true,
  url: 'https://synthetic.invalid/',
});
for (const key of [
  'window',
  'document',
  'navigator',
  'Element',
  'HTMLElement',
  'Node',
  'Event',
  'HTMLInputElement',
  'HTMLTextAreaElement',
  'HTMLSelectElement',
  'MutationObserver',
  'MouseEvent',
  'KeyboardEvent',
  'CustomEvent',
]) {
  Object.defineProperty(globalThis, key, { value: dom.window[key], configurable: true });
}
const listeners = new Set();
const subscriptions = [];
let batches = 0;
const context = {
  subscriptions: { add: (d) => subscriptions.push(d) },
  views: {
    onDidReceiveMessage(_, fn) {
      listeners.add(fn);
      return { dispose: () => listeners.delete(fn) };
    },
    postMessage(_, msg) {
      validatePluginMutationBatch(msg.mutations);
      batches++;
    },
  },
};
async function send(kind) {
  for (const f of listeners)
    f({ kind, instanceId: 'notebook', stateScope: 'com.netcatty.source-notebook.vault' });
  await tick();
}
function find(name) {
  return Array.from(document.querySelectorAll('button')).find(
    (button) => (button.title || button.textContent) === name,
  );
}
async function click(name) {
  const button = find(name);
  assert.ok(button && !button.disabled, name);
  button.click();
  await tick();
}
async function input(value) {
  const [field, ...rest] = document.querySelectorAll('input');
  assert.ok(field && rest.length === 0);
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field, value);
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await tick();
}
async function editorKey(key, extra = {}) {
  document.querySelector('input').dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, ...extra }));
  await tick();
}
try {
  const plugin = await import(pathToFileURL(join(stage, 'browser.js')));
  await plugin.default.activate(context);
  await send('host-ui.open');
  await click('Add note');
  await input('Keyboard note');
  await editorKey('Enter');
  assert.ok(find('Cancel'));
  await editorKey('Enter', { ctrlKey: true });
  await click('Edit Keyboard note');
  await input('Do not keep');
  await editorKey('Escape');
  await click('Delete Keyboard note');
  await click('Add note');
  await input('  ');
  assert.ok(find('Save').disabled);
  await input('x'.repeat(81));
  assert.ok(find('Save').disabled);
  await click('Cancel');
  await click('Add note');
  await input('  City map  ');
  await click('Save');
  await click('Edit City map');
  await input('Discard me');
  await click('Cancel');
  await click('Edit City map');
  assert.equal(document.querySelector('input').value, 'City map');
  await input('City guide');
  await click('Save');
  await input('GUIDE');
  assert.ok(find('Edit City guide') && !find('Edit Pack a sketchbook'));
  await input('absent');
  assert.match(document.body.textContent, /No matching notes/);
  await input('');
  await click('Delete City guide');
  await click('Delete Pack a sketchbook');
  assert.match(document.body.textContent, /No notes yet/);
  for (let i = 0; i < 32; i++) {
    await click('Add note');
    await input('Page ' + i);
    await click('Save');
  }
  assert.ok(find('Add note').disabled);
  await click('Delete Page 0');
  assert.equal(find('Add note').disabled, false);
  await send('host-ui.close');
  assert.equal(document.body.childElementCount, 0);
  assert.ok(batches > 0);
  console.log('V1 notebook interaction checks passed');
} finally {
  subscriptions.reverse().forEach((s) => s.dispose());
  dom.window.close();
  assert.equal(listeners.size, 0);
}
