import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement as h } from './author-react.mjs';
import { registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';

function mount(Page, css = '') {
  let receive;
  const messages = [];
  const view = registerHostReactView({
    onDidReceiveMessage(_, listener) {
      receive = listener;
      return { dispose() { receive = undefined; } };
    },
    postMessage(_, msg) { messages.push(msg); },
  }, 'demo', Page, compileRules(css, 'demo.css', []));
  try {
    receive({ kind: 'host-ui.open', instanceId: 'one' });
    return messages.at(-1).ops[0].node;
  } finally {
    receive({ kind: 'host-ui.close', instanceId: 'one' });
    view.dispose();
  }
}

test('photo album: the icon hint is separate from its accessible name', () => {
  const button = mount(() => h('button', {
    title: 'Rotate clockwise (R)', 'aria-label': 'Rotate photo', onClick() {},
  }, h('span', {}, '↻')));
  assert.equal(button.props.title, 'Rotate photo');
  assert.equal(button.props.layout.tooltip, 'Rotate clockwise (R)');
  assert.deepEqual(button.events, ['click']);
});

test('shopping list: keep the complete label as plain text on a truncated item', () => {
  const full = 'Rice <5kg> & beans';
  const text = mount(() => h('span', { title: full }, 'Rice…'),
    'span { width: 38px; overflow: hidden; white-space: nowrap; text-overflow: ellipsis }');
  assert.equal(text.kind, 'Text');
  assert.equal(text.props.layout.tooltip, full);
  assert.equal(text.children[0].text, 'Rice…');
  assert.deepEqual(text.events, []);
});

test('no implicit tooltip from control names, visible labels, or empty and inert hints', () => {
  const tree = mount(() => h('div', {},
    h('button', { 'aria-label': 'Previous' }, '‹'),
    h('button', {}, 'Next'),
    h('input', { type: 'password', value: 'example', placeholder: 'PIN' }),
    h('span', { title: ' \t\n ' }, 'empty'),
    h('span', { title: false }, 'boolean'),
    h('span', { title: 'not interactive', inert: true }, 'inert'),
  ));
  assert.equal(tree.children.length, 6);
  for (const item of tree.children) assert.equal(item.props.layout.tooltip, undefined);
});

test('bounded Unicode titles never emit control characters or split a surrogate pair', () => {
  const title = '茶🍵'.repeat(256);
  const tree = mount(() => h('div', {},
    h('span', { title: title + 'more' }, 'tea'),
    h('span', { title: 'a\nb\u007Fc\u0000d' }, 'more'),
  ));
  assert.equal(tree.children[0].props.layout.tooltip, title);
  assert.equal(tree.children[1].props.layout.tooltip, 'a b c d');
});

test('map pins: a centered passive caption can extend past the pin up to its own limit', () => {
  const caption = (extra = '', scale = 1) => {
    const tree = mount(() => h('div', {}, h('span', {}, 'North Station')),
      `div { width: 20px; height: 20px; transform: scale(${scale}) }
       span { position:absolute; top:100%; left:50%; transform:translateX(-50%);
         max-width:120px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;
         pointer-events:none; ${extra} }`);
    return tree.children[0].props;
  };
  for (const scale of [0.5, 1, 1.25]) {
    const p = caption('', scale);
    assert.equal(p.layout.width, 120 * scale);
    assert.equal(p.textAlign, 'center');
    assert.equal(p.truncate, true);
    assert.equal(p.layout.shiftX, -0.5);
  }
  for (const css of ['pointer-events:auto', 'background:#666', 'right:0', 'transform:none',
    'white-space:normal', 'max-width:90%', 'padding-left:10px'])
    assert.equal(caption(css).layout.width, undefined, css);
  assert.equal(caption('width:80px').layout.width, 80);
});

test('fixed-height inline flex captions cannot wrap above and below a single-line strip', () => {
  const caption = '旅行: Summer photographs';
  const strip = (outer, inner = '', label = '') => mount(() =>
    h('div', {}, h('span', {}, h('span', {title: caption}, caption), h('span', {}, '4/7'))),
    'div{display:flex;height:' + outer + '} div>span{display:inline-flex;align-items:center;height:100%;' +
      inner + '} span>span{font-size:12px;line-height:1.5;' + label + '}').children[0].children[0];
  const narrow = strip('34px');
  assert.equal(narrow.props.truncate, true);
  assert.equal(narrow.props.layout.tooltip, caption);
  assert.equal(narrow.children[0].text, caption);
  for (const other of [strip('auto'), strip('60px'), strip('34px', 'flex-direction:column'),
    strip('34px', '', 'white-space:pre-wrap'), strip('34px', '', 'overflow-wrap:anywhere')])
    assert.equal(other.props.truncate, undefined);
});
