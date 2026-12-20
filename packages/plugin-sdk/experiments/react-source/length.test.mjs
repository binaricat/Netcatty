import assert from 'node:assert/strict';
import { test } from 'node:test';
import { jsx, registerHostReactView } from './runtime.mjs';
import { createEventNode, dispatchEvent } from './events.mjs';

test('plain fields forward maxLength without clipping controlled values or limiting numbers', () => {
  for (const [tag, attrs, expected] of [
    ['input', { type: 'text', maxLength: 120 }, 120],
    ['textarea', { maxLength: '1000' }, 1000],
    ['input', { type: 'search', maxLength: 0 }, 0],
    ['input', { type: 'password', maxLength: '2' }, 2],
    ['input', { type: 'number', maxLength: 1 }, undefined],
    ['textarea', {}, undefined],
    ...[null, false, '', -1, '1.5', 131073].map((maxLength) => ['textarea', { maxLength }, undefined]),
  ]) {
    let listener, props;
    const registration = registerHostReactView({
      onDidReceiveMessage(_, fn) {
        listener = fn;
        return { dispose() { listener = null; } };
      },
      postMessage(_, message) { props = message.ops[0].node.props; },
    }, 'length', () => jsx(tag, { ...attrs, value: '植🌱' }));
    try {
      listener({ kind: 'host-ui.open', instanceId: 'length' });
      assert.equal(props.maxLength, expected);
      assert.equal(props.value, '植🌱');
      const node = createEventNode(tag, attrs);
      const event = dispatchEvent(node, { type: 'input', value: '' });
      if (attrs.type !== 'number') assert.equal(event.target.maxLength, expected ?? -1);
    } finally {
      registration.dispose();
    }
  }
});
