import assert from 'node:assert/strict';
import { test } from 'node:test';
import { useState } from './author-react.mjs';
import { jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';

const sheet = `
  main {font-family:system-ui;font-size:13px;line-height:1.45}
  span {display:inline-block;overflow:hidden;width:120px;height:5px}
`;

function page(t, css, render) {
  const diagnostics = [];
  const rules = compileRules(sheet + css, 'screen.css', diagnostics);
  // Whether an inline block is supported depends on its siblings at runtime.
  assert.ok(diagnostics.some(d => d.feature === 'display'));
  let receive, eventId = 0;
  const ops = [];
  const handle = registerHostReactView({
    onDidReceiveMessage(_, cb) {
      receive = cb;
      return { dispose() { receive = null; } };
    },
    postMessage(_, message) { ops.push(...message.ops); },
  }, 'inline', render, rules);
  t.after(() => handle.dispose());
  const instanceId = 'sample';
  receive({ kind: 'host-ui.open', instanceId });
  return {
    root: ops[0].node,
    send(node, type) {
      ops.length = 0;
      receive({ kind: 'host-ui.event', instanceId, event: { type, nodeId: node.id, eventId: ++eventId } });
      return ops;
    },
    close() { receive({ kind: 'host-ui.close', instanceId }); },
  };
}

const pair = () => jsx('main', { children: [
  jsx('span', {children:'A'}, 'a'),
  jsx('span', {}, 'b'),
] });

test('fixed inline boxes share a line without shrinking and align to the parent font', t => {
  for (const [css, top, wrap, justify] of [
    ['', 9, true, 'start'],
    ['font:inherit;font-family:Arial;font-size:14px;line-height:1.2;text-align:center', 8, true, 'center'],
    ['font-family:"JetBrains Mono";font-size:14px;white-space:nowrap;text-align:right', 10, false, 'end'],
    ['font-size:0', 0, true, 'start'],
  ]) {
    const { root } = page(t, 'main{' + css + '}', pair);
    const [line] = root.children;
    assert.equal(line.props.direction, 'row');
    assert.equal(line.props.wrap ?? false, wrap);
    assert.equal(line.props.justify, justify);
    for (const { props: {layout} } of line.children) {
      assert.equal(layout.mt ?? 0, top);
      assert.equal(layout.width, 120);
      assert.equal(layout.height, 5);
      assert.equal(layout.flexShrink, 0);
    }
  }
});

test('unequal heights use the current line baseline even after an isolated hover', t => {
  const p = page(t, 'span:first-child { height:28px } span:last-child:hover { height:10px }', pair);
  const [line] = p.root.children;
  assert.equal(line.props.align, 'end');
  const [tall, short] = line.children;
  assert.equal(tall.props.layout.mt ?? 0, 0);
  assert.equal(short.props.layout.mt, 9);
  assert.equal(tall.props.layout.mb, short.props.layout.mb);
  for (const [type, top] of [['mouseenter', 4], ['mouseleave', 9]]) {
    const [change] = p.send(short, type);
    assert.equal(change.nodeId, short.id);
    assert.equal(change.props.layout.mt, top);
  }
});

test('mixed text, unknown baselines, flex and grid keep their direct children', t => {
  for (const css of [
    'main{display:flex}', 'main{display:grid}', 'main{direction:rtl}', 'main{font-family:unknown}',
    'span{overflow:visible}', 'span{height:auto}', 'span{width:40%}', 'span{position:absolute}',
    'span{vertical-align:middle}', 'span{margin:1px}',
  ])
    assert.equal(page(t, css, pair).root.children.length, 2, css);
  assert.equal(page(t, '', () => jsx('main', {
    children: [jsx('span', {}, 'a'), 'Caption'],
  })).root.children.length, 2);
});

test('resize and cancel keep the same click targets, close drops stale input', t => {
  const events = [];
  const p = page(t, '', function Example() {
    const [wide, change] = useState(false);
    return jsx('main', {
      style: {width: wide ? 260 : 160},
      children: [
        jsx('span', { style: { height: wide ? 29 : 10 }, onClick() { change(!wide); } }, 'toggle'),
        jsx('span', {
          onPointerDown() { events.push('start'); },
          onPointerCancel() { events.push('cancel'); },
        }, 'other'),
      ],
    });
  });
  const [toggle, other] = p.root.children[0].children;
  for (let i=0; i<100; i++) {
    p.send(other, 'pointerdown');
    const ops = p.send(toggle, 'click');
    assert.equal(ops.length, 2);
    assert.ok(ops.every(op => op.op === 'replaceProps'));
    assert.equal(ops.find(op => op.nodeId === p.root.id).props.layout.width, i % 2 ? 160 : 260);
    assert.equal(ops.find(op => op.nodeId === toggle.id).props.layout.mt ?? 0, i % 2 ? 4 : 0);
    p.send(other, 'pointercancel');
  }
  p.close();
  p.send(other, 'pointerdown');
  assert.deepEqual(events, Array.from({length:100}, () => ['start','cancel']).flat());
});

test('simple mono runs and fixed boxes share a baseline in either order', t => {
  const css = 'main{font-family:"JetBrains Mono", monospace; font-size:14px}';
  const part = jsx('span', {}, 'meter');
  for (const children of [['AB7', part], [part, 'AB7']]) {
    const { root } = page(t, css, () => jsx('main', { children }));
    const [line] = root.children;
    assert.equal(line.props.align, 'end');
    const word = line.children.find(child => child.kind === 'Text');
    assert.equal(word.props.layout.width, 25.2);
    assert.equal(word.props.layout.flexShrink, 0);
    assert.equal(word.props.noWrap, true);
    assert.equal(word.children[0].text, 'AB7');
  }
  for (const [extra, value] of [
    ['', 'needs wrapping'], ['', 'name:'], ['', '中'], ['', 'a'.repeat(129)],
    ['main{letter-spacing:2px}', 'abc'], ['main{word-break:break-all}', 'abc'],
  ]) {
    const { root } = page(t, css + extra, () => jsx('main', { children: [part, value] }));
    assert.equal(root.children.length, 2);
    assert.notEqual(root.children[1].props.layout?.flexShrink, 0);
  }
});
