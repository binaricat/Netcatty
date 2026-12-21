import { test } from 'node:test';
import assert from 'node:assert/strict';
import { jsx, registerHostReactView, PluginCodeEditor, bindEnvironment } from './runtime.mjs';
import { useState } from 'react';
import { findMatches, findOffsets, hasUnsafeBacktracking, replaceHits, replaceRegexHits } from './editor-input-find.mjs';

function setup(t, value, locale, readOnly = false) {
  const ops = [];
  let listener, count = 0;
  const views = {
    postMessage(_, update) { ops.push(...update.ops); },
    onDidReceiveMessage(_, cb) { listener = cb; return { dispose() { listener = null; } }; },
  };
  bindEnvironment(views, { locale });
  const effects = [];
  const reg = registerHostReactView(views, 'letters', () => {
    const [document, setDocument] = useState(value);
    return jsx(PluginCodeEditor, {
    value: document, readOnly, language: 'plaintext', lineNumbers: 'off',
    onChange(e) { effects.push(e.value); setDocument(e.value); },
    onShortcut(e) { effects.push(e.shortcut); },
    onExecute() { effects.push('execute'); },
    onFormat() { effects.push('format'); },
    });
  });
  t.after(() => reg.dispose());
  const instanceId = 'mounted';
  listener({ kind: 'host-ui.open', instanceId });
  const editor = ops[0].node.children[0];
  assert.equal(editor.kind, 'Textarea');
  assert.ok(editor.props.retainedKeys.includes('mod+f'));
  const send = (node, type, data) => {
    ops.length = 0;
    listener({ kind: 'host-ui.event', instanceId,
      event: { nodeId: node.id, type, eventId: ++count, ...data } });
  };
  const key = (node, key, mods = {}) => send(node, 'keydown', { key, ...mods });
  function open(from = 0, to = from) {
    key(editor, 'f', { metaKey: true, selectionStart: from, selectionEnd: to });
    return ops.find(op => op.node?.props?.layout?.dialog)?.node;
  }
  function hits(label, start, end) {
    assert.ok(ops.some(op => op.op === 'setText' && op.text === label), label);
    const selection = ops.find(op => op.nodeId === editor.id && op.props?.selectionRequest)?.props;
    assert.deepEqual([selection?.selectionStart, selection?.selectionEnd], [start, end]);
    if (selection) assert.equal(selection.value, value);
  }
  return { ops, editor, effects, send, key, open, hits };
}

test('literal Unicode offsets, overlapping prefixes, no regex syntax and a bounded large document', () => {
  assert.deepEqual([...findOffsets('İ🌱A. *a. [a. ]', 'a.')], [3, 7, 11]);
  assert.deepEqual([...findOffsets('a*a*.a*.', 'A*.')], [2, 5]);
  assert.deepEqual([...findOffsets('aaaaaa', 'aaa')], [0, 3]);
  assert.deepEqual([...findOffsets('abababababac', 'ababac')], [6]);
  assert.deepEqual([...findOffsets('one two', '')], []);
  const text = 'a'.repeat(131072);
  const matches = findOffsets(text, 'A');
  assert.equal(matches.length, 131072);
  assert.equal(matches.byteLength, 524288);
  assert.equal(matches.at(-1), 131071);
  assert.equal(findOffsets(text, 'a'.repeat(511) + 'B').length, 0);
  assert.equal(findOffsets(text + 'a', 'a').length, 0);
  assert.equal(findOffsets(text, 'a'.repeat(513)).length, 0);
});

test('read-only editor wraps via keyboard and buttons, never mutating text or forwarding Escape', t => {
  const p = setup(t, '🌱海洋 / 海洋', 'zh-CN', true);
  const bar = p.open();
  assert.ok(bar);
  const [field, , , , , prev, next, close] = bar.children[0].children;
  assert.equal(field.props.placeholder, '查找');
  assert.ok(field.props.layout.autoFocus);
  assert.ok(prev.props.disabled && next.props.disabled);
  p.send(field, 'input', { value: '海洋' });
  p.hits('1 / 2', 2, 4);
  p.send(prev, 'click');
  p.hits('2 / 2', 7, 9);
  p.send(next, 'click');
  p.hits('1 / 2', 2, 4);
  p.key(field, 'Enter', { shiftKey: true });
  p.hits('2 / 2', 7, 9);
  p.key(field, 'Enter');
  p.hits('1 / 2', 2, 4);
  p.send(field, 'input', { value: '不存在' });
  p.hits('0 / 0', 2, 2);
  p.send(close, 'click');
  assert.ok(p.ops.some(op => op.op === 'remove' && op.index === 1));
  assert.deepEqual(p.effects, []);
});

test('selection seeds the correct occurrence, composition and modifiers do not trigger search commands', t => {
  const p = setup(t, 'red blue red', 'en');
  p.key(p.editor, 'f', { ctrlKey: true, isComposing: true });
  assert.equal(p.ops.length, 0);
  p.key(p.editor, 'f', { ctrlKey: true, shiftKey: true });
  assert.deepEqual(p.effects, ['format']);
  const bar = p.open(9, 12);
  const [field] = bar.children[0].children;
  assert.equal(field.props.value, 'red');
  assert.equal(field.props.placeholder, 'Find');
  assert.equal(bar.children[0].children[4].children[0].text, '2 / 2');
  for (const key of ['Escape', 'Enter']) {
    p.key(field, key, { isComposing: true });
    assert.equal(p.ops.length, 0);
  }
  p.key(field, 'Enter');
  p.hits('1 / 2', 0, 3);
  p.key(field, 'Escape');
  assert.ok(p.ops.some(op => op.op === 'remove' && op.index === 1));
  assert.deepEqual(p.effects, ['format']);
});

test('closing the search releases the field and old instance events do nothing', t => {
  const p = setup(t, 'log');
  for (let i = 0; i < 100; i++) {
    const bar = p.open();
    const [field] = bar.children[0].children;
    p.key(field, 'Escape');
    assert.ok(p.ops.some(op => op.op === 'remove' && op.index === 1));
    p.send(field, 'input', { value: 'log' });
    assert.equal(p.ops.length, 0);
  }
  assert.deepEqual(p.effects, []);
});

test('replace literal text once and then all via the same controlled field', t => {
  const p = setup(t, '🌱red RED red', 'en');
  p.key(p.editor, 'f', { metaKey: true, altKey: true, selectionStart: 2, selectionEnd: 5 });
  const bar = p.ops.find(op => op.node?.props?.layout?.dialog).node;
  const [field, , , all] = bar.children[1].children;
  assert.equal(bar.props.layout.bottom, 4);
  assert.equal(field.props.placeholder, 'Replace');
  assert.equal(field.props.layout.autoFocus, true);
  p.send(field, 'input', { value: '中🌧$&' });
  p.key(field, 'Enter', { isComposing: true });
  p.key(field, 'Enter', { repeat: true });
  assert.deepEqual(p.effects, []);
  p.key(field, 'Enter');
  assert.deepEqual(p.effects, ['🌱中🌧$& RED red']);
  const selection = p.ops.findLast(op => op.nodeId === p.editor.id && op.props?.selectionRequest)?.props;
  assert.deepEqual([selection?.selectionStart, selection?.selectionEnd], [8, 11]);
  assert.equal(selection.editRequest, 1);
  p.send(all, 'click');
  assert.deepEqual(p.effects, ['🌱中🌧$& RED red', '🌱中🌧$& 中🌧$& 中🌧$&']);
  p.key(field, 'Enter', { metaKey: true });
  assert.equal(p.effects.length, 2);
});

test('toggle, delete, close and ignore unmounted actions; read-only has no replace controls', t => {
  const r = setup(t, '文文', 'zh-CN', true);
  r.key(r.editor, 'h', { ctrlKey: true });
  assert.equal(r.ops.length, 0);
  assert.equal(r.open().children[0].children.length, 8);
  const p = setup(t, '文文', 'zh-CN');
  const toggle = p.open(0, 1).children[0].children[7];
  assert.equal(toggle.props.title, '切换替换');
  p.send(toggle, 'click');
  const [field, , one, all] = p.ops.find(op => op.node)?.node.children ?? [];
  assert.equal(field.props.placeholder, '替换');
  p.send(one, 'click');
  p.key(field, 'Enter', { metaKey: true });
  assert.deepEqual(p.effects, ['文', '']);
  p.key(field, 'Escape');
  p.send(all, 'click');
  assert.equal(p.effects.length, 2);
});

test('reject oversized changes before building output; a replacement never searches its own output', t => {
  const value = 'a'.repeat(131072);
  const hits = findOffsets(value, 'a');
  assert.equal(replaceHits(value, hits, 1, 'x'.repeat(512), 0, true), null);
  assert.equal(replaceHits(value, hits, 1, 'xx', 5, false), null);
  assert.equal(replaceHits(value, hits, 1, 'b', 0, true), 'b'.repeat(131072));
  const p = setup(t, 'a'.repeat(300), 'en');
  p.key(p.editor, 'h', { ctrlKey: true, selectionStart: 0, selectionEnd: 1 });
  const [field, , , all] = p.ops.find(op => op.node?.props?.layout?.dialog).node.children[1].children;
  p.send(field, 'input', { value: 'a'.repeat(512) });
  p.send(all, 'click');
  assert.deepEqual(p.effects, []);
  assert.match(JSON.stringify(p.ops), /Replacement too long/);
  p.send(field, 'input', { value: 'aa' });
  p.send(all, 'click');
  assert.deepEqual(p.effects, ['a'.repeat(600)]);
});

test('closing a view with replace open releases its change callback and invalidates old buttons', async t => {
  if (!global.gc) {
    const { execFileSync } = await import('node:child_process');
    execFileSync(process.execPath, ['--expose-gc', '--test-name-pattern=^closing a view with replace', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 20000, stdio: 'inherit' });
    return;
  }
  const callbacks = [];
  let listener, bar, editorId, calls = 0, serial = 0;
  const reg = registerHostReactView({
    postMessage(_, update) {
      for (const op of update.ops) {
        if (op.node?.props?.layout?.dialog) bar = op.node;
        if (op.node?.children?.[0]?.kind === 'Textarea') editorId = op.node.children[0].id;
      }
    },
    onDidReceiveMessage(_, receive) {
      listener = receive;
      return { dispose() { listener = undefined; } };
    },
  }, 'test', () => {
    const update = () => { calls++; };
    callbacks.push(new WeakRef(update));
    return jsx(PluginCodeEditor, { value: '🍊'.repeat(8000), onChange: update, lineNumbers: 'off' });
  });
  t.after(() => reg.dispose());
  for (let i = 0; i < 100; i++) {
    const instanceId = 'editor-' + i;
    listener({ kind: 'host-ui.open', instanceId });
    const event = (nodeId, type, more) => listener({ kind: 'host-ui.event', instanceId,
      event: { nodeId, type, eventId: ++serial, ...more } });
    event(editorId, 'keydown', { key: 'h', ctrlKey: true, selectionStart: 0, selectionEnd: 2 });
    const all = bar.children[1].children[3].id;
    event(bar.children[0].children[1].id, 'click');
    event(bar.children[1].children[1].id, 'click');
    if (i % 2) event(all, 'click');
    listener({ kind: 'host-ui.close', instanceId });
    event(all, 'click');
    bar = undefined;
  }
  assert.equal(calls, 50);
  assert.equal(callbacks.length, 100);
  await new Promise(resolve => setImmediate(resolve));
  for (let pass = 0; pass < 2; pass++) await global.gc({ type: 'major', execution: 'async' });
  assert.equal(callbacks.filter(ref => ref.deref()).length, 0);
});

test('identifier-only and exact case modes match the Electron editor for mixed text', async () => {
  const { SearchParams, Searcher } = await import('monaco-editor/esm/vs/editor/common/model/textModelSearch.js');
  const { USUAL_WORD_SEPARATORS } = await import('monaco-editor/esm/vs/editor/common/core/wordHelper.js');
  const doc = "id ID Id idx user_id id2 id$ 你好id (id) \r\nid\t🌱id🌱 \n中文.中文名 '中文' id.id id_id";
  for (const term of ['id', 'ID', 'Id', '中文', '.id', 'id.', 'id_id', '🌱', '$']) {
    for (const matchCase of [false, true]) for (const wholeWord of [false, true]) {
      const p = new SearchParams(term, false, matchCase, wholeWord ? USUAL_WORD_SEPARATORS : null).parseSearchRequest();
      const search = new Searcher(p.wordSeparators, p.regex);
      const expected = [];
      for (let match; (match = search.next(doc));) expected.push(match.index);
      assert.deepEqual([...findOffsets(doc, term, matchCase, wholeWord)], expected, JSON.stringify({term, matchCase, wholeWord}));
    }
  }
  assert.ok(findOffsets('x'.repeat(131071) + 'y', 'y').buffer.byteLength < 1024);
});

test('preserve case agrees with the Electron editor and accounts for expanding replacements', async () => {
  const { buildReplaceStringWithCasePreserved: expected } = await import('monaco-editor/esm/vs/base/common/search.js');
  for (const word of ['id','ID','Id','iD','Old_Name','old-NAME','Σ','ABC','foo_Bar-Baz','a-B_c','中文']) {
    for (const replacement of ['neW','new_name','New-ID','ß','foo_Bar-Baz','']) {
      assert.equal(replaceHits(word, [0], word.length, replacement, 0, true, true), expected([word], replacement));
    }
  }
  const limit = 'A'.repeat(131072);
  assert.equal(replaceHits(limit, [0], 1, 'ß', 0, false, true), null);
  assert.equal(replaceHits(limit, [0], 1, 'ß', 0, true, true), null);
});

test('search switches change the active matches and preserve case only on request', t => {
  const p = setup(t, 'id Id ID id2 user_id', 'en');
  p.key(p.editor, 'h', { ctrlKey: true, selectionStart: 0, selectionEnd: 2 });
  const bar = p.ops.find(op => op.node?.props?.layout?.dialog).node;
  const button = title => bar.children.flatMap(row => row.children).find(node => node.props?.title === title);
  const [field] = bar.children[0].children;
  const [replacement] = bar.children[1].children;
  const match = button('Match case');
  assert.equal(match.props.layout.ariaPressed, false);
  p.send(match, 'click');
  assert.ok(p.ops.some(op => op.nodeId === match.id && op.props?.layout?.ariaPressed));
  p.send(button('Match whole word'), 'click');
  assert.ok(p.ops.some(op => op.text === '1 / 1'));
  p.key(field, 'c', { altKey: true, metaKey: true, isComposing: true });
  assert.equal(p.ops.length, 0);
  p.key(field, 'c', { altKey: true, metaKey: true });
  assert.ok(p.ops.some(op => op.text === '1 / 3'));
  p.send(replacement, 'input', { value: 'key' });
  p.key(replacement, 'p', { altKey: true });
  assert.deepEqual(p.effects, []);
  p.send(button('Replace all'), 'click');
  assert.deepEqual(p.effects, ['key Key KEY id2 user_id']);
});

test('regex mode supports capture-group replacement, zero-length guards, invalid-regex recovery, and ReDoS protection', async t => {
  // ReDoS nested quantifier guard rejects pathological patterns without blocking safe ones.
  assert.equal(hasUnsafeBacktracking('(a+)+$'), true);
  assert.equal(hasUnsafeBacktracking('([a-z]+)+'), true);
  assert.equal(hasUnsafeBacktracking('(a*)*'), true);
  assert.equal(hasUnsafeBacktracking('(a+){2,}'), true);
  assert.equal(hasUnsafeBacktracking('(\\w+),\\s*(\\w+)'), false);
  assert.equal(hasUnsafeBacktracking('(foo|bar)+'), false);
  assert.equal(hasUnsafeBacktracking('(\\d{1,3}\\.){3}\\d{1,3}'), false);

  const unsafe = findMatches('a'.repeat(40) + '!', '(a+)+$', { regex: true });
  assert.equal(unsafe.error, 'unsafe-regex');
  assert.equal(unsafe.starts.length, 0);

  // Zero-length matches advance cleanly without infinite loops or splitting surrogate pairs.
  const zero = findMatches('🌱a\nb', '^|a*', { regex: true });
  assert.equal(zero.error, null);
  assert.ok(zero.starts.length > 0 && zero.starts.length <= 10);
  for (let i = 0; i < zero.starts.length; i++) {
    assert.notEqual(zero.starts[i], 1, 'must not split high/low surrogate pair');
  }

  // Parity with Monaco Searcher for regex + matchCase + wholeWord.
  const { SearchParams, Searcher } = await import('monaco-editor/esm/vs/editor/common/model/textModelSearch.js');
  const { USUAL_WORD_SEPARATORS } = await import('monaco-editor/esm/vs/editor/common/core/wordHelper.js');
  const sample = 'user_1 = 10\nUSER_2 = 200\nother = 3\nuser_30 = 40';
  for (const matchCase of [false, true]) {
    for (const wholeWord of [false, true]) {
      const sp = new SearchParams('user_\\d+', true, matchCase, wholeWord ? USUAL_WORD_SEPARATORS : null).parseSearchRequest();
      const monacoSearcher = new Searcher(sp.wordSeparators, sp.regex);
      const expected = [];
      for (let m; (m = monacoSearcher.next(sample));) expected.push([m.index, m.index + m[0].length]);
      const actual = findMatches(sample, 'user_\\d+', { regex: true, matchCase, wholeWord });
      assert.equal(actual.error, null);
      assert.deepEqual(
        Array.from(actual.starts, (s, i) => [s, actual.ends[i]]),
        expected,
      );
    }
  }

  // Capture groups ($1, $2, $&, $$, $<name>, \t, \n) and size limit enforcement.
  const src = 'foo=12, bar=345';
  const m = findMatches(src, '(?<k>[a-z]+)=(\\d+)', { regex: true });
  const replaced = replaceRegexHits(src, m.starts, m.ends, m.regex, '$$[$& -> $<k>:$2]', 0, true);
  assert.equal(replaced.value, '$[foo=12 -> foo:12], $[bar=345 -> bar:345]');
  const big = 'a'.repeat(131072);
  const bm = findMatches(big, 'a', { regex: true });
  assert.equal(replaceRegexHits(big, bm.starts, bm.ends, bm.regex, '$$&$$&', 0, true), null);

  // Interactive FindBar regex toggle (Alt+R and button), invalid syntax UI error, and capture replacement.
  const p = setup(t, 'item_1: 10\nitem_2: 25', 'en');
  p.key(p.editor, 'h', { ctrlKey: true });
  const bar = p.ops.find(op => op.node?.props?.layout?.dialog).node;
  const findBtn = title => bar.children.flatMap(r => r.children ?? []).find(n => n.props?.title === title);
  const [queryField] = bar.children[0].children;
  const [replaceField] = bar.children[1].children;
  const regexToggle = findBtn('Use regular expression');
  assert.equal(regexToggle.props.layout.ariaPressed, false);
  p.key(queryField, 'r', { altKey: true });
  assert.ok(p.ops.some(op => op.nodeId === regexToggle.id && op.props?.layout?.ariaPressed === true));

  // Invalid regex shows inline error and disables actions without crashing.
  p.send(queryField, 'input', { value: '([unclosed' });
  assert.match(JSON.stringify(p.ops), /Invalid regular expression/);
  p.send(findBtn('Replace all'), 'click');
  assert.deepEqual(p.effects, []);

  // Valid regex highlights variable-length matches and replaces with capture groups.
  p.send(queryField, 'input', { value: 'item_(\\d+): (\\d+)' });
  assert.ok(p.ops.some(op => op.op === 'setText' && op.text === '1 / 2'));
  const sel = p.ops.findLast(op => op.nodeId === p.editor.id && op.props?.selectionRequest)?.props;
  assert.deepEqual([sel?.selectionStart, sel?.selectionEnd], [0, 10]);
  p.send(replaceField, 'input', { value: 'row#$1=$2 ($$)' });
  p.send(findBtn('Replace one'), 'click');
  assert.deepEqual(p.effects, ['row#1=10 ($)\nitem_2: 25']);
  p.send(findBtn('Replace all'), 'click');
  assert.deepEqual(p.effects, ['row#1=10 ($)\nitem_2: 25', 'row#1=10 ($)\nrow#2=25 ($)']);
});
