// Run the original React component independently of GPUI and the source builder.
// Accept only the two explicit modes so an upstream failure cannot silently pass.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const [sdk, source, mode] = process.argv.slice(2);
assert(sdk && source && ['original', 'fixed'].includes(mode));
const { JSDOM } = createRequire(resolve(sdk, 'package.json'))('jsdom');
const dom = new JSDOM('<div id="root"></div>', { url: "https://fixture.invalid/" });
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
const lib = createRequire(resolve(source, 'package.json'));
const { act, createElement: h } = lib('react');
const { createRoot } = lib('react-dom/client');
const load = file => lib("tsx/esm/api").tsImport(resolve(source, file), import.meta.url);
for (const key of ["HTMLElement","customElements","Element","Node","MutationObserver","Event","CustomEvent"]) globalThis[key] = dom.window[key];
const { MonitorWorkbench } = await load('src/ui/MonitorWorkbench.tsx');
globalThis.window = dom.window; globalThis.document = dom.window.document;
const ids = ['hb_fixture_east_1', 'hb_fixture_west_2', 'hb_fixture_removed'];
const metadata = label => ({ label, hostname: label + '.invalid', port: 3389, protocol: 'rdp', username: '' });
const records = {
  'monitor:panels': [{ id: 'one', name: 'Lab', hostIds: [...ids, 'hb_bad'] }],
  'monitor:hosts': Object.fromEntries(ids.map(id => [id, { hostBindingToken: id, ...metadata(id) }])),
};
const requests = [], reads = [];
let finish;
const gate = new Promise(resolve => { finish = resolve; });
const context = {
  views: {}, environment: { locale: 'en' },
  logger: { warn() {}, debug() {} },
  storage: { async get(key) { return records[key]; }, async compareAndSetMany() { return true; } },
  vault: {
    async resolveHostBindings({ hostBindingTokens }) {
      reads.push(hostBindingTokens);
      if (reads.length === 1) { await gate; throw Error('offline'); }
      if (reads.length === 2) return { hosts: [
        { hostBindingToken: ids[0], metadata: metadata('East'), status: 'available' },
        { hostBindingToken: ids[2], status: 'revoked' },
      ] };
      return { hosts: [{ hostBindingToken: ids[1], metadata: metadata('West'), status: 'available' }] };
    },
    async probeHost({ hostBindingToken }) {
      requests.push(hostBindingToken);
      return { reachable: true, checkedAt: Date.now(), protocol: 'rdp', port: 3389 };
    },
    async execHostCommand() { requests.push('unexpected exec'); throw Error('unexpected exec'); },
  },
};
const tick = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 35)); });
const button = () => [...document.querySelectorAll('button')].find(b => b.textContent.trim() === 'Retry host lookup');
const root = createRoot(document.getElementById('root'));
try {
  await act(async () => root.render(h(MonitorWorkbench, { context })));
  await tick();
  console.log('pending', requests);
  assert.deepEqual(reads, [mode === 'fixed' ? ids : records['monitor:panels'][0].hostIds]);
  if (mode === "fixed") assert.deepEqual(requests, []);
  await act(async () => finish());
  await tick();
  console.log('offline', requests, !!button());
  if (mode === 'original') {
    assert(!button());
    assert(requests.length > 0);
  } else {
    assert.deepEqual(requests, []);
    await act(async () => button().click());
    await tick();
    assert.deepEqual(requests, [ids[0]]);
    assert(document.body.textContent.includes('Reauthorize hosts'));
    await act(async () => button().click());
    await tick();
    assert.deepEqual(reads, [ids, ids, [ids[1]]]);
    assert.deepEqual(requests, ids.slice(0, 2));
    assert(!button());
    assert(document.body.textContent.includes('Reauthorize hosts'));
    console.log('recovered', requests);
    await act(async () => root.render(null));

    // One broken batch must not prevent a later batch from resolving.
    const many = Array.from({ length: 101 }, (_, index) => 'hb_fixture_long_' + index);
    records['monitor:panels'][0].hostIds = many;
    reads.length = requests.length = 0;
    context.vault.resolveHostBindings = async ({ hostBindingTokens }) => {
      reads.push(hostBindingTokens);
      if (reads.length === 1) throw Error('first batch failed');
      const row = id => ({ hostBindingToken: id, metadata: metadata(id), status: 'available' });
      if (reads.length === 2) return { hosts: [row(many[100]), row(many[0])] };
      return { hosts: [row(many[0]), row(many[0]), row(many[1])] };
    };
    await act(async () => root.render(h(MonitorWorkbench, { context })));
    await tick();
    assert.deepEqual(requests, [many[100]]);
    await act(async () => button().click());
    await tick();
    assert.deepEqual(reads, [many.slice(0, 100), many.slice(100), many.slice(0, 100)]);
    assert.deepEqual(requests, [many[100], many[1]]);
    assert(button());
    console.log('batch sizes', reads.map(batch => batch.length), 'sampled', requests);
  }
} finally {
  await act(async () => root.unmount());
  dom.window.close();
}
