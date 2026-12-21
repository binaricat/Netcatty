import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { useState } from 'react';
import { jsx, registerHostReactView } from './runtime.mjs';
import { createEventNode, dispatchEvent, eventProps } from './events.mjs';

function field(attrs, parent) {
  return createEventNode('input', { type: 'number', ...attrs }, parent);
}
function edit(node, value) {
  return dispatchEvent(node, { type: 'input', value, selectionStart: 1, selectionEnd: 2 }).target;
}
function arrow(attrs, key = 'ArrowUp') {
  const log = [];
  const node = field({ ...attrs, onChange: (e) => log.push(e.currentTarget.value) });
  const props = eventProps(node, ['change', 'keydown']);
  props.onKeydown?.(undefined, { type: 'keydown', key });
  assert.ok(log.length <= 1);
  return log[0];
}

test('typed values expose number validity without clamping drafts or mutating earlier snapshots', () => {
  const node = field({ value: 42, min: 10, max: 100, required: true, step: 2 });
  const small = edit(node, '1');
  assert.equal(small.value, '1');
  assert.equal(small.valueAsNumber, 1);
  assert.deepEqual([small.min, small.max, small.step], ['10', '100', '2']);
  assert.equal(small.validity.rangeUnderflow, true);
  assert.equal(small.validity.stepMismatch, true);
  assert.equal(small.selectionStart, null);
  assert.equal(small.selectionEnd, null);
  assert.equal(edit(node, '101').validity.rangeOverflow, true);
  assert.equal(edit(node, '').validity.valueMissing, true);
  const valid = edit(node, '2e1');
  assert.equal(valid.valueAsNumber, 20);
  assert.equal(valid.value, '2e1');
  assert.equal(valid.checkValidity(), true);
  assert.equal(small.checkValidity(), false);
  assert.equal(node.target.value, '42');
  assert.equal(edit(field({}), '').validity.valid, true);
  assert.equal(edit(field({ step: 'any' }), '-.5').validity.valid, true);
  for (const bad of ['0x10', '+2', 'NaN', '3px', ' 2', '20 ', 'Infinity', '1e9999', '-', '.', '1.', '1e']) {
    const target = edit(node, bad);
    assert.equal(target.value, '', bad);
    assert.ok(Number.isNaN(target.valueAsNumber), bad);
    assert.equal(target.validity.badInput, true, bad);
  }
  const text = createEventNode('input', { type: 'text', min: 100 });
  const unchanged = edit(text, '+2px');
  assert.equal(unchanged.value, '+2px');
  assert.equal(unchanged.selectionStart, 1);
  assert.equal(unchanged.valueAsNumber, undefined);
});

test('directional steps snap to the nearest valid increment without overshooting', () => {
  for (const [attrs, up, down] of [
    [{ value: '0.2', min: 0.2, step: '0.1' }, '0.3', undefined],
    [{ value: '.3', min: 0.2, step: 0.1 }, '0.4', '0.2'],
    [{ value: '-.3', min: -1, step: 0.1 }, '-0.2', '-0.4'],
    [{ value: 6, min: 1, max: 8, step: 2 }, '7', '5'],
    [{ value: 8, min: 1, max: 8, step: 2 }, undefined, '7'],
    [{ value: 5, min: 10, max: 20 }, '10', undefined],
    [{ value: 50, min: 1, max: 8, step: 2 }, undefined, '7'],
    [{ value: 0, min: 8, max: 1 }, undefined, undefined],
    [{ value: '', min: 100, max: 599 }, '100', undefined],
    [{ value: '', min: 0, max: 10 }, '1', '0'],
    [{ value: '', min: -10, max: 0 }, '0', '-1'],
    [{ value: 3, min: 10, max: 10 }, undefined, undefined],
    [{ value: '', min: -15, max: -2 }, undefined, '-2'],
    [{ value: 0, min: 'bad', max: 'NaN', step: -1 }, '1', '-1'],
    [{ value: 2, step: 'any' }, undefined, undefined],
    [{ value: 0, step: '1e-6' }, '0.000001', '-0.000001'],
    [{ value: '.02', defaultValue: '.01', step: '.05' }, '0.06', '0.01'],
    [{ value: '1e308', min: 0, step: '1e308' }, undefined, '0'],
  ]) {
    assert.equal(arrow(attrs), up, JSON.stringify(attrs));
    assert.equal(arrow(attrs, 'ArrowDown'), down, JSON.stringify(attrs));
  }
  assert.equal(edit(field({ min: '0.2', step: '0.1' }), '0.3').validity.stepMismatch, false);
  assert.equal(edit(field({ min: '0.2', step: '0.1' }), '0.35').validity.stepMismatch, true);
});

test('keyboard editing respects cancellation and composition and sends only one input/change pair', () => {
  const calls = [];
  const parent = createEventNode('label', {
    onKeyDown(e) {
      calls.push('key');
      if (e.key === 'ArrowDown') e.preventDefault();
    },
    onInput: (e) => calls.push('input:' + e.target.value),
  });
  const input = field(
    { value: '12', min: 2, max: 14, onChange: (e) => calls.push('change:' + e.currentTarget.value) },
    parent,
  );
  const props = eventProps(input);
  const send = (extra) => props.onKeydown(undefined, { type: 'keydown', key: 'ArrowUp', ...extra });
  const event = send({ repeat: true });
  assert.equal(event.target.value, '12');
  assert.deepEqual(calls, ['key', 'input:13', 'change:13']);
  assert.equal(send({ key: 'ArrowDown' }).defaultPrevented, true);
  for (const flag of ['metaKey', 'altKey', 'ctrlKey', 'shiftKey', 'isComposing']) send({ [flag]: true });
  send({ key: 'ArrowRight' });
  assert.ok(calls.slice(3).every((name) => name === 'key'));
  for (const flag of ['disabled', 'readOnly']) assert.equal(arrow({ [flag]: true, value: '1' }), undefined);
  assert.equal(eventProps(field({ onChange() {} }), ['change']).onKeydown, undefined);
  assert.equal(eventProps(createEventNode('input', { onChange() {} })).onKeydown, undefined);
});

test('controlled JSX number fields re-render after stepping and release each view on close', () => {
  let listener;
  const updates = [];
  const registration = registerHostReactView(
    {
      onDidReceiveMessage(id, fn) {
        listener = fn;
        return {
          dispose() {
            listener = null;
          },
        };
      },
      postMessage(id, message) {
        updates.push(message);
      },
    },
    'numeric',
    function Demo() {
      const [amount, setAmount] = useState(0.2);
      return jsx('input', {
        type: 'number',
        min: 0.2,
        max: 1,
        step: '0.1',
        value: amount,
        onChange: (e) => setAmount(Number(e.target.value)),
      });
    },
  );
  const send = (kind, event) => listener({ kind: 'host-ui.' + kind, instanceId: 'a', event });
  try {
    for (let i = 0; i < 100; i++) {
      updates.length = 0;
      send('open');
      const initial = updates[0].ops[0].node;
      assert.ok(initial.events.includes('keydown') && initial.events.includes('change'));
      assert.equal(initial.props.value, '0.2');
      const step = (eventId) =>
        send('event', { eventId, nodeId: initial.id, type: 'keydown', key: 'ArrowUp' });
      step(1);
      assert.equal(updates.at(-1).ops.find((op) => op.op === 'replaceProps').props.value, '0.3');
      step(2);
      assert.equal(updates.at(-1).ops.find((op) => op.op === 'replaceProps').props.value, '0.4');
      send('close');
      const before = updates.length;
      step(3);
      assert.equal(updates.length, before);
    }
  } finally {
    registration.dispose();
  }
  assert.equal(listener, null);
});

test('all pinned V1 Monitor number props work for alerts, port and HTTP status', async (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-monitor-plugin');
  const rev = 'd2fa46fc8c50318e1898b60d85cb168e7276d01b';
  const seen = new Map();
  for (const tab of ['AlertsTab', 'HealthChecksTab']) {
    const file = spawnSync('git', ['-C', repo, 'show', rev + ':src/ui/tabs/' + tab + '.tsx'], {
      encoding: 'utf8',
    });
    if (file.status !== 0) return t.skip('Pinned V1 fields unavailable');
    const ts = await import('typescript');
    const source = ts.createSourceFile(
      tab + '.tsx',
      file.stdout,
      ts.ScriptTarget.Latest,
      true,
      ts.ScriptKind.TSX,
    );
    function collect(node) {
      if (ts.isJsxSelfClosingElement(node) && node.tagName.getText() === 'input') {
        const props = Object.create(null);
        for (const attr of node.attributes.properties) {
          if (!ts.isJsxAttribute(attr) || !attr.initializer) continue;
          const init = attr.initializer;
          props[attr.name.getText()] = ts.isJsxExpression(init) ? init.expression?.getText() : init.text;
        }
        if (props.type === 'number') {
          assert.match(props.onChange, /e\.target\.value/);
          const { min, max, step } = props;
          assert.ok(Number(min) < Number(max));
          seen.set(props.value, { min, max, step });
        }
      }
      ts.forEachChild(node, collect);
    }
    collect(source);
  }
  assert.equal(seen.size, 21);
  for (const [name, attrs] of seen) {
    const { min, max } = attrs;
    assert.equal(arrow({ ...attrs, value: max }), undefined, name);
    assert.equal(arrow({ ...attrs, value: min }, 'ArrowDown'), undefined, name);
    const first = arrow({ ...attrs, value: min });
    assert.equal(arrow({ ...attrs, value: first }, 'ArrowDown'), min, name);
    assert.equal(edit(field(attrs), String(Number(max) + 1)).validity.rangeOverflow, true, name);
  }
  assert.equal(arrow({ ...seen.get('draft.loadPerCoreWarning'), value: 0.2 }), '0.3');
  assert.equal(arrow({ ...seen.get('draft.loadPerCoreCritical'), value: 0.5 }), '0.6');
  assert.equal(arrow({ ...seen.get('expectedStatus'), value: 598 }), '599');
  assert.equal(arrow({ ...seen.get('port'), value: 65534 }), '65535');
});

test('form validates mounted numeric fields on both click and Enter, and forgets unmounted fields', () => {
  let listener;
  let submits = 0;
  const ids = {};
  // The form must stay mounted across updates so an obsolete field
  // registration would block the next submit.
  function Fields() {
    const [value, setValue] = useState('70000');
    const [mounted, update] = useState(true);
    return [
      mounted &&
        jsx(
          'input',
          {
            type: 'number',
            min: 1,
            max: 65535,
            required: true,
            value,
            onChange: (e) => setValue(e.target.value),
          },
          'field',
        ),
      jsx('button', { type: 'button', children: 'Remove', onClick: () => update(false) }, 'remove'),
    ];
  }
  const view = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        listener = fn;
        return {
          dispose() {
            listener = null;
          },
        };
      },
      postMessage(_, message) {
        for (const node of message.ops?.[0]?.node?.children ?? []) {
          if (node?.events?.includes('click')) ids[node.props.title] = node.id;
          if (node?.events?.includes('change')) ids.number = node.id;
        }
      },
    },
    'form',
    function Example() {
      return jsx('form', {
        onSubmit: (e) => {
          e.preventDefault();
          submits++;
        },
        children: [jsx(Fields, {}, 'fields'), jsx('button', { type: 'submit', children: 'Save' }, 'button')],
      });
    },
  );
  let eventId = 0;
  const send = (kind, event) => listener({ kind: 'host-ui.' + kind, instanceId: 'test', event });
  const emit = (type, value) =>
    send('event', { type, nodeId: type === 'click' ? ids.Save : ids.number, eventId: ++eventId, value });
  try {
    send('open');
    assert.ok(ids.number && ids.Save);
    emit('click');
    emit('submit', '70000');
    assert.equal(submits, 0);
    emit('input', '443');
    emit('click');
    emit('submit', '443');
    assert.equal(submits, 2);
    emit('input', '');
    emit('click');
    assert.equal(submits, 2);
    send('event', { type: 'click', nodeId: ids.Remove, eventId: ++eventId });
    emit('click');
    assert.equal(submits, 3);
    send('close');
  } finally {
    view.dispose();
  }
  assert.equal(listener, null);
});
