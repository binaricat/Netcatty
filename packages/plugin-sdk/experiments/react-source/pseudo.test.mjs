import { gcTest } from './gc-test.mjs';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { generatedText } from './styles-content.mjs';
import { generatedContent } from './pseudo.mjs';
import { jsx, registerHostReactView, PluginSplitPane, bindEnvironment } from './runtime.mjs';

function mount(t, css, render, theme = 'dark') {
  const ops = [];
  let receive,
    sequence = 0;
  const views = {
    onDidReceiveMessage(_, listener) {
      receive = listener;
      return {
        dispose() {
          receive = null;
        },
      };
    },
    postMessage(_, msg) {
      ops.push(...msg.ops);
    },
  };
  bindEnvironment(views, { theme });
  const instanceId = 'root';
  const handle = registerHostReactView(views, 'example', render, compileRules(css, 'screen.css'));
  t.after(() => handle.dispose());
  receive({ kind: 'host-ui.open', instanceId });
  return {
    root: ops[0].node,
    event(node, type, extra = {}) {
      ops.length = 0;
      receive({
        kind: 'host-ui.event',
        instanceId,
        event: { nodeId: node.id, eventId: ++sequence, type, ...extra },
      });
      return ops;
    },
  };
}

test('only literal CSS content can produce text; unsupported cases are diagnosed', () => {
  assert.equal(generatedText(String.raw`"\2605  \41\22"`), '★ A"');
  assert.equal(generatedText("''"), '');
  assert.equal(generatedText('"a" "b"'), undefined);
  assert.equal(generatedText('url(./x.png)'), undefined);
  const diagnostics = [];
  compileRules(
    `
    .a::before {content:attr(title)}
    .b::before {content:url(external)}
    .c::after {content:counter(index)}
    img::before {content:"no"}
    .e::before {content:none}
    .f::after {content:normal}
  `,
    'unsupported.css',
    diagnostics,
  );
  assert.deepEqual(diagnostics.map((d) => d.feature).sort(), ['::before', 'content', 'content', 'content']);
});

test('global resets do not allocate extra boxes; normal, none and hidden skip generation', () => {
  const match = indexRules(
    compileRules(
      `
    *::before,*::after {box-sizing:border-box;}
    .a::before,.a::after {content:"";}
    .a::before {content:none;}
    .a::after {display:none;}
    .b::after {content:normal;}
    .c::after {content:attr(title);}
  `,
      'screen.css',
    ),
  );
  for (const name of ['', 'a', 'b', 'c']) {
    const style = match('div', name, { title: 'data' });
    assert.equal(generatedContent(match, style, {}), null);
  }
  assert.equal(match.generated(match('div'), 'before'), undefined);
});

test('generated text wraps real siblings in source order and inherits origin styles', (t) => {
  const { root } = mount(
    t,
    `
    .label { --hint:"end"; color:#ff8800; font-size:15px; }
    .label::before { content:"start"; }
    .label::after { content:var(--hint); }
    .label > span:only-child { color:#113344; }
  `,
    () => jsx('div', { className: 'label', children: jsx('span', { children: 'middle' }) }),
  );
  assert.deepEqual(
    root.children.map((c) => c.children[0].text),
    ['start', 'middle', 'end'],
  );
  assert.deepEqual(
    root.children.map((c) => c.props.colorRgba),
    [0xff8800ff, 0x113344ff, 0xff8800ff],
  );
  assert.equal(root.children[0].props.fontSize, 15);
  assert.deepEqual(root.children[0].events, []);
  assert.deepEqual(root.children[2].events, []);
});

test('an interaction targeting only a pseudo-element attaches to its origin and reverses', (t) => {
  const { root, event } = mount(
    t,
    `
    .profile::before {content:"";background:#abc;width:5px;height:5px;}
    .profile:hover::before {background:#432;}
  `,
    () => jsx('span', { className: 'profile', children: 'Name' }),
  );
  assert.ok(root.events.includes('mouseenter'));
  const dot = root.children[0];
  assert.equal(dot.props.layout.backgroundRgba, 0xaabbccff);
  assert.equal(
    event(root, 'mouseenter').find((op) => op.nodeId === dot.id).props.layout.backgroundRgba,
    0x443322ff,
  );
  assert.equal(
    event(root, 'mouseleave').find((op) => op.nodeId === dot.id).props.layout.backgroundRgba,
    0xaabbccff,
  );
});

test('empty symmetric overlays have a single bounded hit area; painted content stays visible', () => {
  const match = indexRules(
    compileRules(
      `
    .a::after { content:"";position:absolute;inset:-20px -3px; }
    .b::after { background:#f00; }
    .c::after { inset:0 0 0 -4px; }
  `,
      'screen.css',
    ),
  );
  const area = {};
  assert.equal(generatedContent(match, match('div', 'a'), area), null);
  assert.deepEqual(area, { hitSlopX: 3, hitSlopY: 16 });
  for (const name of ['a b', 'a c']) {
    const layout = {};
    assert.ok(generatedContent(match, match('div', name), layout)?.after);
    assert.deepEqual(layout, {});
  }
});

function sheet(t, name, commit) {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + name + '-plugin');
  const snapshot = spawnSync('git', ['-C', repo, 'show', commit + ':src/style.css'], { encoding: 'utf8' });
  if (snapshot.status !== 0) {
    t.skip('Pinned V1 stylesheet unavailable');
    return;
  }
  return snapshot.stdout;
}

test('V1 toast status dot reflects the original palette and sizes in both themes', (t) => {
  const css = sheet(t, 'database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad');
  if (!css) return;
  for (const theme of ['dark', 'light']) {
    const states = ['success', 'warning', 'error', 'info'];
    const { root } = mount(
      t,
      css,
      () =>
        jsx('div', {
          className: 'ndb-workbench',
          children: states.map((status) =>
            jsx('div', { className: 'ndb-toast ndb-toast-' + status, children: status }, status),
          ),
        }),
      theme,
    );
    const colors = root.children.map((toast) => {
      assert.equal(toast.children.length, 2);
      const dot = toast.children[0];
      assert.equal(dot.kind, 'Stack');
      assert.deepEqual(dot.events, []);
      const { width, height, radiusPx, flexShrink, backgroundRgba } = dot.props.layout;
      assert.deepEqual([width, height, radiusPx, flexShrink], [6, 6, 999, 0]);
      return backgroundRgba;
    });
    assert.deepEqual(colors, [
      0x10b981ff,
      0xf59e0bff,
      0xd92626ff,
      theme === 'dark' ? 0x38bdffff : 0x0088ffff,
    ]);
  }
});

test('V1 split handle keeps one drag target while extending three pixels on each side', (t) => {
  const css = sheet(t, 'monitor', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b');
  if (!css) return;
  const sizes = [];
  const { root, event } = mount(t, css, () =>
    jsx('div', {
      className: 'nm-root',
      children: jsx(PluginSplitPane, {
        className: 'nm-split',
        initialSize: 200,
        onResizeEnd: (e) => sizes.push(e),
        children: [jsx('div', { children: 'Left' }, 'left'), jsx('div', { children: 'Right' }, 'right')],
      }),
    }),
  );
  const handle = root.children[0].children[1];
  assert.equal(handle.props.layout.width, 1);
  assert.equal(handle.props.layout.hitSlopX, 3);
  assert.equal(handle.props.layout.hitSlopY, undefined);
  assert.equal(handle.children.length, 1);
  const send = (type, x) => event(handle, type, { pointerId: 8, button: 0, x, y: 10, parentWidth: 600 });
  send('pointerdown', 100);
  send('pointermove', 130);
  send('pointerup', 130);
  assert.deepEqual(sizes, [{ size: 230, collapsed: false }]);
});

test('a planner title changes native hint color on focus without adding a text node', (t) => {
  const { root, event } = mount(t, `
    input { color: #111; }
    input::placeholder { color: hsl(210 100% 40% / .7); }
    input:focus::placeholder { color: #f00; }
  `, () => jsx('input', { placeholder: 'Event title', onChange() {} }));
  assert.equal(root.kind, 'Input');
  assert.equal(root.props.placeholderRgba, 0x0066ccb3);
  assert.equal(root.children?.length ?? 0, 0);
  for (let i = 0; i < 100; i++) {
    for (const [type, color] of [['focusin', 0xff0000ff], ['focusout', 0x0066ccb3]]) {
      const updates = event(root, type).filter((op) => op.nodeId === root.id);
      assert.equal(updates.length, 1);
      assert.equal(updates[0].props.placeholderRgba, color);
    }
  }
});

test('a diary entry inherits its own theme for hints and leaves unrelated controls alone', (t) => {
  const css = `
    article { --hint: #4566aacc }
    article.dark { --hint: #afbcda }
    textarea::placeholder { color: var(--hint) }
    input::placeholder { --hint: red }
  `;
  for (const [className, ink] of [['', 0x4566aacc], ['dark', 0xafbcdaff]]) {
    const { root } = mount(t, css, () => jsx('article', {
      className, children: [
        jsx('textarea', { placeholder: 'Diary entry', value: 'Unchanged' }, 'entry'),
        jsx('input', { placeholder: 'Date' }, 'date'),
        jsx('textarea', {}, 'notes'),
      ],
    }));
    const [entry, date, notes] = root.children;
    assert.equal(entry.props.value, 'Unchanged');
    assert.equal(entry.props.placeholderRgba, ink);
    assert.equal(date.props.placeholderRgba, undefined);
    assert.equal(notes.props.placeholderRgba, undefined);
  }
});

test('unsupported placeholder styling stays visible in diagnostics', () => {
  const diagnostics = [];
  compileRules(`
    ::placeholder { color: transparent; }
    input::placeholder { font-style: italic; }
    select::placeholder { color: #fff; }
  `, 'example.css', diagnostics);
  assert.deepEqual(diagnostics.filter((d) => d.feature === '::placeholder').map((d) => d.line), [3, 4]);
});

test('V1 Database hints follow the theme, while Monitor keeps the native fallback', (t) => {
  const db = sheet(t, 'database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad');
  const monitor = sheet(t, 'monitor', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b');
  if (!db || !monitor) return;
  for (const [css, theme, color] of [
    [db, 'dark', 0xabb0bab3], [db, 'light', 0x676f7eb3], [monitor, 'dark', undefined],
  ]) {
    for (const tag of ['input', 'textarea']) {
      const { root } = mount(t, css, () => jsx(tag, { placeholder: 'Search' }), theme);
      const field = root.kind === 'Stack' ? root.children[0] : root;
      assert.equal(field.kind, tag === 'input' ? 'Input' : 'Textarea');
      assert.equal(field.props.placeholderRgba, color);
    }
  }
});

test('a button outline leaves a real gap without covering the control or adding listeners', (t) => {
  const { root } = mount(t, `
    button { width:20px; height:20px; border-radius:50%; border:2px solid transparent;
             outline:2px solid #36c; outline-offset:2px; }
  `, () => jsx('button', { children: 'Color', onClick() {} }));
  assert.equal(root.kind, 'Button');
  assert.equal(root.props.layout.shadow, undefined);
  assert.equal(root.children.length, 2);
  const stroke = root.children[0];
  assert.deepEqual(stroke.events, []);
  const layout = stroke.props.layout;
  assert.equal(layout.absolute, true);
  assert.equal(layout.borderRgba, 0x3366ccff);
  assert.equal(layout.borderWidthPx, 2);
  assert.equal(layout.left, -6);
  assert.equal(layout.radiusPx, 14);
});

test('only vertical borders count towards the field intrinsic height', (t) => {
  const { root } = mount(t, `
    input { min-height: 10px; line-height: 18px; padding: 3px }
    .all { border: 3px solid #345 }
    .bottom { border-bottom: 2px solid #345 }
    .right { border-right: 2px solid #345 }
  `, () => jsx('div', {
    children: ['all', 'bottom', 'right'].map((className) => jsx('input', { className }, className)),
  }));
  assert.deepEqual(root.children.map((node) => node.props.layout.height), [30, 26, 24]);
});

test('JSX option expressions keep authored whitespace without adding spaces before units', (t) => {
  const { root } = mount(t, '', () => jsx('select', {
    children: [
      jsx('option', { children: [5, 's'] }, 'seconds'),
      jsx('option', { children: [30, ' minutes'] }, 'minutes'),
    ],
  }));
  assert.deepEqual(root.props.options.map(({ label }) => label), ['5s', '30 minutes']);
});

test('dialogs restore focus, but only modal overlays limit Tab traversal', (t) => {
  const { root } = mount(t, `
    .overlay { position:absolute; inset:0; background:rgba(0,0,0,.42); display:flex;
      align-items:center; justify-content:center; z-index:40 }
    .decoration { pointer-events:none }
    .partial { bottom:20px }
  `, () => jsx('main', {
    children: [
      jsx('aside', { role: 'dialog' }, 'drawer'),
      jsx('div', { role: 'dialog', 'aria-modal': 'true' }, 'palette'),
      jsx('div', { role: 'alertdialog' }, 'alert'),
      jsx('div', { inert: true, role: 'dialog', 'aria-modal': true }, 'inactive'),
      jsx('div', { className: 'overlay' }, 'overlay'),
      jsx('div', { className: 'overlay decoration' }, 'decoration'),
      jsx('div', { className: 'overlay partial' }, 'partial'),
      jsx('div', { className: 'overlay', role: 'dialog', 'aria-modal': false }, 'nonmodal'),
    ],
  }));
  assert.deepEqual(root.children.map(({props: {layout}}) => [!!layout?.dialog, !!layout?.modal]), [
    [true, false], [true, true], [true, true], [false, false],
    [true, true], [false, false], [false, false], [true, false],
  ]);
});

test('preformatted output keeps its own scroll region, spacing and author wrapping', (t) => {
  const value = '  item    count\n  示例    30';
  const { root } = mount(t, `
    pre {max-height:100px; padding:8px; overflow:auto}
    .log { white-space:pre-wrap; overflow-y:auto; overflow-x:hidden }
  `, () => jsx('div', { children: [
    jsx('pre', { children: value }, 'sql'),
    jsx('pre', { className: 'log', children: value }, 'log'),
  ] }));
  for (const [index, block] of root.children.entries()) {
    assert.equal(block.kind, 'ScrollArea');
    assert.equal(block.props.axis, index ? 'y' : 'both');
    assert.equal(block.props.layout.maxHeight, 100);
    const [content] = block.children;
    assert.equal(content.props.layout.pl, 8);
    const [text] = content.children;
    assert.equal(text.props.variant, 'mono');
    assert.equal(!!text.props.noWrap, !index);
    assert.equal(text.children[0].text, value);
  }
});

test('unordered lists keep their marker outside content and honor hidden markers in a scroll area', (t) => {
  const { root } = mount(t, `
    ul { padding-left:16px; font-size:11px }
    .log {list-style:none; overflow-y:auto; max-height:150px; display:flex; flex-direction:column}
  `, () => jsx('main', { children: [
    jsx('ul', { children: jsx('li', { children: 'One' }) }, 'items'),
    jsx('ul', { className: 'log', children: jsx('li', { children: ['[', 'daily', '] ', 'backup'] }) }, 'log'),
  ] }));
  const [list, log] = root.children;
  const [marker, content] = list.children[0].children;
  assert.equal(marker.children[0].text, '•');
  assert.equal(marker.props.layout.left, -11);
  assert.equal(marker.props.layout.absolute, true);
  assert.deepEqual(marker.events, []);
  assert.equal(content.children[0].text, 'One');
  assert.equal(log.kind, 'ScrollArea');
  assert(!JSON.stringify(log).includes('•'));
  assert(JSON.stringify(log).includes('[daily] backup'));
});

test('controlled multiline preview respects read-only and preserves verbatim values', async (t) => {
  const { PluginCodeEditor } = await import('./runtime.mjs');
  const changes = [];
  const props = {
    height: 190, value: 'a\n  🌱', placeholder: 'notes', onChange: (value) => changes.push(value),
  };
  const { root, event } = mount(t, '', () => jsx('main', { children: [
    jsx(PluginCodeEditor, props, 'edit'),
    jsx(PluginCodeEditor, { ...props, readOnly: true }, 'preview'),
  ] }));
  const [edit, preview] = root.children;
  const [field] = edit.children;
  assert.equal(edit.props.layout.height, 190);
  assert.equal(field.kind, 'Textarea');
  assert.equal(field.props.layout.monospace, true);
  assert.equal(field.props.value, props.value);
  assert.equal(field.props.placeholder, props.placeholder);
  assert.equal(preview.children[0].props.readOnly, true);
  assert(!preview.children[0].events.includes('change'));
  event(field, 'input', { value: '🌱\n\n  中文 ' });
  assert.deepEqual(changes, [{ value: '🌱\n\n  中文 ' }]);
});

test('control face metrics apply to Latin and mixed labels, not pure fallback runs', (t) => {
  const { root } = mount(t, '', () => jsx('div', {
    children: ['Save', '新增', '导出 CSV', '主机 1', '表示', '취소'].map((label) =>
      jsx('button', { children: label }, label)),
  }));
  assert.deepEqual(root.children.map(b => !!b.children[0].children[0].props.controlFont),
    [true, false, true, true, false, false]);
});

test('mixed math operators keep the control face without changing localized punctuation', (t) => {
  const labels = ['+ 新增', '数量 >', '값 =', '例～', '「确认？」', '更多...', 'かな。', '검색…'];
  const { root } = mount(t, '', () => jsx('div', {
    children: labels.map(label => jsx('button', { children: label }, label)),
  }));
  assert.deepEqual(root.children.map(b => !!b.children[0].children[0].props.controlFont),
    [true, true, true, false, false, false, false, false]);
});

test('single-line hints and values use the same script fallback as labels', (t) => {
  const { root } = mount(t, '', () => jsx('div', {
    children: [
      jsx('input', { type: 'search', placeholder: '查找项目...' }, 'hint'),
      jsx('input', { type: 'search', placeholder: '查找项目...', value: 'abc' }, 'typed'),
      jsx('input', { placeholder: 'Name', value: '名称' }, 'name'),
      jsx('input', { type: 'password', value: '秘密' }, 'secret'),
      jsx('input', { type: 'text', value: '名称 1' }, 'mixed'),
    ],
  }));
  assert.deepEqual(root.children.map(b => !!b.props.controlFont), [false, true, false, true, true]);
});

test('V1 horizontal toolbar hides the gutter but keeps its scroll events and neighboring panels', (t) => {
  const css = sheet(t, 'database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad');
  if (!css) return;
  const offsets = [];
  const { root, event } = mount(t, css, () =>
    jsx('main', {
      className: 'ndb-workbench',
      children: [
        jsx('div', {
          className: 'ndb-toolbar ndb-toolbar-single',
          children: jsx('button', { children: 'Format' }),
          onScroll(e) { offsets.push(e.currentTarget.scrollLeft); },
        }, 'toolbar'),
        jsx('div', { style: { overflowY: 'auto' }, children: 'Rows' }, 'panel'),
      ],
    }),
  );
  const [toolbar, panel] = root.children;
  assert.equal(toolbar.kind, 'ScrollArea');
  assert.equal(toolbar.props.axis, 'x');
  assert.equal(toolbar.props.scrollbarWidth, undefined);
  assert.equal(toolbar.props.scrollbarThumbRgba, undefined);
  assert.equal(toolbar.children[0].children[0].kind, 'Button');
  assert.equal(panel.props.scrollbarWidth, 6);
  assert.equal(panel.props.scrollbarTrackRgba, 0);
  assert.equal(panel.props.scrollbarThumbRgba, 0);
  assert.equal(panel.props.scrollbarThumbHoverRgba, 0xabb0ba75);
  assert.equal(panel.props.scrollbarThumbMinLength, 28);
  assert.equal(panel.props.scrollbarThumbInset, 1);
  assert.equal(panel.props.scrollbarThumbRadius, 24);
  assert.ok(!toolbar.events.includes('mouseenter'));
  assert.ok(!panel.events.includes('mouseenter'));
  const { root: light } = mount(t, css, () =>
    jsx('section', { style: { overflowX: 'auto' }, children: 'Files' }), 'light');
  assert.equal(light.props.scrollbarThumbRgba, 0);
  assert.equal(light.props.scrollbarThumbHoverRgba, 0x676f7e75);
  assert.equal(light.props.scrollbarThumbMinLength, undefined);
  event(toolbar, 'scroll', { scrollLeft: 78, scrollTop: 0 });
  event(toolbar, 'scroll', { scrollLeft: 0, scrollTop: 0 });
  assert.deepEqual(offsets, [78, 0]);
  const diagnostics = [];
  compileRules(css, 'screen.css', diagnostics);
  const features = new Set(diagnostics.map(({ feature }) => feature));
  assert.ok(!features.has('::-webkit-scrollbar'));
  assert.ok(!features.has('::-webkit-scrollbar-track'));
  assert.ok(!features.has('::-webkit-scrollbar-thumb'));
  assert.ok(!features.has('background-clip'));
  assert.ok(!features.has('::-webkit-scrollbar-corner'));
  assert.ok(!features.has('::-webkit-scrollbar-thumb shared axis minimum'));
  assert.ok(!features.has('::placeholder'));
});

test('a music timeline styles the track and two thumb states without global hover handlers', (t) => {
  const css = `
    main { --tint:#112233cc; --highlight:#fe0133 }
    section { overflow-x: auto }
    *::-webkit-scrollbar-track { background: #1234 }
    *::-webkit-scrollbar-thumb { background: transparent; min-width:40px; border-radius:6px }
    *:hover::-webkit-scrollbar-thumb { background-color:var(--tint) }
    *::-webkit-scrollbar-thumb:hover { background-color:var(--highlight) }
  `;
  const { root } = mount(t, css, () => jsx('main', {
    children: [
      jsx('section', { children: 'Playlist' }, 'music'),
      ...Array.from({length: 50}, (_, n) => jsx('span', {children:'Release ' + n}, n)),
    ],
  }));
  assert.equal(indexRules(compileRules(css, 'music.css')).interactive, false);
  assert.ok(root.children.every((child) => !child.events.length));
  const { props } = root.children[0];
  assert.equal(props.scrollbarTrackRgba, 0x11223344);
  assert.equal(props.scrollbarThumbRgba, 0);
  assert.equal(props.scrollbarThumbHoverRgba, 0xfe0133ff);
  assert.equal(props.scrollbarThumbMinLength, 40);
  assert.equal(props.scrollbarThumbInset, 0);
  assert.equal(props.scrollbarThumbRadius, 6);
});

test('a scrollbar-only hover rule supplies the direct color without subscribing the content', (t) => {
  const { root } = mount(t, `
    section { overflow: auto }
    *::-webkit-scrollbar-thumb { background: transparent }
    *:hover::-webkit-scrollbar-thumb { background: red }
  `, () => jsx('section', { children: 'Playlist' }));
  assert.deepEqual(root.events, []);
  assert.equal(root.props.scrollbarThumbRgba, 0);
  assert.equal(root.props.scrollbarThumbHoverRgba, 0xff0000ff);
});

test('repainting the scroller on hover also restyles its track and handle', (t) => {
  const { root, event } = mount(t, paneCss + 'section:hover { background: #00f }',
    () => jsx('section', { children: 'Playlist' }));
  const change = type => event(root, type).find(op => op.nodeId === root.id).props;
  const entered = change('mouseenter');
  assert.equal(entered.scrollbarTrackRgba, 0x123456ff);
  assert.equal(entered.scrollbarThumbRgba, 0x789abcff);
  assert.equal(entered.scrollbarThumbHoverRgba, 0xddeeffff);
  const left = change('mouseleave');
  assert.equal(left.scrollbarTrackRgba, 0);
  assert.equal(left.scrollbarThumbRgba, 0);
});

test('a reading pane keeps ordinary important styles on hover and resolves both minima', (t) => {
  const {root} = mount(t, `
    article { overflow: auto }
    article::-webkit-scrollbar-thumb {
      --gap: 1.5px;
      background-color: #654321 !important; min-width:60px; min-height:21px;
      border:var(--gap) solid transparent; background-clip:padding-box;
    }
    article::-webkit-scrollbar-thumb:hover { background:#fff }
  `, () => jsx('article', {children:'Page 1'}));
  assert.equal(root.props.scrollbarThumbRgba, 0x654321ff);
  assert.equal(root.props.scrollbarThumbHoverRgba, 0x654321ff);
  assert.equal(root.props.scrollbarThumbMinLength, undefined);
  assert.equal(root.props.scrollbarThumbMinHeight, 21);
  assert.equal(root.props.scrollbarThumbMinWidth, 60);
  assert.equal(root.props.scrollbarThumbInset, 1.5);
  assert.equal(root.props.scrollbarThumbRadius, 0);
  assert.equal(root.props.scrollbarTrackRgba, undefined);
});

test('two-axis scrollers isolate the corner and apply one-sided minimums only on the matching axis', (t) => {
  const css = `
    section { overflow:auto; --ink:#abcdef80 }
    section::-webkit-scrollbar-track { background: #123 }
    section::-webkit-scrollbar-corner { background: var(--ink) }
    section::-webkit-scrollbar-thumb { min-height:28px }
    section.reverse::-webkit-scrollbar-corner { background: transparent }
    section.reverse::-webkit-scrollbar-thumb { min-height:0; min-width: 70px }
  `;
  const diagnostics = [];
  compileRules(css, 'map.css', diagnostics);
  assert.deepEqual(diagnostics, []);
  const { root } = mount(t, css, () => jsx('main', { children: [
    jsx('section', { children:'Map' }, 'map'),
    jsx('section', { className:'reverse', children:'Timeline' }, 'time'),
  ] }));
  const [map, time] = root.children.map(n => n.props);
  assert.equal(map.scrollbarTrackRgba, 0x112233ff);
  assert.equal(map.scrollbarCornerRgba, 0xabcdef80);
  assert.equal(map.scrollbarThumbMinHeight, 28);
  assert.equal(map.scrollbarThumbMinWidth, undefined);
  assert.equal(map.scrollbarThumbMinLength, undefined);
  assert.equal(time.scrollbarCornerRgba, 0);
  assert.equal(time.scrollbarThumbMinHeight, 0);
  assert.equal(time.scrollbarThumbMinWidth, 70);
});

test('a corner can be styled without tracks or thumbs', (t) => {
  const { root } = mount(t, 'div { overflow:auto } div::-webkit-scrollbar-corner {background:#abc}',
    () => jsx('div', { children:'Canvas' }));
  assert.equal(root.props.scrollbarCornerRgba, 0xaabbccff);
  assert.equal(root.props.scrollbarTrackRgba, undefined);
  assert.deepEqual(root.events, []);
});

test('unsupported scrollbar decorations remain diagnostic and cannot leak oversized values', (t) => {
  const css = `
    div { overflow-y: auto }
    div::-webkit-scrollbar-thumb {
      border:30px solid transparent; min-height:513px; background-clip:content-box;
      border-radius:999999px; box-shadow:0 0 1px #ccc;
    }
    div::-webkit-scrollbar-track { border-radius:10px }
    div::-webkit-scrollbar-thumb:hover { min-height:400px }
    div::-webkit-scrollbar-corner { border-radius:4px }
    div::-webkit-scrollbar-thumb:active { background: #fff }
    span { background-clip:content-box }
  `;
  const diagnostics = [];
  compileRules(css, 'bad.css', diagnostics);
  const features = new Set(diagnostics.map((d) => d.feature));
  for (const name of ['::-webkit-scrollbar-track', '::-webkit-scrollbar-thumb',
    '::-webkit-scrollbar-corner', 'div::-webkit-scrollbar-thumb:active', 'background-clip'])
    assert.ok(features.has(name), name);
  const {root} = mount(t, css, () => jsx('div', { children:'Page' }));
  for (const prop of ['scrollbarThumbMinLength', 'scrollbarThumbInset', 'scrollbarThumbRadius',
    'scrollbarThumbRgba', 'scrollbarThumbHoverRgba']) assert.equal(root.props[prop], undefined);
});

test('photo strip uses horizontal height, not vertical width, even when a class hides it', (t) => {
  const { root } = mount(t, `
    .album { --size: 7.5px }
    .album section { overflow-x: auto; }
    .album section::-webkit-scrollbar { width: 16px; height: var(--size) }
    .album section:last-child::-webkit-scrollbar { height: 0px }
  `, () => jsx('main', {
    className: 'album',
    children: ['cameras', 'portraits'].map((name) => jsx('section', { children: name }, name)),
  }));
  const [first, second] = root.children;
  assert.equal(first.props.scrollbarWidth, 7.5);
  assert.equal(second.props.scrollbarWidth, undefined);
  assert.equal(second.props.axis, 'x');
});

test('a vertical reading pane keeps scrolling when the thumb is hidden and restores it on hover', (t) => {
  const offsets = [];
  const { root, event } = mount(t, `
    article { overflow-y: scroll; max-height: 100px }
    article::-webkit-scrollbar { width: 0; height: 22px }
    article:hover::-webkit-scrollbar { width: 8px }
  `, () => jsx('article', {
    children: 'Read the next chapter',
    onScroll(e) { offsets.push(e.target.scrollTop); },
  }));
  assert.equal(root.props.axis, 'y');
  assert.equal(root.props.scrollbarWidth, undefined);
  event(root, 'scroll', { scrollTop: 120, scrollLeft: 0 });
  const change = (type) => event(root, type).find((op) => op.nodeId === root.id).props;
  assert.equal(change('mouseenter').scrollbarWidth, 8);
  assert.equal(change('mouseleave').scrollbarWidth, undefined);
  event(root, 'scroll', { scrollTop: 350, scrollLeft: 0 });
  assert.deepEqual(offsets, [120, 350]);
});

test('two-axis and unsupported scrollbar dimensions stay within host bounds and remain diagnostic', (t) => {
  const css = `
    section { overflow: auto }
    .map::-webkit-scrollbar { width: 12px; height: 0 }
    .small::-webkit-scrollbar { width: 1px; height: 1px }
    .huge::-webkit-scrollbar { width: 20000px; height: 20000px }
    .hidden::-webkit-scrollbar { width: 0; height: 0 }
  `;
  const { root } = mount(t, css, () => jsx('main', {
    children: ['map', 'small', 'huge', 'hidden'].map((className) =>
      jsx('section', { className, children: 'Content' }, className)),
  }));
  assert.ok(root.children.every((area) => area.props.axis === 'both'));
  assert.deepEqual(root.children.map((area) => area.props.scrollbarWidth), [12, 6, 6, undefined]);
  const diagnostics = [];
  compileRules(css, 'screen.css', diagnostics);
  assert.equal(diagnostics.filter(({ feature }) => feature === '::-webkit-scrollbar').length, 3);
});

test('empty conditional headings take no space and a trailing count aligns independently', (t) => {
  const { root } = mount(t, '.count { margin-left: auto }', () =>
    jsx('section', { children: [
      '', jsx('button', { children: ['Albums', ' ', 0, jsx('span', { className: 'count', children: 4 })] }),
    ] }));
  assert.equal(root.children.length, 1);
  const [title, count] = root.children[0].children[0].children;
  assert.equal(title.children[0].text, 'Albums 0');
  assert.equal(count.props.layout.ml, 'auto');
});

test('agenda preserves Tab order across overlapping component boundaries and hover changes only paint', (t) => {
  const event = () => {};
  const Tile = ({ text }) => jsx('button', { className: 'tile', onClick: event, children: text });
  const { root, event: fire } = mount(t, `
    .tile { position:absolute; z-index:3 }
    .tile:hover { z-index:11 }
    .pin { position:absolute; z-index:7 }
  `, () => jsx('section', { children: [
    jsx('button', { className: 'pin', children: 'Pin' }, 'pin'),
    jsx(Tile, { text: 'Move' }, 'move'),
    jsx('button', { children: 'More' }, 'more'),
  ] }));
  const [, tile] = root.children;
  assert.deepEqual(root.children.map(n => n.props.title), ['Pin', 'Move', 'More']);
  assert.deepEqual(root.children.map(n => n.props.layout.layer), [7, 3, undefined]);
  const changes = fire(tile, 'mouseenter');
  assert.equal(changes.length, 1);
  assert.equal(changes[0].nodeId, tile.id);
  assert.equal(changes[0].props.layout.layer, 11);
});

test('reading pane decoration passes clicks through but retains a clickable descendant and keyboard focus', (t) => {
  const clicks = [];
  const click = (e) => clicks.push(e.currentTarget.id);
  const { root, event: fire } = mount(t, `
    aside { position:absolute; z-index:10; pointer-events:none; cursor:pointer }
    aside:hover { color:red }
    span { position:absolute; z-index:1 }
    .link { pointer-events:auto }
    .background { position:absolute; z-index:-4 }
  `, () => jsx('article', { children: [
    jsx('aside', { id:'note', onClick:click, children: [
      jsx('span', { tabIndex:0, onFocus:()=>{}, onPointerDown:()=>{}, onMouseEnter:()=>{}, children:'Caption' }, 'caption'),
      jsx('span', { className:'link', id:'jump', onClick:click, children:'Jump' }, 'jump'),
    ] }, 'note'),
    jsx('button', { id:'read', onClick:click, children:'Read' }, 'read'),
    jsx('div', { className:'background' }, 'paper'),
  ] }));
  const [note, read, paper] = root.children;
  assert.equal(paper.props.layout.layer, -4);
  assert.equal(read.props.title, 'Read');
  const [caption, jump] = note.children;
  assert.equal(note.props.layout.occlude, undefined);
  assert.equal(caption.props.layout.occlude, undefined);
  assert.equal(caption.props.layout.cursor, undefined);
  assert.equal(caption.props.layout.tabIndex, 0);
  assert.deepEqual(caption.events, ['focusin']);
  assert.deepEqual(note.events, []);
  assert.equal(jump.props.layout.occlude, true);
  fire(jump, 'click');
  assert.deepEqual(clicks, ['jump', 'note']);
});

test('unwrapped actions keep their label beside a full-width field without fixing other actions', (t) => {
  const { root } = mount(t, `
    section {display:flex}
    input {width:100%; min-width:0}
    button {white-space:nowrap}
    .compact {min-width:0}
    .short {overflow:hidden; text-overflow:ellipsis}
    .column {flex-direction:column}
  `, () => jsx('main', { children: ['row','column'].map((name) => jsx('section', {
    className:name,
    children:[
      jsx('input', {type:'text'}, 'field'),
      jsx('button', {children:'Find'}, 'find'),
      jsx('button', {className:'compact', children:'Next'}, 'next'),
      jsx('button', {className:'short', children:'Show results'}, 'show'),
    ],
  }, name)) }));
  const [row, column] = root.children;
  assert.deepEqual(row.children.map(n => n.props.layout.flexShrink), [undefined,0,undefined,undefined]);
  assert.equal(column.children[1].props.layout.flexShrink, undefined);
});

test('a packing list can show an entire dropped row with nested emphasis', (t) => {
  const { root } = mount(t, `
    .expired {text-decoration:line-through}
    .reset {font-style:normal}
    .count {font-variant-numeric:tabular-nums}
  `, () => jsx('section', { children: [
    jsx('div', { className:'expired', children:[
      jsx('span', {children:'Hat'}, 'name'),
      jsx('em', {children:[jsx('span', {children:'Wool'}, 'fabric'),jsx('span', {className:'reset',children:'cotton'}, 'new')]}, 'label'),
    ] }, 'expired'),
    jsx('span', {className:'count', children:'11.00'}, 'total'),
  ] }));
  const [old, total] = root.children;
  assert.equal(old.children[0].props.strikethrough, true);
  const [fabric, replacement] = old.children[1].children;
  assert.equal(fabric.props.italic, true);
  assert.equal(replacement.props.italic, undefined);
  assert.equal(replacement.props.strikethrough, true);
  assert.equal(total.props.tabularNumbers, true);
});

test('a gallery full-row caption can come from a component and change style at runtime', (t) => {
  const Caption = () => jsx('aside', { children: jsx('s', { children:'Sold' }) });
  const { root, event } = mount(t, `
    main {display:grid; grid-template-columns:repeat(2,minmax(0,1fr))}
    aside {grid-column:1 / -1; font-style:italic}
    aside:hover {grid-column:auto}
  `, () => jsx('main', { children:[jsx('div',{children:'Photo'},'p'),jsx(Caption,{},'c')] }));
  const caption = root.children[1];
  assert.equal(caption.props.layout.spanAllColumns, true);
  assert.equal(caption.children[0].props.strikethrough, true);
  assert.equal(caption.children[0].props.italic, true);
  const move = event(caption, 'mouseenter').find(op => op.nodeId === caption.id);
  assert.equal(move.props.layout.spanAllColumns, undefined);
});

test('a timetable keeps a wide break across auto-fit columns, apart from regular numeric slots', (t) => {
  const { root } = mount(t, `
    main {display:grid; grid-template-columns:repeat(auto-fit,minmax(180px,1fr));font-variant-numeric:tabular-nums}
    .break {grid-column:1/-1}
    .break s {text-decoration:none;font-variant-numeric:normal}
  `, () => jsx('main', {children:[
    jsx('span',{children:'10:00'},'start'),
    jsx('div',{className:'break',children:jsx('s',{children:'Lunch'})},'lunch'),
    jsx('span',{children:'13:00'},'end'),
  ]}));
  assert.equal(root.children[0].props.tabularNumbers, true);
  const rest = root.children[1];
  assert.equal(rest.props.layout.spanAllColumns, true);
  assert.equal(rest.children[0].props.strikethrough, undefined);
  assert.equal(rest.children[0].props.tabularNumbers, undefined);
});

test('block buttons center their text unless the author chose another alignment', (t) => {
  const { root } = mount(t, `
    section {text-align:right}
    button {display:block}
    .start {text-align:left}
    .end {text-align:inherit}
    .custom {display:flex; justify-content:space-between}
  `, () => jsx('section', { children:['plain','start','end','custom'].map(className =>
    jsx('button', { className, children:'Next' }, className)) }));
  assert.deepEqual(root.children.map(child => child.children[0].props.justify),
    ['center', 'start', 'end', 'between']);
});

test('keyboard outlines on transparent controls paint only their perimeter', (t) => {
  const { root } = mount(t, `
    button { background:transparent; outline:2px solid #36c; outline-offset:-1px }
    .bordered { border:1px solid transparent }
    .outside { outline-offset:0 }
  `, () => jsx('div', {
    children: ['bordered', 'plain', 'outside'].map((className) =>
      jsx('button', { className, children: 'Next', onClick() {} }, className)),
  }));
  for (const [index, button] of root.children.entries()) {
    assert.equal(button.props.layout.shadow, undefined);
    const stroke = button.children[0];
    assert.deepEqual(stroke.events, []);
    assert.equal(stroke.props.layout.absolute, true);
    assert.equal(stroke.props.layout.borderRgba, 0x3366ccff);
    assert.equal(stroke.props.layout.left, [-2, -1, -2][index]);
    assert.equal(stroke.props.layout.borderWidthPx, index ? 2 : 1);
  }
});

const paneCss = `
  section { overflow: auto }
  section::-webkit-scrollbar-track { background: transparent }
  section:hover::-webkit-scrollbar-track { background: #123456 }
  section::-webkit-scrollbar-thumb { background: transparent }
  section:hover::-webkit-scrollbar-thumb { background: #789abc }
  section::-webkit-scrollbar-thumb:hover { background: #def }
`;

test('scroller hover is local, coexists with authored events and skips inert surfaces', (t) => {
  const seen = [];
  let renders = 0;
  const Child = () => { renders++; return jsx('span', {children: 'Lyrics'}); };
  const { root, event } = mount(t, paneCss, () => jsx('main', {
    children: [
      jsx('section', {
        children: jsx(Child, {}),
        onMouseEnter: () => seen.push('in'),
        onScroll: e => seen.push(e.target.scrollTop),
        onMouseLeave: () => seen.push('out'),
      }, 'a'),
      jsx('section', { inert: true, children: 'Notes' }, 'b'),
      jsx('section', { style: { pointerEvents: 'none' }, children: 'Disabled' }, 'c'),
    ],
  }));
  const [area, inert, disabled] = root.children;
  assert.deepEqual(inert.events, []);
  assert.deepEqual(disabled.events, []);
  assert.equal(area.props.scrollbarTrackRgba, 0);
  assert.equal(area.props.scrollbarThumbRgba, 0);
  assert.equal(area.props.scrollbarThumbHoverRgba, 0xddeeffff);
  for (let i = 0; i < 100; i++) {
    assert.deepEqual(event(area, 'mouseenter'), []);
    event(area, 'scroll', { scrollTop: i, scrollLeft: 0 });
    assert.deepEqual(event(area, 'mouseleave'), []);
    assert.deepEqual(seen.splice(0), ['in', i, 'out']);
  }
  assert.equal(renders, 1);
});

gcTest(import.meta.filename, 'closing a hovered scroll area releases its handlers and content', async () => {
  const refs = [];
  const rules = compileRules(paneCss, 'lyrics.css');
  let listener, id, serial = 0;
  const views = {
    onDidReceiveMessage(_, fn) { listener = fn; return { dispose() { listener = null; } }; },
    postMessage(_, { ops }) {
      for (const op of ops) if (op.op === 'insert') id = op.node.id;
    },
  };
  const handle = registerHostReactView(views, 'lyrics', () => {
    const children = jsx('span', { children: 'Verse ' + serial });
    const onMouseEnter = () => { serial++; };
    refs.push(new WeakRef(children), new WeakRef(onMouseEnter));
    return jsx('section', { onMouseEnter, children });
  }, rules);
  try {
    for (let i = 0; i < 100; i++) {
      const instanceId = String(i);
      listener({ kind: 'host-ui.open', instanceId });
      listener({ kind: 'host-ui.event', instanceId, event: { nodeId: id, eventId: 1, type: 'mouseenter' } });
      listener({ kind: 'host-ui.close', instanceId });
    }
    assert.equal(serial, 100);
    for (let i = 0; i < 3; i++) {
      await new Promise(done => setImmediate(done));
      globalThis.gc();
    }
    assert.equal(refs.filter(ref => ref.deref()).length, 0);
  } finally {
    handle.dispose();
  }
});
