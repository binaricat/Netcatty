// Run the original React component independently of GPUI and the source builder.
// Accept only the two explicit modes so an upstream failure cannot silently pass.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const [sdk, source, mode] = process.argv.slice(2);
assert(sdk && source && ['original', 'fixed'].includes(mode));
const { JSDOM } = createRequire(resolve(sdk, 'package.json'))('jsdom');
const dom = new JSDOM('<div id="root"></div>');
globalThis.window = dom.window;
globalThis.document = dom.window.document;
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
const lib = createRequire(resolve(source, 'package.json'));
const { act, createElement: h, useState } = lib('react');
const { createRoot } = lib('react-dom/client');
const load = file => lib('tsx/cjs/api').require(resolve(source, file), import.meta.filename);
const Tab = load('src/ui/tabs/HealthChecksTab.tsx').default;
const t = load('src/domain/i18n.ts').createTranslator('en');
const checks = ['a', 'b', 'c'].map(id => ({
  id, name: id, hostId: 'fixture', kind: 'http', target: 'http://fixture.invalid/', enabled: true,
}));
const engine = {
  async runHealthCheck(_, check) {
    return { checkId: check.id, ok: true, statusText: 'HTTP 204', checkedAt: Date.now(), latencyMs: 3 };
  },
};
function Fixture() {
  const [items, save] = useState(checks);
  return h(Tab, {
    host: { hostId: 'fixture' }, checks: items, engine, locale: 'en', t,
    now: Date.now(), onSaveHostChecks: (_, next) => save(next),
  });
}
async function click(label) {
  const button = [...document.querySelectorAll('button')].find(b => b.textContent.trim() === label);
  assert(button && !button.disabled, label);
  await act(async () => button.click());
}
const root = createRoot(document.getElementById('root'));
try {
  await act(async () => root.render(h(Fixture)));
  await click('Run All Checks');
  for (let count = 3; count >= 0; count--) {
    if (count < 3) await click('Delete');
    assert.equal(document.querySelectorAll('.nm-alert-row').length, count);
    const summary = document.querySelector('.nm-micro-pill:last-child .nm-micro-val').textContent;
    console.log(mode, summary);
    assert.equal(summary, (mode === 'original' ? 3 : count) + ' / ' + count + ' OK');
  }
} finally {
  await act(async () => root.unmount());
  dom.window.close();
}
