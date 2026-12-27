// Exercise the original ServicesTab handlers separately from GPUI and SSH.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const [sdk, source, mode] = process.argv.slice(2);
assert(sdk && source && ['original', 'fixed'].includes(mode));
const { JSDOM } = createRequire(resolve(sdk, 'package.json'))('jsdom');
const dom = new JSDOM('<div id="root"></div>');
const lib = createRequire(resolve(source, 'package.json'));
const { act, createElement: h } = lib('react');
const { createRoot } = lib('react-dom/client');
globalThis.MutationObserver = dom.window.MutationObserver;
globalThis.Node = dom.window.Node;
globalThis.Element = dom.window.Element;
globalThis.HTMLElement = dom.window.HTMLElement;
globalThis.customElements = dom.window.customElements;
const load = file => lib('tsx/esm/api').tsImport(resolve(source, file), import.meta.url);
const Tab = (await load('src/ui/tabs/ServicesTab.tsx')).default;
const t = (await load('src/domain/i18n.ts')).createTranslator('en');
globalThis.window = dom.window;
globalThis.document = dom.window.document;
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
const pending = [];
const copied = [];
const engine = {
  async fetchServicesAndContainers() { return { services: [], containers: [] }; },
  fetchSystemLogs(_, source, lines, priority) {
    const call = Promise.withResolvers();
    pending.push({ ...call, source, lines, priority });
    return call.promise;
  },
};
const bridge = {
  async copyText(value, title) { copied.push({ value, title }); return true; },
};
function button(text) {
  const control = [...document.querySelectorAll('button')].find(b => b.textContent.trim() === text);
  assert(control, text);
  return control;
}
async function click(text) {
  assert(!button(text).disabled);
  await act(async () => button(text).click());
}
const root = createRoot(document.getElementById('root'));
try {
  await act(async () => root.render(h(Tab, { host: { hostId: 'fixture' }, osFamily: 'linux', engine, bridge, t })));
  for (const failure of [false, true]) {
    await click('System Logs');
    await click('syslog');
    const [old, current] = pending.splice(0);
    assert.equal(old.source, 'journald');
    assert.equal(current.source, 'syslog');
    await act(async () => current.resolve('syslog 新记录'));
    await act(async () => failure ? old.reject(Error('旧错误')) : old.resolve('旧内容'));
    await click('Copy Logs');
    const result = copied.pop();
    assert.equal(result.title, 'Copy Logs (System Logs (syslog))');
    assert.equal(result.value, mode === 'fixed' ? 'syslog 新记录' : failure ? '旧错误' : '旧内容');
    console.log(mode, result);
    await click('Close Logs');
  }
  await click('System Logs');
  await click('syslog');
  const [early, latest] = pending.splice(0);
  await act(async () => early.resolve('early'));
  assert.equal(button('Copy Logs').disabled, mode === 'fixed');
  await act(async () => latest.resolve('latest'));
  await click('Copy Logs');
  assert.equal(copied.pop().value, 'latest');
  console.log(mode, 'loading state checked');
  if (mode === 'fixed') {
    await click('Close Logs');
    const render = (osFamily, os) => act(async () => {
      root.render(h(Tab, { host: { hostId: 'fixture', os }, osFamily, engine, bridge, t }));
    });
    const sources = () => [...document.querySelectorAll('.nm-log-head button.nm-seg-btn')].map(b => b.textContent.trim());
    for (const [os, labels, initial] of [
      ['linux', ['journald', 'dmesg', 'syslog'], 'journald'],
      ['macos', ['macOS log', 'syslog', 'dmesg'], 'macos'],
      ...['freebsd', 'netbsd', 'openbsd'].map(os => [os, ['syslog', 'dmesg'], 'syslog']),
    ]) {
      await render(os);
      await click('System Logs');
      assert.deepEqual(sources(), labels);
      const call = pending.shift();
      assert.equal(call.source, initial);
      await act(async () => call.resolve(os));
      await click('Close Logs');
    }
    // The viewer can open before the first OS sample is received.
    await render('unknown', 'Darwin 25');
    await click('System Logs');
    const stale = pending.shift();
    assert.equal(stale.source, 'macos');
    await render('windows', 'Darwin 25');
    assert.deepEqual(sources(), ['Windows Event Log']);
    const current = pending.shift();
    assert.equal(current.source, 'windows');
    assert.equal(current.priority, 'warn');
    await act(async () => current.resolve('Windows 最新'));
    await act(async () => stale.resolve('过期记录'));
    await click('Copy Logs');
    assert.deepEqual(copied.pop(), { value: 'Windows 最新', title: 'Copy Logs (System Logs (windows))' });
    const priority = [...document.querySelectorAll('select')].find(el => el.value === 'warn');
    assert(priority);
    for (const value of ['err', 'all']) {
      await act(async () => {
        priority.value = value;
        priority.dispatchEvent(new dom.window.Event('change', { bubbles: true }));
      });
      const next = pending.shift();
      assert.equal(next.source, 'windows');
      assert.equal(next.priority, value);
      assert.equal(next.lines, 120);
      await act(async () => next.resolve(value));
    }
    assert.equal(pending.length, 0);
    console.log('Linux, Darwin, BSD and Windows sources, late OS detection and event priorities verified');
  }
} finally {
  await act(async () => root.unmount());
  dom.window.close();
}
