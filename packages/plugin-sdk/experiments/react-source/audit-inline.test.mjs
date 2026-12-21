import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';

import { auditSources } from './audit.mjs';
import { createElement as h } from './author-react.mjs';
import { registerHostReactView } from './runtime.mjs';

async function inspect(t, source) {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(join(dir, 'example.tsx'), source);
  const diagnostics = [];
  await auditSources(dir, ['example.tsx'], diagnostics);
  return diagnostics.map(({ line, feature }) => [line, feature]);
}

test('checks literal alternatives and optional declarations in JSX without running their conditions', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `<main>
<span style={{fontWeight: active ? 600 : 400, flex: 1}}/>
<span style={{color: check() ? '#ff0000' : warning ? '#ffaa00' : undefined}}/>
<table><tbody><tr style={selected ? { opacity: 0.7 } : undefined}/></tbody></table>
<div style={(selected ? {marginLeft: -2} : null)}/>
<div style={{width: active ? '100%' : 'auto', display: active ? 'flex' : 'grid'}}/>
</main>`,
    ),
    [],
  );
});

test('retains unresolved, shadowed and unsupported alternatives with author locations', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `function shadow(undefined) { return <tr style={selected ? { opacity: 0.7 } : undefined}/> }
const e=<section>
<div style={{background: active ? '#fff' : palette(), fontWeight: active ? 600 : 900}}/>
<div style={{color: active ? 'var(--missing)' : undefined}}/>
<span style={enabled ? { opacity: .7 } : loadStyle()}/>
<div style={enabled ? { width: '100%' } :
 { width: '120%', ...other }}/>
<span style={{paddingLeft: enabled ? -1 : 3}}/>
</section>`,
    ),
    [
      [1, 'tr.style'],
      [3, 'div.style.background'],
      [3, 'div.style.font-weight'],
      [4, 'div.style.color'],
      [5, 'span.style'],
      [7, 'div.style'],
      [7, 'div.style.width'],
      [8, 'span.style.padding-left'],
    ],
  );
});

test('checks combinations of dependent declarations and reports each unsupported site once', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `<main>
<div style={{'--tint': hot ? '#f00' : '#000', color: 'var(--tint)'}}/>
<div style={{'--tint': hot ? '#f00' : '2px', color: 'var(--tint)', opacity: ok ? 0 : 1}}/>
<div style={{borderTop: first ? '1px solid #f00' : undefined, borderBottom: last ? '1px solid #00f' : undefined}}/>
</main>`,
    ),
    [
      [3, 'div.style.color'],
      [4, 'div.style.border-top'],
      [4, 'div.style.border-bottom'],
    ],
  );
});

test('unbounded combinations stay on the review list', async (t) => {
  const fields = Array.from({ length: 64 }, (_, i) => `'--x${i}': value${i} ? 1 : 0`).join(', ');
  assert.deepEqual(await inspect(t, `<div style={{${fields}}}/>`), [[1, 'div.style']]);
});

test('accepted inline weights, row opacity and deleted text reach the view as authored', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `<main><s>Previous</s><del><span>Prior</span></del><span style={{fontWeight: active ? 600 : 500}}>New</span></main>`,
    ),
    [],
  );
  for (const active of [true, false]) {
    let receive;
    const messages = [];
    const view = registerHostReactView(
      {
        onDidReceiveMessage(_, fn) {
          receive = fn;
          return {
            dispose() {
              receive = undefined;
            },
          };
        },
        postMessage(_, message) {
          messages.push(message);
        },
      },
      'example',
      () =>
        h(
          'main',
          {},
          h('s', {}, 'Previous'),
          h('del', {}, h('span', {}, 'Prior')),
          h('span', { style: { fontWeight: active ? 600 : 500 } }, 'New'),
          h(
            'table',
            {},
            h('tbody', {}, h('tr', { style: active ? { opacity: 0.7 } : undefined }, h('td', {}, 'Data'))),
          ),
        ),
      [],
    );
    try {
      receive({ kind: 'host-ui.open', instanceId: 'example' });
      const [previous, prior, current, table] = messages.at(-1).ops[0].node.children;
      assert.equal(previous.props.strikethrough, true);
      assert.equal(prior.children[0].props.strikethrough, true);
      assert.equal(current.props.weight, active ? 'semibold' : 'medium');
      assert.equal(table.children[0].children[0].props.layout.opacity, active ? 0.7 : undefined);
    } finally {
      receive({ kind: 'host-ui.close', instanceId: 'example' });
      view.dispose();
    }
  }
});
