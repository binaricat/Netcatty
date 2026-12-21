import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PLUGIN_ACCESSIBLE_ROLES } from '@netcatty/plugin-contract';
import { createElement as h } from './author-react.mjs';
import { registerHostReactView } from './runtime.mjs';

function mount(Page) {
  let receive;
  const messages = [];
  const view = registerHostReactView({
    onDidReceiveMessage(_, listener) {
      receive = listener;
      return { dispose() { receive = undefined; } };
    },
    postMessage(_, msg) { messages.push(msg); },
  }, 'example', Page, []);
  try {
    receive({ kind: 'host-ui.open', instanceId: 'example' });
    return messages.at(-1).ops[0].node;
  } finally {
    receive({ kind: 'host-ui.close', instanceId: 'example' });
    view.dispose();
  }
}

test('gallery exposes tabs and a disclosure without granting actions or moving focus', () => {
  const gallery = mount(() => h('nav', { role: 'tablist', 'aria-label': 'Sources' },
    h('button', { role: 'tab', 'aria-selected': true }, 'Photos'),
    h('button', { role: 'tab', 'aria-selected': 'false' }, 'Videos'),
    h('button', { 'aria-expanded': 'false', 'aria-pressed': 'mixed', 'aria-label': '筛选' }, '▽'),
    h('div', { role: 'alert' }, 'No results'),
  ));
  assert.equal(gallery.props.layout.role, 'tablist');
  assert.equal(gallery.props.layout.ariaLabel, 'Sources');
  const [photos, videos, filter, alert] = gallery.children.map(n => n.props.layout);
  assert.equal(photos.role, 'tab');
  assert.equal(photos.ariaSelected, true);
  assert.equal(videos.ariaSelected, false);
  assert.equal(filter.ariaExpanded, false);
  assert.equal(filter.ariaPressed, 'mixed');
  assert.equal(filter.ariaLabel, '筛选');
  assert.equal(alert.role, 'alert');
  assert.equal(alert.tabIndex, undefined);
  assert.deepEqual(gallery.children[3].events, []);
  assert.equal(gallery.props.layout.modal, undefined);
});

test('music picker keeps list selection separate from menu names and field values', () => {
  const root = mount(() => h('section', { role: 'dialog', 'aria-label': 'Playlist' },
    h('ul', { role: 'listbox' },
      h('li', { role: 'option', 'aria-selected': false }, 'Jazz')),
    h('div', { role: 'menu' },
      h('button', { role: 'menuitem', 'aria-label': 'Queue song' }, '+')),
    h('select', { 'aria-label': 'Genre', value: '1' }, h('option', { value: '1' }, 'Jazz')),
    h('input', { type: 'checkbox', 'aria-label': 'Shuffle', checked: false }),
    h('textarea', { 'aria-label': 'Comments', value: 'good' }),
    h('input', { type: 'password', 'aria-label': 'PIN', value: 'private' }),
  ));
  assert.equal(root.props.layout.role, 'dialog');
  assert.equal(root.props.layout.modal, undefined);
  const [list, menu, ...fields] = root.children;
  assert.equal(list.props.layout.role, 'listbox');
  assert.equal(list.children[0].props.layout.role, 'option');
  assert.equal(list.children[0].props.layout.ariaSelected, false);
  assert.equal(menu.props.layout.role, 'menu');
  assert.equal(menu.children[0].props.layout.role, 'menuitem');
  assert.deepEqual(fields.map(f => f.props.layout.ariaLabel), ['Genre', 'Shuffle', 'Comments', 'PIN']);
  assert.equal(fields[0].props.value, '1');
  assert.equal(fields[2].props.value, 'good');
  assert.equal(fields[3].props.layout.tooltip, undefined);
});

test('only declared roles and bounded Unicode labels reach the surface', () => {
  const roles = mount(() => h('div', {}, ...PLUGIN_ACCESSIBLE_ROLES.map(role => h('span', { role }, role))));
  assert.deepEqual(roles.children.map(n => n.props.layout.role), PLUGIN_ACCESSIBLE_ROLES);
  const invalid = mount(() => h('div', {},
    h('span', { role: 'window', 'aria-label': null, 'aria-expanded': 0, 'aria-selected': 'mixed',
      'aria-pressed': 'falsey', 'aria-actions': ['focus'] }, 'Text'),
    h('div', { inert: true, role: 'alert', 'aria-label': 'Ignored' }, 'Inactive'),
    h('span', { 'aria-label': '🍵'.repeat(513) }, 'Tea'),
    h('span', { 'aria-label': '茶\u0000\u007fx' }, 'Tea'),
    h('span', { 'aria-pressed': false }, 'Off'),
  ));
  for (const item of invalid.children.slice(0, 2)) {
    assert.deepEqual(Object.keys(item.props.layout).filter(k => /^(role|aria)/.test(k)), []);
  }
  assert.equal(invalid.children[2].props.layout.ariaLabel, '🍵'.repeat(512));
  assert.equal(invalid.children[3].props.layout.ariaLabel, '茶  x');
  assert.equal(invalid.children[4].props.layout.ariaPressed, false);
});

test('decorative images cannot replace the name of the enclosing button', () => {
  const gallery = mount(() => h('button', { id: 'options' },
    h('img', { src: 'asset:assets/a.svg', alt: 'Decorative', 'aria-hidden': 'true', 'aria-label': 'Gear' }),
    'Settings'));
  assert.equal(gallery.props.title, 'Settings');
  assert.equal(gallery.props.anchorId, 'options');
  const image = gallery.children[0].children[0].props;
  assert.equal(image.layout.ariaLabel, undefined);
  assert.equal(image.alt, 'Decorative'); // The missing-resource fallback is still visible.
});

test('implicit field names use visible captions, never nearby actions, options or input values', () => {
  const fields = mount(() => h('section', null,
    h('label', null, h('input', {type:'checkbox'}), h('span', null, 'email')),
    h('label', null, ' 通知 ', h('span', {'aria-hidden':'true'}, '★'),
      h('strong', null, '声音'), h('span', {style: {position: 'absolute'}}, 'Overlay'),
      h('span', {onClick() {}}, 'Other action'), h('input', {value:'secret'}), h('button', null, 'Reset')),
    h('label', null, 'Font', h('select', null, h('option', null, 'Times'))),
    h('label', null, h('textarea', {'aria-label':'Author label'}), 'Note'),
    h('label', {htmlFor:'other'}, 'Name', h('input', {id:'target'})),
    h('label', null, h('span', {hidden:true}, 'Secret'), h('input', {type:'checkbox', disabled:true}), 'Archive'),
    h('label', null, h('input', {type:'checkbox'}), '界'.repeat(10000)),
  )).children;
  const names = fields.map(row => row.children.find(child =>
    ['Checkbox','Input','Select','Textarea'].includes(child.kind)).props.layout.ariaLabel);
  assert.deepEqual(names, ['email', '通知 声音', 'Font', 'Author label', undefined, 'Archive', '界'.repeat(512)]);
});

test('a polite status names the current plain messages, not fields or decorative content', () => {
  const notice = mount(() => h('div', { role: 'status', 'aria-live': 'polite' },
    ['Ready', '已保存'].map((message, i) => h('div', { key: i }, h('span', {}, message))),
    h('input', { type: 'password', value: 'private' }),
    h('textarea', { value: 'draft' }),
    h('div', { 'aria-hidden': true }, 'hidden'), h('span', { hidden: true }, 'none'),
    h('button', { onClick() {} }, 'Dismiss')));
  assert.equal(notice.props.layout.ariaLabel, 'Ready 已保存');
  assert.equal(notice.props.layout.role, 'status');
  assert.deepEqual(notice.events, []);
  const muted = mount(() => h('div', { role: 'status', 'aria-live': 'off' }, 'Quiet'));
  assert.notEqual(muted.props.layout.role, 'status');
  const explicit = mount(() => h('span', { role: 'status', 'aria-label': 'Queue' }, 'Ready'));
  assert.equal(explicit.props.layout.ariaLabel, 'Queue');
});

test('decorative wrappers stay visible but cannot rename controls or re-enable nested status', () => {
  const button = mount(() => h('button', { onClick() {} },
    h('span', { 'aria-hidden': 'true' },
      h('span', { 'aria-hidden': false, role: 'status', 'aria-label': 'Decorative' }, '★')),
    'Save'));
  assert.equal(button.props.title, 'Save');
  assert(button.events.includes('click'));
  const json = JSON.stringify(button);
  assert(json.includes('★'));
  assert(!json.includes('Decorative'));
  assert(!json.includes('"status"'));
});

test('native heading levels keep one bounded name and no extra focus stops', () => {
  for (let level = 1; level <= 6; level++) {
    const heading = mount(() => h('h' + level, {},
      h('span', { 'aria-hidden': true }, '★'),
      h('span', {}, 'City'), 'Guide'));
    assert.equal(heading.props.layout.role, 'heading');
    assert.equal(heading.props.layout.headingLevel, level);
    assert.equal(heading.props.layout.ariaLabel, 'City Guide');
    assert.equal(heading.props.layout.tabIndex, undefined);
    assert.deepEqual(heading.events, []);
  }
  const root = mount(() => h('section', {},
    h('h1', { 'aria-label': 'Explicit' }, 'Implicit'),
    h('h2', { 'aria-hidden': true }, 'Ignored'),
    h('h3', { role: 'group' }, 'Override'),
    h('h4', { role: 'presentation' }, 'Decorative'),
    h('h5', {}, '🌍'.repeat(800)),
  ));
  const [explicit, hidden, group, presentation, long] = root.children.map(n => n.props.layout);
  assert.equal(explicit.ariaLabel, 'Explicit');
  for (const layout of [hidden, group, presentation]) {
    assert.equal(layout.ariaLabel, undefined);
    assert.equal(layout.headingLevel, undefined);
    assert.notEqual(layout.role, 'heading');
  }
  assert.equal(long.ariaLabel, '🌍'.repeat(512));
});

test('button text and descriptions supply names without replacing action titles', () => {
  const actions = mount(() => h('div', {},
    h('button', { title: 'Open file' }, h('span', {}, 'Local')),
    h('button', {}, h('span', {}, h('strong', {}, 'Open file'), h('small', {}, 'Choose a document'))),
    h('button', { title: 'Fallback' }, h('span', { 'aria-hidden': true }, 'ignored')),
    h('button', { 'aria-label': 'Explicit' }, 'Rendered'),
    h('button', { title: 'Hidden', 'aria-hidden': true }, 'Invisible'),
  )).children.map(n => n.props);
  assert.deepEqual(actions.map(n => n.layout.ariaLabel), [
    'Local', 'Open file Choose a document', undefined, 'Explicit', undefined,
  ]);
  assert.deepEqual(actions.map(n => n.title), [
    'Open file', 'Open file', 'Fallback', 'Explicit', 'Hidden',
  ]);
  assert.equal(actions[0].layout.tooltip, 'Open file');
});
