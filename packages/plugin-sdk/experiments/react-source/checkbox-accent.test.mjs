import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { useState } from 'react';
import { auditSources } from './audit.mjs';
import { createElement as h } from './author-react.mjs';
import { gcTest } from './gc-test.mjs';
import { bindEnvironment, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { probe } from './virtual-probe.mjs';

function palette(theme, themeTokens) {
  const rules = compileRules(`
    input[type="checkbox"] { accent-color: hsl(var(--primary)); }
    input[type="checkbox"].plain { accent-color: auto; }
  `, 'fields.css');
  let receive, tree;
  const views = {
    onDidReceiveMessage(_, listener) {
      receive = listener;
      return { dispose() { receive = null; } };
    },
    postMessage(_, event) { tree = event.ops[0].node; },
  };
  bindEnvironment(views, { theme, themeTokens });
  const view = registerHostReactView(views, 'schedule', () =>
    h('div', null,
      h('input', { type: 'checkbox', checked: true }),
      h('input', { type: 'checkbox', disabled: true }),
      h('input', { type: 'checkbox', className: 'plain' }),
      h('input', { type: 'text', style: { accentColor: '#f00' } }),
    ), rules);
  try {
    receive({ kind: 'host-ui.open', instanceId: 'a' });
    assert.equal(tree.children[1].props.disabled, true);
    return tree.children.map((n) => n.props.accentRgba);
  } finally {
    view.dispose();
    assert.equal(receive, null);
  }
}

test('checkboxes use the author palette without affecting auto or other controls', () => {
  for (const [theme, tokens, color] of [
    ['light', undefined, 0x0088ffff],
    ['dark', undefined, 0x38bdffff],
    ['light', { '--primary': '120 100% 50%' }, 0x00ff00ff],
  ]) assert.deepEqual(palette(theme, tokens), [color, color, undefined, undefined]);
});

function mount() {
  const changed = (event) => event.currentTarget.checked;
  const p = probe(() => {
    const [enabled, set] = useState(false);
    return h('label', { style: { accentColor: '#12345680' } },
      h('input', { type: 'checkbox', checked: enabled, onChange: (e) => set(changed(e)),
        style: { accentColor: enabled ? '#efc' : 'inherit' } }),
      'Repeat weekly');
  }, 'Stack');
  const field = [...p.nodes.values()].find((n) => n.kind === 'Checkbox');
  p.send('focusin', { nodeId: field.id, focusVisible: true });
  assert.equal(field.props.layout.outlines.length, 2);
  assert.equal(field.props.accentRgba, 0x12345680);
  for (const checked of [true, false]) {
    p.send('change', { nodeId: field.id, checked });
    assert.equal(field.props.checked, checked);
    assert.equal(field.props.accentRgba, checked ? 0xeeffccff : 0x12345680);
  }
  p.close();
  return new WeakRef(changed);
}

gcTest(import.meta.filename, 'changing the controlled checkbox color releases handlers after 100 unmounts', async () => {
  const refs = Array.from({ length: 100 }, mount);
  for (let i = 0; i < 4; i++) {
    await new Promise((resolve) => setImmediate(resolve));
    globalThis.gc();
  }
  assert.equal(refs.filter((r) => r.deref()).length, 0);
});

test('only proven checkbox declarations with supported colors clear the diagnostic', async (t) => {
  for (const [selector, value, accepted] of [
    ['input[type=checkbox]', 'hsl(var(--primary))', true],
    ['input[type=checkbox]:checked', '#c0ffee', true],
    ['input[type=checkbox]', 'auto', true],
    ['input[type=checkbox]', 'var(--unknown)', false],
    ['input[type=checkbox]', 'url(https://example.org)', false],
    ['input[type=checkbox],input[type=radio]', 'red', false],
    ['input', 'red', false],
    ['progress', 'red', false],
  ]) {
    const warnings = [];
    compileRules(selector + '{accent-color:' + value + '}', 'style.css', warnings);
    assert.deepEqual(warnings.map((w) => w.feature), accepted ? [] : ['accent-color']);
  }
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(join(dir, 'settings.tsx'), `<div>
    <input type="checkbox" style={{accentColor: '#008000'}}/>
    <input type="radio" style={{accentColor: '#008000'}}/>
    <input type="checkbox" {...other} style={{accentColor: '#008000'}}/>
  </div>`);
  const warnings = [];
  await auditSources(dir, ['settings.tsx'], warnings);
  assert.deepEqual(warnings.filter((w) => w.feature.includes('accent')).map((w) => w.line), [3, 4]);
});

test('keyboard rings follow modality without remounting or overriding author styles', () => {
  for (const [style, expected] of [
    [{}, [
      { width: 1, offset: 3, radiusPx: 4, colorRgba: 0xffffffff },
      { width: 2, offset: 1, radiusPx: 3, colorRgba: 0xe59700ff },
    ]],
    [{ outline: 'none' }, undefined],
    [{ outline: '2px solid #f00', outlineOffset: '-1px' },
      [{ width: 2, offset: -1, radiusPx: 0, colorRgba: 0xff0000ff }]],
  ]) {
    const p = probe(() => h('input', { type: 'checkbox', style }), 'Checkbox');
    try {
      const field = p.area;
      assert.ok(field.events.includes('focusin'));
      const initial = field.props.layout.outlines;
      p.send('focusin', { focusVisible: true });
      assert.deepEqual(field.props.layout.outlines, expected);
      assert.equal(field.props.layout.shadow, undefined);
      p.send('pointerdown', { button: 0 });
      assert.deepEqual(field.props.layout.outlines, initial);
      p.send('keydown', { key: ' ' });
      assert.deepEqual(field.props.layout.outlines, expected);
      p.send('focusout');
      assert.deepEqual(field.props.layout.outlines, initial);
      assert.equal(p.peak(), 1);
    } finally { p.close(); }
  }
});
