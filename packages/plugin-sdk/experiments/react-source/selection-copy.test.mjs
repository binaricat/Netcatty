import assert from 'node:assert/strict';
import { test } from 'node:test';
import { jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';

test('author selection rules gate text runs without allocating a selection for every label', () => {
  const diagnostics = [];
  const rules = compileRules('.drag {user-select:none} .copy {user-select:text}', 'ui.css', diagnostics);
  assert.deepEqual(diagnostics, []);
  compileRules('.unsupported {user-select:all}', 'unsupported.css', diagnostics);
  assert.equal(diagnostics.length, 1);
  let receive;
  let root;
  const handle = registerHostReactView(
    {
      onDidReceiveMessage(_, listener) {
        receive = listener;
        return { dispose: () => { receive = null; } };
      },
      postMessage(_, message) {
        root ??= message.ops[0].node;
      },
    },
    'selection',
    () => jsx('section', { children: [
      jsx('code', { children: 'example' }, 'a'),
      jsx('div', { className: 'drag', children: [
        jsx('code', { children: 'locked' }, 'c'),
        jsx('span', { className: 'copy', children: 'unlocked' }, 'd'),
      ] }, 'b'),
      jsx('div', { className: 'copy', children: [
        jsx('span', { children: 'inherited' }, 'f'),
        jsx('span', { style: {pointerEvents: 'none'}, children: 'hidden' }, 'g'),
        jsx('span', { inert: true, children: 'inactive' }, 'h'),
      ] }, 'e'),
      jsx('span', { children: 'ordinary' }, 'i'),
      jsx('button', { children: jsx('code', {children: 'control'}) }, 'j'),
      jsx('code', { children: jsx('span', {children: 'token'}) }, 'k'),
    ] }),
    rules,
  );
  try {
    receive({ kind: 'host-ui.open', instanceId: 'example' });
    const list = [];
    function visit(node) {
      if (node.kind === 'Text') list.push([node.children[0].text, node.props.selectable]);
      for (const child of node.children ?? []) visit(child);
    }
    visit(root);
    assert.deepEqual(list, [
      ['example', true], ['locked', undefined], ['unlocked', true], ['inherited', true],
      ['hidden', undefined], ['inactive', undefined], ['ordinary', undefined],
      ['control', undefined], ['token', undefined],
    ]);
    receive({ kind: 'host-ui.close', instanceId: 'example' });
  } finally {
    handle.dispose();
  }
  assert.equal(receive, null);
});
