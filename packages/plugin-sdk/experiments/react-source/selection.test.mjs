import { test } from 'node:test';
import assert from 'node:assert/strict';
import { useState } from 'react';
import { jsx, registerHostReactView } from './runtime.mjs';

function fixture(t, render) {
  const messages = [];
  let send;
  const reg = registerHostReactView({
    postMessage(_, message) { messages.push(message); },
    onDidReceiveMessage(_, listener) {
      send = listener;
      return { dispose() { send = undefined; } };
    },
  }, 'test', render);
  t.after(() => reg.dispose());
  function open(instanceId) {
    send({ kind: 'host-ui.open', instanceId });
    const root = messages.at(-1).ops[0].node;
    let eventId = 0;
    return {
      root,
      dispatch(event) {
        send({ kind: 'host-ui.event', instanceId, event: { nodeId: root.id, eventId: ++eventId, ...event } });
      },
      close() { send({ kind: 'host-ui.close', instanceId }); },
      writes() {
        return messages.filter(m => m.instanceId === instanceId).flatMap(m => m.ops)
          .filter(op => op.op === 'replaceProps').map(op => op.props);
      },
    };
  }
  return open;
}

test('a scratchpad restores a Unicode selection from a key handler and reads the next committed edit', (t) => {
  const seen = [];
  const open = fixture(t, () => {
    const [value, setValue] = useState('A🍊中文\nZ');
    return jsx('textarea', {
      value,
      onKeyDown({ key, currentTarget: el }) {
        seen.push([key, el.selectionStart, el.selectionEnd]);
        el.setSelectionRange(3, 5);
        seen.push([el.selectionStart, el.selectionEnd]);
      },
      onInput({ target: el }) { seen.push(['input', el.selectionStart, el.selectionEnd]); },
      onChange({ target: el }) { setValue(el.value); },
    });
  });
  const pad = open('scratchpad');
  pad.dispatch({ type: 'keydown', key: 'F2', selectionStart: 1, selectionEnd: 3 });
  const update = pad.writes().at(-1);
  assert.equal(update.selectionStart, 3);
  assert.equal(update.selectionEnd, 5);
  assert.ok(update.selectionRequest > 0);
  pad.dispatch({ type: 'input', value: 'A🍊雨\nZ', selectionStart: 4, selectionEnd: 4 });
  assert.deepEqual(seen, [['F2', 1, 3], [3, 5], ['input', 4, 4]]);
  assert.equal(pad.writes().at(-1).value, 'A🍊雨\nZ');
});

test('two readers keep independent mouse selections and release their controls when closed', (t) => {
  const refs = [], seen = [];
  const open = fixture(t, () => {
    const ref = { current: null };
    refs.push(ref);
    return jsx('textarea', {
      ref,
      value: '风🍎景',
      readOnly: true,
      onSelect({ target: el }) { seen.push(el.value.slice(el.selectionStart, el.selectionEnd)); },
      onKeyUp({ currentTarget: el }) { el.setSelectionRange(99, 3); },
    });
  });
  const a = open('north');
  const b = open('south');
  assert.ok(a.root.events.includes('select'));
  const [first, second] = refs;
  const saved = first.current;
  a.dispatch({ type: 'select', selectionStart: 1, selectionEnd: 3 });
  assert.deepEqual(seen, ['🍎']);
  assert.equal(saved.selectionStart, 1);
  assert.equal(saved.selectionEnd, 3);
  assert.equal(second.current.selectionEnd, 0);
  b.dispatch({ type: 'keyup', key: 'F3', selectionStart: 0, selectionEnd: 0 });
  assert.equal(b.writes().at(-1).selectionStart, 3);
  assert.equal(b.writes().at(-1).selectionEnd, 3);
  assert.deepEqual(a.writes(), []);
  const stale = saved.setSelectionRange;
  a.close();
  assert.equal(first.current, null);
  assert.equal(saved.value, undefined);
  stale(0, 2);
  assert.deepEqual(a.writes(), []);
});

test('a multiline ref selects the same substring twice without subscribing unrelated textareas', (t) => {
  const ref = { current: null };
  let count = 0;
  const open = fixture(t, () => jsx('textarea', {
    ref, value: 'foo\n茶🪴',
    onChange() {},
    onKeyDown() {
      ref.current.setSelectionRange(4, 7);
      assert.equal(ref.current.value.slice(ref.current.selectionStart, ref.current.selectionEnd), '茶🪴');
      count++;
    },
  }));
  const pad = open('pad');
  assert.ok(pad.root.events.includes('select'));
  for (let i = 0; i < 2; i++) {
    pad.dispatch({ type: 'select', selectionStart: 0, selectionEnd: 3 });
    assert.equal(ref.current.selectionEnd, 3);
    pad.dispatch({ type: 'keydown', key: 'F3', selectionStart: 0, selectionEnd: 3 });
  }
  assert.equal(count, 2);
  assert.deepEqual(pad.writes().map(p => [p.selectionRequest, p.selectionStart, p.selectionEnd]),
    [[1, 4, 7], [2, 4, 7]]);
  const plain = fixture(t, () => jsx('textarea', { value: 'foo', onChange() {} }))('unrelated');
  assert.ok(!plain.root.events.includes('select'));
});

test('a disabled field cannot dispatch a selection or retain text after release', (t) => {
  const ref = { current: null };
  const open = fixture(t, () => jsx('textarea', {
    value: 'notes', ref, disabled: true,
    onSelect() { assert.fail('disabled selection'); },
  }));
  const field = open('disabled');
  assert.ok(!field.root.events.includes('select'));
  const control = ref.current;
  control.setSelectionRange(0, 5);
  assert.equal(control.selectionEnd, 0);
  field.dispatch({ type: 'select', selectionStart: 1, selectionEnd: 3 });
  assert.deepEqual(field.writes(), []);
  field.close();
  assert.equal(control.value, undefined);
  assert.equal(control.setSelectionRange, undefined);
});

test('only explicit positive textarea edit numbers may preserve history', t => {
  for (const [tag, request, expected] of [
    ['textarea', 1, 1], ['textarea', 0x7fffffff, 0x7fffffff], ['textarea', 0x80000000],
    ['textarea', -1], ['textarea', 0], ['textarea', 1.5], ['textarea', '1'], ['input', 1],
  ]) {
    const open = fixture(t, () => jsx(tag, {
      'data-plugin-edit-request': request, 'data-edit-request': 77, value: 'one', onChange() {},
    }));
    const pad = open('scratch');
    assert.equal(pad.root.props.editRequest, expected);
    pad.close();
  }
});
