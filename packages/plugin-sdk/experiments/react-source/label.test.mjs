import assert from 'node:assert/strict';
import { test } from 'node:test';
import { jsx, registerHostReactView } from './runtime.mjs';

function fixture(t, tag, attrs = {}, label = {}, caption = {}) {
  let listener, root;
  const changes = [];
  const view = registerHostReactView({
    onDidReceiveMessage(_, fn) {
      listener = fn;
      return { dispose() { listener = null; } };
    },
    postMessage(_, message) {
      for (const op of message.ops) {
        if (op.op === 'insert') root ??= op.node;
        if (op.op === 'replaceProps' && op.props.layout?.focusRequest)
          changes.push([op.nodeId, op.props.layout.focusRequest]);
      }
    },
  }, 'labels', () => jsx('label', {
    ...label,
    children: [
      jsx('span', { ...caption, children: 'Caption' }),
      jsx(tag, {
        id: 'target',
        onChange() {},
        ...attrs,
        children: tag === 'select' ? jsx('option', { value: 'a', children: 'A' }) : undefined,
      }),
      jsx('button', { type: 'button', onClick() {}, children: 'Help' }),
    ],
  }));
  t.after(() => view.dispose());
  const instanceId = 'fixture';
  listener({ kind: 'host-ui.open', instanceId });
  const [text, field, button] = root.children;
  function click(node, eventId) {
    if (node.events?.includes('click'))
      listener({ kind: 'host-ui.event', instanceId, event: { type: 'click', nodeId: node.id, eventId } });
  }
  return { root, text, field, button, click, changes };
}

test('a caption can refocus the same single-line field without changing initial autofocus', (t) => {
  const { text, field, click, changes } = fixture(t, 'input', { autoFocus: true }, { htmlFor: 'target' });
  assert.equal(field.props.layout.autoFocus, true);
  click(text, 4);
  click(text, 7);
  assert.deepEqual(changes, [[field.id, 4], [field.id, 7]]);
});

test('caption clicks focus a select and a read-only textarea without opening a nested action', (t) => {
  for (const tag of ['select', 'textarea']) {
    const { text, field, root, button, click, changes } = fixture(t, tag, { readOnly: tag === 'textarea' });
    click(text, 1);
    click(field, 2);
    click(button, 3);
    click(root, 4);
    assert.deepEqual(changes, [[field.id, 1], [field.id, 4]]);
  }
});

test('disabled, inert, mismatched and cancelled labels never request focus', (t) => {
  const cancel = (e) => e.preventDefault();
  for (const params of [
    [{ disabled: true }], [{ inert: true }], [{}, { inert: true }], [{}, { htmlFor: 'other' }],
    [{ disabled: true }, { onClick() {} }], [{ inert: true }, { onClick() {} }],
    [{}, { onClickCapture: cancel }], [{}, { onClick: cancel }], [{}, {}, { onClick: cancel }],
  ]) {
    const { text, click, changes } = fixture(t, 'input', ...params);
    click(text, 1);
    assert.deepEqual(changes, []);
  }
});

test('a caption requests checkbox focus and toggles only once unless cancelled', (t) => {
  for (const cancelled of [false, true]) {
    const calls = [];
    const { text, field, click, changes } = fixture(t, 'input', {
      type: 'checkbox', checked: false, onChange: e => calls.push(e.target.checked),
    }, cancelled ? { onClick: e => e.preventDefault() } : {});
    click(text, 11);
    assert.deepEqual(calls, cancelled ? [] : [true]);
    assert.deepEqual(changes, cancelled ? [] : [[field.id, 11]]);
  }
});
