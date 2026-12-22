import { test } from 'node:test';
import assert from 'node:assert/strict';
import { useState } from 'react';
import { jsx, registerHostReactView, PluginCodeEditor } from './runtime.mjs';
import { complete } from './editor-input-completion.mjs';

function fixture(t, initial, config = {}) {
  const changes = [], executions = [], selections = [], formats = [], shortcuts = [], updates = [];
  let listener;
  const instanceId = 'document';
  const reg = registerHostReactView({
    postMessage(_, msg) { updates.push(msg); },
    onDidReceiveMessage(_, receive) {
      listener = receive;
      return { dispose() { listener = null; } };
    },
  }, 'test', () => {
    const [value, setValue] = useState(initial);
    return jsx(PluginCodeEditor, {
      value,
      onChange(d) { changes.push(d.value); setValue(d.value); },
      onSelection(d) { selections.push(d); },
      onFormat(d) { formats.push(d); },
      onExecute(d) { executions.push(d); },
      onShortcut(d) { shortcuts.push(d.shortcut); },
      ...config,
    });
  });
  t.after(() => reg.dispose());
  listener({ kind: 'host-ui.open', instanceId });
  const field = updates[0].ops[0].node.children.find(n => n.kind === 'Textarea');
  let id = 0;
  function event(type, extra) {
    assert.ok(field.events.includes(type === 'input' ? 'change' : type), type);
    listener({ kind: 'host-ui.event', instanceId,
      event: { type, nodeId: field.id, eventId: ++id, ...extra } });
  }
  const range = (selectionStart, selectionEnd = selectionStart) => ({ selectionStart, selectionEnd });
  const key = (key, at, extra = {}) => event('keydown', { key, ...range(at), ...extra });
  const props = () => updates.flatMap(u => u.ops).filter(op => op.op === 'replaceProps' && op.nodeId === field.id).at(-1)?.props ?? field.props;
  return { updates, event, field, key, range, changes, executions, selections, formats, shortcuts, props };
}

test('execute uses verified ranges, quoted separators, multiline text, and selection precedence', t => {
  const value = "SELECT 'a;🌱';\nSELECT $$a;b$$;\nSELECT 3";
  const p = fixture(t, value);
  const start = value.indexOf('SELECT 3');
  p.event('select', p.range(start, value.length));
  assert.deepEqual(p.selections, [{ selectionStart: start, selectionEnd: value.length, selectedText: 'SELECT 3' }]);
  p.key('Enter', start, { metaKey: true, selectionEnd: value.length });
  p.key('Enter', value.indexOf('$$'), { ctrlKey: true });
  p.key('Enter', 1, { metaKey: true });
  p.key('Enter', undefined, { metaKey: true });
  p.key('Enter', 0, { metaKey: true, repeat: true });
  p.key('Enter', 0, { metaKey: true, isComposing: true });
  p.key('Enter', 0, { metaKey: true, selectionEnd: value.length + 1 });
  assert.deepEqual(p.executions, [
    { value, selectedText: 'SELECT 3', currentStatement: 'SELECT 3' },
    { value, selectedText: '', currentStatement: 'SELECT $$a;b$$' },
    { value, selectedText: '', currentStatement: "SELECT 'a;🌱'" },
  ]);
});

test('format and workbench commands leave undo and clipboard to the native field', t => {
  const p = fixture(t, 'message');
  for (const mod of ['altKey','ctrlKey','metaKey']) p.key('f', 0, { [mod]: true, shiftKey: true });
  for (const key of ['z', 'y', 'c', 'v', 'w', 's', 't', 'k']) p.key(key, 1, { metaKey: true });
  p.key('Escape', 1);
  assert.deepEqual(p.formats, Array(3).fill({ value: 'message' }));
  assert.deepEqual(p.shortcuts, ['mod+w', 'mod+s', 'mod+t', 'mod+k', 'escape']);
  assert.deepEqual(p.changes, []);
});

const completionSchema = {
  tables: [{ name: 'book', schema: 'sample', columns: [{ name: 'name' }, { name: 'notes', type: 'text' }] }],
  functions: [{ name: 'TODAY', insertText: 'TODAY()' }],
  keywords: ['HELLO'],
};

test('alias and schema completion use only the supplied model and retain text after the caret', t => {
  const p = fixture(t, 'SELECT b.n FROM book b', { completionSchema });
  p.key(' ', 10, { ctrlKey: true });
  assert.ok(p.props().retainedKeys.includes('tab'));
  p.key('ArrowDown', 10);
  p.key('Tab', 10);
  assert.deepEqual(p.changes, ['SELECT b.notes FROM book b']);
  assert.equal(p.props().selectionStart, 14);
  assert.equal(p.props().editRequest, 1);
  assert.equal(p.props().selectionEnd, 14);
  assert.ok(!p.props().retainedKeys.includes('tab'));
  assert.equal(complete('sample.', 7, completionSchema).items[0].label, 'book');
  assert.equal(complete('TOD', 3, completionSchema).items[0].insert, 'TODAY()');
  assert.equal(complete('HEL', 3, completionSchema).items[0].label, 'HELLO');
  assert.equal(complete('alias.', 6, completionSchema), null);
});

test('escape dismisses suggestions before the workbench and readonly controls reject edits', t => {
  const p = fixture(t, 'SEL');
  p.key(' ', 3, { ctrlKey: true });
  p.key('Escape', 3);
  assert.deepEqual(p.shortcuts, []);
  p.key('Escape', 3);
  assert.deepEqual(p.shortcuts, ['escape']);
  const locked = fixture(t, 'SEL', { readOnly: true });
  locked.key(' ', 3, { ctrlKey: true });
  locked.key('f', 3, { shiftKey: true, altKey: true });
  assert.deepEqual(locked.formats, []);
  assert.ok(!locked.props().retainedKeys.includes('tab'));
});

test('the text, line numbers and highlight share the original eight pixel top inset', t => {
  const p = fixture(t, 'First line\nSecond line', { language: 'plaintext', lineNumbers: 'on' });
  const { pt, pb } = p.field.props.layout;
  assert.deepEqual([pt, pb], [8, 8]);
  const layers = p.updates[0].ops[0].node.children.filter(n => n.props.layout?.absolute);
  assert.deepEqual(layers.map(n => n.props.layout.top), [8, 8]);
});

test('a numbered verse keeps a bounded gutter while scrolling and leaves words unstyled', t => {
  const p = fixture(t, 'green leaves\n'.repeat(1000), { language: 'plaintext', lineNumbers: 'relative' });
  assert.equal(p.field.props.softWrap, false);
  assert.deepEqual(p.field.props.decorations, []);
  assert.ok(p.field.events.includes('scroll'));
  assert.ok(JSON.stringify(p.updates[0]).length < 100000, 'do not mount 1,001 line numbers');
  const before = p.updates.length;
  p.event('scroll', { scrollLeft: 0, scrollTop: 2010 });
  const ops = p.updates.slice(before).flatMap(update => update.ops);
  assert.ok(ops.length);
  assert.ok(!ops.some(op => op.nodeId === p.field.id), 'scrolling must not replace the input');
  p.event('select', p.range(13, 18));
  assert.equal(p.selections[0].selectedText, 'green');
  assert.deepEqual(p.changes, []);
});

test('the recipe distinguishes property names from values after emoji, even when wrapped', t => {
  const value = '{"fruit":"🍊", "cups":2, "chilled":true}';
  const p = fixture(t, value, { language: 'json', wordWrap: 'on', lineNumbers: 'off' });
  assert.equal(p.field.props.softWrap, true);
  assert.ok(!p.field.events.includes('scroll'));
  const parts = p.field.props.decorations;
  assert.deepEqual(parts.map(part => value.slice(part.start, part.end)),
    ['"fruit"', '"🍊"', '"cups"', '2', '"chilled"', 'true']);
  assert.notEqual(parts[0].colorRgba, parts[1].colorRgba);
  assert.equal(parts[0].colorRgba, parts[2].colorRgba);
  assert.equal(p.field.props.layout.paddingLeft, undefined);
});

test('strings and comments are indivisible, color ranges stop at the protocol limit', t => {
  const text = "SELECT 'FROM ''WHERE''', SUM(4) /* ORDER BY */ -- JOIN\n" + 'FROM '.repeat(1000);
  const parts = fixture(t, text).field.props.decorations;
  assert.equal(parts.length, 512);
  assert.deepEqual(parts.slice(0, 8).map(({ start, end }) => text.slice(start, end)), [
    'SELECT', "'FROM ''WHERE'''", 'SUM', '(', '4', ')', '/* ORDER BY */', '-- JOIN',
  ]);
});

test('completion scans a long pasted token once and handles a quoted qualifier', () => {
  const prefix = 'abcdef'.repeat(20000);
  assert.equal(complete(prefix + '.', prefix.length + 1, completionSchema), null);
  assert.equal(complete(prefix, prefix.length, completionSchema), null);
  assert.equal(complete('SELECT "book". not', 18, completionSchema).items[0].label, 'notes');
  assert.equal(complete('TOD', 3, { functions: ['TODAY'] }).items[0].insert, 'TODAY()');
});
