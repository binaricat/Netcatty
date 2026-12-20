import assert from 'node:assert/strict';
import { test } from 'node:test';
import { execFileSync, spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { setImmediate } from 'node:timers/promises';
import { compileRules } from './style.mjs';
import { indexRules, interactionMask } from './match.mjs';
import { themeVariables } from './styles-values.mjs';
import {
  createInteractionNode,
  interactionEvents,
  interactionState,
  mountInteraction,
} from './interaction-style.mjs';

function scene(css) {
  const match = indexRules(compileRules(css, 'ui.css'));
  let next = 0;
  return function element(tag, className, parent, attrs = {}, previousSibling, props = {}) {
    const node = createInteractionNode(parent?.node, next++, match.siblings);
    const style = () =>
      match(tag, className, attrs, parent?.style(), {
        ...interactionState(node.state),
        previousSibling: previousSibling?.style(),
        variables: parent ? undefined : themeVariables('dark'),
      });
    const mask = interactionMask(style());
    let changes = 0;
    const unmount = mountInteraction(node, mask, () => changes++);
    return {
      node,
      style,
      events: interactionEvents(node, mask, tag, attrs, props),
      unmount,
      get changes() {
        return changes;
      },
    };
  };
}

test('listen only for applicable styles, preserve authors and coalesce repeated updates', () => {
  let calls = 0;
  const element = scene(`
    .action[data-theme=dark]:hover:not(:disabled) > span { opacity: 0.4; }
    .action[data-theme=dark]:active { color: #bbb; }
    input:focus-visible { color: red; }
    *:hover::-webkit-scrollbar-thumb { background: #eee; }
  `);
  const attr = { 'data-theme': 'dark' };
  const button = element('button', 'action', null, attr, null, {
    onMouseenter() {
      calls++;
      return 'handled';
    },
  });
  const child = element('span', '', button);
  assert.deepEqual(element('button', 'action').events, {});
  assert.deepEqual(element('p', 'unrelated').events, {});
  assert.equal(child.style().opacity, undefined);
  for (let i = 0; i < 100; i++) assert.equal(button.events.onMouseenter(), 'handled');
  assert.equal(calls, 100);
  assert.equal(button.changes, 1);
  assert.equal(child.style().opacity, '0.4');
  button.events.onPointerdown({ button: 2 });
  assert.equal(button.changes, 1);
  button.events.onPointerdown({ button: 0 });
  assert.equal(child.style().color, '#bbb');
  button.events.onPointercancel();
  assert.equal(child.style().color, undefined);
  button.events.onMouseleave();
  assert.equal(child.style().opacity, undefined);
  assert.equal(button.changes, 4);
  button.unmount();
  button.events.onMouseenter();
  assert.equal(calls, 100);
});

test('focus-within survives switching form controls and unmounting the active field', () => {
  const element = scene(`
    .form:focus-within .label { color: #aaa; }
    input:focus { padding: 2px; }
    input:focus-visible { color: #00f; }
  `);
  const form = element('section', 'form');
  const label = element('div', 'label', form);
  const row = element('div', 'row', form);
  const input = element('input', 'field', row);
  const other = element('select', 'other', row);
  assert.deepEqual(label.events, {});
  assert.deepEqual(element('input', '', row, { disabled: true }).events, {});
  input.events.onFocusin(undefined, { focusVisible: false });
  assert.equal(input.style().padding, '2px');
  assert.equal(input.style().color, '#00f');
  assert.equal(label.style().color, '#aaa');
  assert.equal(form.changes, 1);
  input.events.onFocusin(undefined, { focusVisible: true });
  assert.equal(input.style().color, '#00f');
  assert.equal(form.changes, 1);
  other.events.onFocusin();
  input.events.onFocusout();
  assert.equal(input.style().padding, undefined);
  assert.equal(label.style().color, '#aaa');
  other.unmount();
  assert.equal(label.style().color, undefined);
  assert.equal(form.changes, 2);
  assert.equal(form.node.within, 0);
  assert.equal(row.node.children?.size ?? 0, 0);
});

test('pointer focus matches Electron editing controls without changing button or checkbox behavior', () => {
  const element = scene(`
    input:focus-visible, textarea:focus-visible, select:focus-visible, button:focus-visible {
      outline: 2px solid #00f;
    }
  `);
  for (const [tag, type, pointer] of [
    ['textarea', undefined, true], ['select', undefined, true], ['button', undefined, false],
    ...[undefined, 'text', 'search', 'email', 'url', 'number', 'password', 'tel', 'date', 'time',
      'week', 'month', 'datetime-local'].map(type => ['input', type, true]),
    ...['checkbox', 'radio', 'color', 'range', 'file', 'submit', 'reset', 'button']
      .map(type => ['input', type, false]),
  ]) {
    const field = element(tag, '', null, { type });
    for (const focusVisible of [false, true]) {
      field.events.onFocusin(undefined, { focusVisible });
      assert.equal(field.style().outline, pointer || focusVisible ? '2px solid #00f' : undefined, type ?? tag);
      field.events.onFocusout();
      assert.equal(field.style().outline, undefined);
    }
    field.unmount();
  }
});

test('states on earlier siblings invalidate the common parent, without retaining closed slots', () => {
  const element = scene(`
    .title:is(:hover,:focus) + .hint { opacity: 1; }
    .title:hover ~ .tail { display: flex; }
    .title:not(:hover) { color: #333; }
  `);
  const root = element('div', 'row');
  const first = element('button', 'title', root);
  const second = element('span', 'hint', root, {}, first);
  const third = element('span', 'tail', root, {}, second);
  assert.equal(first.style().color, '#333');
  first.events.onMouseenter();
  assert.equal(first.style().color, undefined);
  assert.equal(second.style().opacity, '1');
  assert.equal(third.style().display, 'flex');
  assert.equal(root.changes, 1);
  first.events.onMouseleave();
  first.events.onFocusin();
  assert.equal(second.style().opacity, '1');
  assert.equal(third.style().display, undefined);
  assert.equal(root.changes, 3);
  first.unmount();
  assert.equal(root.node.children.size, 0);
  assert.equal(root.node.hover, 0);
  assert.equal(root.node.within, 0);
});

test('removing a hovered child retains the parent until its own leave', () => {
  const el = scene('.target:hover {color: red}');
  const root = el('div', 'target');
  const child = el('button', 'target', root);
  root.events.onMouseenter();
  child.events.onMouseenter();
  child.unmount();
  assert.equal(root.style().color, 'red');
  assert.equal(root.changes, 1);
  root.events.onMouseleave();
  assert.equal(root.style().color, undefined);
  assert.equal(root.changes, 2);
});

test('released state paths no longer keep callbacks or detached children alive', async () => {
  if (!global.gc) {
    assert(!process.execArgv.includes('--expose-gc'));
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^released state paths', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 10000 },
    );
    return;
  }
  const element = scene('.form:focus-within{color:red} input:focus{color:blue}');
  const root = element('div', 'form');
  const refs = [];
  function cycle() {
    const input = element('input', '', root);
    input.events.onFocusin();
    refs.push(new WeakRef(input.node), new WeakRef(input.node.invalidate));
    input.unmount();
  }
  for (let i = 0; i < 1000; i++) cycle();
  await setImmediate();
  global.gc();
  await setImmediate();
  global.gc();
  assert.equal(root.node.children.size, 0);
  assert.equal(root.node.within, 0);
  assert.equal(refs.filter((ref) => ref.deref()).length, 0);
});

for (const [name, commit] of [
  ['monitor', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b'],
  ['database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad'],
]) {
  test('V1 ' + name + ' interaction changes reverse on leave, blur and teardown', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + name + '-plugin');
    const snapshot = spawnSync('git', ['-C', repo, 'show', commit + ':src/style.css'], { encoding: 'utf8' });
    if (snapshot.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const element = scene(snapshot.stdout);
    if (name === 'monitor') {
      const root = element('div', 'nm-root');
      const card = element('div', 'nm-host-card', root);
      const input = element('input', 'nm-input', root);
      const idle = card.style().background;
      card.events.onMouseenter();
      assert.notEqual(card.style().background, idle);
      card.events.onMouseleave();
      assert.equal(card.style().background, idle);
      input.events.onFocusin();
      assert.equal(input.style()['border-color'], 'hsl(200 100% 61%)');
      input.events.onFocusout();
      assert.notEqual(input.style()['border-color'], 'hsl(200 100% 61%)');
    } else {
      const root = element('div', 'ndb-workbench');
      const card = element('button', 'ndb-quick-card', root);
      const icon = element('img', 'host-icon', card);
      card.events.onMouseenter();
      assert.equal(icon.style().opacity, '0.9');
      card.events.onMouseleave();
      assert.notEqual(icon.style().opacity, '0.9');
      const composer = element('div', 'ndb-ai-composer', root);
      const editor = element('textarea', 'ndb-ai-textarea', composer);
      const idle = composer.style().background;
      editor.events.onFocusin(undefined, { focusVisible: true });
      assert.notEqual(composer.style().background, idle);
      assert.equal(editor.style().outline, 'none');
      editor.unmount();
      assert.equal(composer.style().background, idle);
    }
  });
}

test('source renderer forwards raw focus visibility, updates siblings and retires closed slots', async () => {
  const { registerHostReactView, jsx } = await import('./runtime.mjs');
  let receive;
  const messages = [];
  let enters = 0;
  const views = {
    onDidReceiveMessage(id, callback) {
      receive = callback;
      return {
        dispose() {
          receive = undefined;
        },
      };
    },
    postMessage(id, message) {
      messages.push(message);
    },
  };
  const view = registerHostReactView(
    views,
    'example',
    () =>
      jsx('div', {
        children: [
          jsx(
            'button',
            {
              children: 'Open',
              onMouseEnter() {
                enters++;
              },
            },
            'open',
          ),
          jsx('input', { type: 'text' }, 'entry'),
        ],
      }),
    compileRules(
      `
    button:hover + input {padding:5px}
    div:focus-within {background:#444}
    input:focus-visible {margin:1px}
  `,
      'screen.css',
    ),
  );
  try {
    for (let i = 0; i < 100; i++) {
      const instanceId = String(i);
      receive({ kind: 'host-ui.open', instanceId });
      const root = messages.at(-1).ops[0].node;
      const [button, input] = root.children;
      assert.equal(root.props.layout.backgroundRgba, undefined);
      assert.equal(input.props.layout.pt, undefined);
      let eventId = 0;
      const event = (node, type, focusVisible = false) => {
        messages.length = 0;
        receive({
          kind: 'host-ui.event',
          instanceId,
          event: { type, nodeId: node.id, eventId: ++eventId, focusVisible },
        });
        return messages.flatMap((m) => m.ops).filter((op) => op.op === 'replaceProps');
      };
      assert.equal(event(button, 'mouseenter')[0].props.layout.pt, 5);
      assert.deepEqual(event(button, 'mouseenter'), []);
      assert.equal(event(button, 'mouseleave')[0].props.layout.pt, undefined);
      const focus = event(input, 'focusin');
      assert.equal(focus.find((op) => op.nodeId === root.id)?.props.layout.backgroundRgba, 0x444444ff);
      assert.equal(focus.find((op) => op.nodeId === input.id)?.props.layout.mt, 1);
      assert.deepEqual(event(input, 'focusin', true), []);
      // Close while still focused, with no blur and an event queued after close.
      receive({ kind: 'host-ui.close', instanceId });
      assert.deepEqual(event(input, 'focusout'), []);
    }
    assert.equal(enters, 200);
  } finally {
    view.dispose();
  }
  assert.equal(receive, undefined);
});

test('changing classes while focused keeps the ancestor active until the field is removed', async () => {
  const { registerHostReactView, jsx } = await import('./runtime.mjs');
  const { useState } = await import('react');
  let receive;
  const messages = [];
  function Page() {
    const [step, setStep] = useState(0);
    return jsx('section', {
      children: [
        step === 2 ? null : jsx('input', { className: step === 0 ? 'special' : '' }, 'input'),
        jsx('button', { children: 'Change', onClick: () => setStep(step + 1) }, 'action'),
      ],
    });
  }
  const view = registerHostReactView(
    {
      onDidReceiveMessage(id, callback) {
        receive = callback;
        return {
          dispose() {
            receive = undefined;
          },
        };
      },
      postMessage(id, message) {
        messages.push(message);
      },
    },
    'example',
    Page,
    compileRules(
      `
    section:focus-within {padding: 4px}
    .special:focus {margin: 1px}
  `,
      'screen.css',
    ),
  );
  try {
    const instanceId = 'target';
    receive({ kind: 'host-ui.open', instanceId });
    const root = messages.at(-1).ops[0].node;
    const [input, button] = root.children;
    let eventId = 0;
    const event = (node, type) => {
      messages.length = 0;
      receive({ kind: 'host-ui.event', instanceId, event: { type, nodeId: node.id, eventId: ++eventId } });
      return messages.flatMap((m) => m.ops).filter((op) => op.op === 'replaceProps');
    };
    const focus = event(input, 'focusin');
    assert.equal(focus.find((op) => op.nodeId === root.id)?.props.layout.pt, 4);
    assert.equal(focus.find((op) => op.nodeId === input.id)?.props.layout.mt, 1);
    const changed = event(button, 'click');
    assert.equal(
      changed.some((op) => op.nodeId === root.id),
      false,
    );
    assert.equal(changed.find((op) => op.nodeId === input.id).props.layout.mt, undefined);
    const removed = event(button, 'click');
    assert.equal(removed.find((op) => op.nodeId === root.id).props.layout.pt, undefined);
  } finally {
    view.dispose();
  }
});

test('wired interactive and inline-size selectors avoid stale unsupported diagnostics', () => {
  const warnings = [];
  compileRules(
    `
    @container (max-width:780px) {
      button:hover,button:focus-visible,input:focus,div:focus-within { padding: 2px }
    }
    @container (min-height:150px) { div { padding: 1px } }
    input:focus-visible { outline-offset: 2px }
  `,
    'source.css',
    warnings,
  );
  assert.deepEqual(
    warnings.map((d) => d.feature),
    ['@container', 'outline-offset'],
  );
});
