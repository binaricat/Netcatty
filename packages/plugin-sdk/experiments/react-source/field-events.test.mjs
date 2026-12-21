import { checkReleased, gcTest } from './gc-test.mjs';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createEventNode as node, dispatchEvent as dispatch } from './events.mjs';

test('deferred form updates read the field values from their own event', () => {
  const later = [];
  const root = node('form', {
    onChange(e) {
      assert.equal(e.currentTarget.tagName, 'FORM');
      assert.ok(e.isDefaultPrevented());
      later.push(() => e.currentTarget);
    },
  });
  const box = node('input', {
    type: 'checkbox',
    onChange(e) {
      later.push(() => e.currentTarget.checked);
      e.preventDefault();
    },
  }, root);
  for (const checked of [true, false]) {
    const event = dispatch(box, { type: 'input', checked });
    assert.ok(event.defaultPrevented);
  }
  for (const tag of ['input', 'textarea', 'select']) {
    const control = node(tag, {
      onChange(e) {
        e.stopPropagation();
        later.push(() => e.currentTarget.value);
      },
    }, root);
    for (const value of ['试', '']) dispatch(control, { type: 'change', value });
  }
  assert.deepEqual(later.map(read => read()), [true, null, false, null, '试', '', '试', '', '试', '']);
});

gcTest(import.meta.filename, 'retaining 1000 edits does not retain their controls or parents', async () => {
  function edit() {
    const parent = node('form');
    let retained;
    const field = node('input', { onInput(e) { retained = e; } }, parent);
    dispatch(field, { type: 'input', value: 'sample' });
    return { retained, field: new WeakRef(field), parent: new WeakRef(parent) };
  }
  const saved = Array.from({ length: 1000 }, edit);
  await checkReleased(saved.flatMap(({ field, parent }) => [field, parent]));
  for (const { retained } of saved) {
    assert.equal(retained.currentTarget.value, 'sample');
    assert.equal(retained.eventPhase, 0);
  }
});
