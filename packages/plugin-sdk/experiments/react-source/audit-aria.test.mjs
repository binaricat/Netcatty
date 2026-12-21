import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { auditSources } from './audit.mjs';
import { createElement as h, useState } from './author-react.mjs';
import { PluginPopover, registerHostReactView } from './runtime.mjs';
import { probe } from './virtual-probe.mjs';

async function inspect(t, source) {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(join(dir, 'example.tsx'), source);
  const diagnostics = [];
  await auditSources(dir, ['example.tsx'], diagnostics);
  return diagnostics.map(({ line, feature }) => [line, feature]);
}

test('proves immutable comparison results and direct boolean coercion, including lexical shadowing', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `function Page(input) {
  const selected = input.id === id;
  const selectedAgain = selected;
  const pressed = Boolean(input.flag);
  let mutable = false;
  return <div>
    <button aria-selected={selectedAgain} aria-pressed={pressed} />
    <button aria-pressed={Boolean(input.other)} />
    <button aria-pressed={mutable} />
    <button aria-selected={input.flag} />
    <button aria-selected={selected && input.foo} />
    {items.map(selected => <button aria-pressed={selected} />)}
  </div>;
}
function Shadow(Boolean) {return <button aria-pressed={Boolean(1)}/>;}`,
    ),
    [
      [9, 'button.aria-pressed'],
      [10, 'button.aria-selected'],
      [11, 'button.aria-selected'],
      [12, 'button.aria-pressed'],
      [15, 'button.aria-pressed'],
    ],
  );
});

test('checks initial state and every setter, retaining unknown updates and escaped setters', async (t) => {
  const component = (body) => `import {useState as state} from 'react';
function Menu() {
 const [open, set] = state(false);
 ${body}
 return <button aria-expanded={open}/>;
}`;
  assert.deepEqual(
    await inspect(t, component('const toggle = () => set(v => !v); const close = () => set(false);')),
    [],
  );
  for (const body of [
    'set(incoming);',
    'set(v=>v || something);',
    'leak(set);',
    'leak({ set });',
    'const alias = set;',
    'set(() => null);',
  ]) {
    assert.deepEqual(await inspect(t, component(body)), [[5, 'button.aria-expanded']], body);
  }
  assert.deepEqual(await inspect(t, component('set[0](unknown);').replace('[open, set]', '[open, ...set]')), [
    [5, 'button.aria-expanded'],
  ]);
  assert.deepEqual(await inspect(t, component('set(false);').replace('state(false)', 'state(initial)')), [
    [5, 'button.aria-expanded'],
  ]);
  assert.deepEqual(await inspect(t, component('set(false);').replace("'react'", "'mock'")), [
    [5, 'button.aria-expanded'],
  ]);
});

test('modal semantics require a supported dialog role and an explicit boolean', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `<main>
<div role="dialog" aria-modal="true"/>
<div role="alertdialog" aria-modal={false}/>
<div aria-modal/>
<div role="dialog" aria-modal="maybe"/>
<section role={role} aria-modal="true"/>
<button role="tab" aria-modal={true}/>
<div role="dialog" {...attrs} aria-modal="false"/>
</main>`,
    ),
    [
      [4, 'div.aria-modal'],
      [5, 'div.aria-modal'],
      [6, 'section.role'],
      [6, 'section.aria-modal'],
      [7, 'button.aria-modal'],
      [8, 'spread props'],
      [8, 'div.aria-modal'],
    ],
  );
});

test('only recognized button popup types and proven booleans pass source audit', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `<main>
  <button aria-haspopup="menu" aria-expanded={false}/>
  <button aria-haspopup="listbox"/><button aria-haspopup="tree"/>
  <button aria-haspopup="grid"/><button aria-haspopup={'dialog'}/>
  <button aria-haspopup="true"/><button aria-haspopup="false"/>
  <button aria-haspopup/><button aria-haspopup={false}/><button aria-haspopup={!!popup}/>
  <button aria-haspopup="window"/>
  <button aria-haspopup={kind}/>
  <div role="button" aria-haspopup="dialog"/>
  <button {...attrs} aria-haspopup="menu"/>
  <button aria-haspopup="menu" aria-haspopup="dialog"/>
</main>`,
    ),
    [
      [7, 'button.aria-haspopup'],
      [8, 'button.aria-haspopup'],
      [9, 'div.aria-haspopup'],
      [10, 'spread props'],
      [10, 'button.aria-haspopup'],
      [11, 'button.aria-haspopup'],
      [11, 'button.aria-haspopup'],
    ],
  );
});

test('popup metadata stays on buttons and does not imply expansion', () => {
  const tokens = [true, 'true', 'menu', 'listbox', 'tree', 'grid', 'dialog', false, 'false', 'invalid', 1];
  const page = probe(
    () =>
      h(
        'div',
        {},
        tokens.map((token, i) => h('button', { key: i, 'aria-haspopup': token }, String(i))),
        h('button', { inert: true, 'aria-haspopup': 'menu' }, 'Inert'),
        h('div', { role: 'button', 'aria-haspopup': 'dialog' }, 'Custom'),
      ),
    'Stack',
  );
  try {
    const popups = [...page.nodes.values()].filter((n) => n.props?.ariaHasPopup != null);
    assert.deepEqual(
      popups.map((n) => n.props.ariaHasPopup),
      ['menu', 'menu', 'menu', 'listbox', 'tree', 'grid', 'dialog'],
    );
    assert.ok(popups.every((n) => n.kind === 'Button' && n.props.layout.ariaExpanded == null));
  } finally {
    page.close();
  }
});

test('photo format dialog preserves the trigger while opening and removing its content 100 times', () => {
  const page = probe(function Photo() {
    const [open, setOpen] = useState(false);
    return h(
      'section',
      {},
      h(
        'button',
        {
          id: 'format-picker',
          'aria-haspopup': 'dialog',
          'aria-expanded': open,
          onClick: () => setOpen((v) => !v),
        },
        'Formats',
      ),
      h(
        PluginPopover,
        { anchor: 'format-picker', width: 160, open, onClose: () => setOpen(false) },
        h('div', { role: 'dialog', 'aria-label': 'Choose format' }, 'JPEG'),
      ),
    );
  }, 'Stack');
  try {
    const [trigger] = page.cells();
    const initial = page.nodes.size;
    for (let i = 0; i <= 200; i++) {
      const open = i % 2 === 1;
      if (i) page.send('click', { nodeId: trigger.id });
      assert.equal(page.cells()[0], trigger);
      assert.equal(trigger.props.ariaHasPopup, 'dialog');
      assert.equal(trigger.props.layout.ariaExpanded, open);
      const dialogs = [...page.nodes.values()].filter((n) => n.props?.layout?.dialog);
      assert.equal(dialogs.length, Number(open));
      if (open) assert.equal(dialogs[0].props.layout.ariaLabel, 'Choose format');
      else assert.equal(page.nodes.size, initial);
    }
  } finally {
    page.close();
  }
});

test('dialog and control states appear on the actual rendered nodes', () => {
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
    'choices',
    () =>
      h(
        'div',
        { role: 'dialog', 'aria-modal': 'true' },
        h('button', { 'aria-selected': true, 'aria-expanded': false, 'aria-pressed': true }, 'Filter'),
      ),
    [],
  );
  try {
    receive({ kind: 'host-ui.open', instanceId: 'choices' });
    const dialog = messages.at(-1).ops[0].node;
    assert.equal(dialog.props.layout.modal, true);
    assert.equal(dialog.props.layout.dialog, true);
    const state = dialog.children[0].props.layout;
    assert.equal(state.ariaSelected, true);
    assert.equal(state.ariaExpanded, false);
    assert.equal(state.ariaPressed, true);
  } finally {
    receive({ kind: 'host-ui.close', instanceId: 'choices' });
    view.dispose();
  }
});

test('polite updates require a single statically known status on a supported element', async t => {
  assert.deepEqual(await inspect(t, `<main>
<div role="status" aria-live="polite"/>
<span role={'status'} aria-live={'polite'}/>
<p role="status" aria-live="assertive"/>
<div role="status" aria-live={mode}/>
<section role="alert" aria-live="polite"/>
<div aria-live="polite"/>
<button role="status" aria-live="polite"/>
<div role={kind} aria-live="polite"/>
<div role="status" aria-live="polite" {...unknown}/>
</main>`), [
    [4,'p.aria-live'], [5,'div.aria-live'], [6,'section.aria-live'], [7,'div.aria-live'],
    [8,'button.aria-live'], [9,'div.role'], [9,'div.aria-live'], [10,'div.aria-live'], [10,'spread props'],
  ]);
});

test('decorative markup may contain plain icons but native controls and unknown children require review', async t => {
  assert.deepEqual(await inspect(t, `<main>
<span aria-hidden="true"/>
<div aria-hidden><span>★</span><img alt="Decorative"/></div>
<span aria-hidden><button>Next</button></span>
<div aria-hidden><Badge/></div>
<span aria-hidden>{items}</span>
<span aria-hidden tabIndex={0}/>
<span aria-hidden onClick={run}/>
</main>`), [
    [4, 'span.aria-hidden'], [5, 'div.aria-hidden'], [6, 'span.aria-hidden'],
    [7, 'span.aria-hidden'], [8, 'span.aria-hidden'],
  ]);
});

test('a music player updates one status in place and drops its name while the parent is decorative', () => {
  const page = probe(function Player() {
    const [n, advance] = useState(0);
    return h('section', null,
      h('button', { onClick: () => advance(v => v + 1) }, 'Next'),
      h('div', { 'aria-hidden': n % 3 === 1 },
        h('div', { role: 'status', 'aria-live': 'polite' },
          h('span', {}, 'Playing ' + n), h('input', { type: 'password', value: 'private' }))));
  }, 'Stack');
  try {
    const [button] = page.cells();
    const status = page.area.children[1].children[0];
    const initial = page.nodes.size;
    for (let i = 1; i <= 100; i++) {
      page.send('click', { nodeId: button.id });
      assert.equal(page.area.children[1].children[0], status);
      assert.equal(page.nodes.size, initial);
      assert.equal(status.props.layout.role, i % 3 === 1 ? undefined : 'status');
      assert.equal(status.props.layout.ariaLabel, i % 3 === 1 ? undefined : 'Playing ' + i);
    }
  } finally {
    page.close();
  }
});
