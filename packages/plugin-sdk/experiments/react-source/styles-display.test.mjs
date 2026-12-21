import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { typography } from './layout.mjs';
import { displayText, themeVariables } from './styles-values.mjs';
import { bindEnvironment, jsx, PluginPopover, registerHostReactView } from './runtime.mjs';

function render(css, theme, page) {
  let listener, tree;
  const views = {
    onDidReceiveMessage(_, callback) {
      listener = callback;
      return {
        dispose() {
          listener = null;
        },
      };
    },
    postMessage(_, m) {
      tree = m.ops.find((op) => op.op === 'insert')?.node ?? tree;
    },
  };
  bindEnvironment(views, {
    theme,
    themeTokens: {
      '--font-sans': '-apple-system',
      '--font-mono': '"JetBrains Mono", monospace',
      '--radius': '10.4px',
    },
  });
  const view = registerHostReactView(views, 'test', page, compileRules(css, 'screen.css'));
  try {
    listener({ kind: 'host-ui.open', instanceId: 'page' });
    return tree;
  } finally {
    view.dispose();
  }
}

test('text transforms affect visible strings but not field values or button names', () => {
  const warnings = [];
  const css = `
    section { text-transform: uppercase; }
    section::before { content: "hello"; }
    span { text-transform: lowercase; }
    b { text-transform: none; }
    em { text-transform: unsupported; }
  `;
  compileRules(css, 'screen.css', warnings);
  assert.deepEqual(
    warnings.map((item) => item.feature),
    ['text-transform'],
  );
  const tree = render(css, 'light', () =>
    jsx('section', {
      children: [
        'Test',
        jsx('span', { children: 'BI 查询' }, 'lower'),
        jsx('b', { children: 'Mixed' }, 'mixed'),
        jsx('input', { value: 'CaseSensitive' }, 'edit'),
        jsx('button', { children: 'Save' }, 'button'),
      ],
    }),
  );
  const [prefix, text, lower, mixed, input, button] = tree.children;
  assert.deepEqual(
    [prefix, text, lower, mixed].map((item) => item.children[0].text),
    ['HELLO', 'TEST', 'bi 查询', 'Mixed'],
  );
  assert.equal(input.props.value, 'CaseSensitive');
  assert.equal(button.props.title, 'Save');
  assert.equal(button.children[0].children[0].children[0].text, 'SAVE');
  assert.equal(displayText({ 'text-transform': 'uppercase' }, 42), 42);
});

test('form controls use normal leading unless direct or shorthand declarations opt into inheritance', () => {
  const match = indexRules(
    compileRules(
      `
    main { font-size:14px; font-weight:500; line-height:1.6 }
    .reset { font-size:8px; font:inherit; }
    .explicit { line-height:inherit; }
    .custom { font:inherit; line-height:1.3; }
    .normal { line-height:normal; }
    .strong { font:inherit; font-weight:600; }
  `,
      'font.css',
    ),
  );
  const root = match('main');
  assert.equal(match('div', '', {}, root)['line-height'], '1.6');
  for (const tag of ['input', 'select', 'button', 'textarea']) {
    const style = (cls) => match(tag, cls, {}, root);
    const normal = 'normal';
    assert.equal(style('')['line-height'], normal);
    assert.equal(style('reset')['line-height'], '1.6');
    assert.equal(style('reset')['font-size'], '14px');
    assert.equal(style('explicit')['line-height'], '1.6');
    assert.equal(style('custom')['line-height'], '1.3');
    assert.equal(style('strong')['font-weight'], '600');
    assert.equal(style('normal')['line-height'], normal);
  }
});

test('button face follows nested text but never replaces an explicit or inherited font', () => {
  const match = indexRules(
    compileRules(
      `
        main { font-family: system-ui, sans-serif }
        .same { font: inherit }
        .family { font-family: inherit }
        .system { font-family: system-ui, sans-serif }
        .code { font-family: monospace }
        .sized { font-size: 11.5px; font-weight: 500 }
      `,
      'controls.css',
    ),
  );
  const root = match('main');
  const button = match('button', 'sized', {}, root);
  const text = (tag, cls = '', parent = root, attrs = {}) => typography(tag, match(tag, cls, attrs, parent));
  assert.equal(typography('button', button).controlFont, true);
  assert.equal(text('span', '', button).controlFont, true);
  assert.equal(text('span', '', button).fontSize, 11.5);
  assert.equal(text('span', '', button).weight, 'medium');
  assert.equal(text('span', 'system', button).controlFont, undefined);
  assert.equal(text('kbd', '', button).controlFont, undefined);
  for (const tag of ['div', 'span', 'textarea']) {
    assert.equal(text(tag).controlFont, undefined);
  }
  assert.equal(text('input').controlFont, true);
  for (const cls of ['same', 'family', 'system', 'code']) {
    assert.equal(text('input', cls).controlFont, undefined);
    assert.equal(text('button', cls).controlFont, undefined);
  }
  assert.equal(text('button', 'code').variant, 'mono');
  assert.equal(text('button', '', root, { style: { fontFamily: 'monospace' } }).variant, 'mono');
});

test('short standalone control words stay intact without forcing mixed or breakable text onto one line', () => {
  const classes = { AB: 'split', CD: 'any', EF: 'own' };
  const page = render(
    '.split { word-break: break-all } .any { overflow-wrap: anywhere } .own { font:inherit }',
    'light',
    () =>
      jsx('section', {
        children: [
          'Cards',
          'Résumé',
          'Tag2',
          'Add file',
          '全部',
          'A卡',
          'x-y',
          'AB',
          'CD',
          'EF',
          'Z'.repeat(257),
        ].map((value) => jsx('button', { className: classes[value], children: value }, value)),
      }),
  );
  assert.deepEqual(
    page.children.map((item) => item.children[0].children[0].props.noWrap === true),
    [true, true, true, false, false, false, false, false, false, false, false],
  );
});

test('note fields use normal row metrics, preserving fractional leading and definite sizes', () => {
  const page = render(
    `
      main { line-height: 2 }
      textarea { height: auto; font-size: 12px; padding: 3px 4px; border: 2px solid black; background: #eee }
      .custom { line-height: 1.2 }
      .short { height: 24px }
      .fill { height: 100% }
    `,
    'light',
    () =>
      jsx('main', {
        children: ['', 'custom', 'short', 'fill'].map((className) =>
          jsx('textarea', { className, rows: '3' }, className),
        ),
      }),
  );
  assert.deepEqual(
    page.children.map((n) => n.props.layout.height),
    [52, 12 * 1.2 * 3 + 10, 24, '100%'],
  );
  for (const node of page.children) assert.equal(node.props.rows, 3);
});

test('diary fields respect minimum, maximum, default row count and layout limits', () => {
  const page = render(
    `
      textarea { background: #333; font-size: 14px; line-height: 1.375; padding: 4px 5px; border: 1px solid black }
      .min { min-height: 64px }
      .max { max-height: 55px }
      .large { line-height: 1024px }
    `,
    'dark',
    () =>
      jsx('div', {
        children: [
          jsx('textarea', { rows: 4 }, 'entry'),
          jsx('textarea', {}, 'excerpt'),
          jsx('textarea', { rows: 0, className: 'min' }, 'min'),
          jsx('textarea', { rows: 8, className: 'max' }, 'max'),
          jsx('textarea', { rows: 1000, className: 'large' }, 'limit'),
        ],
      }),
  );
  assert.deepEqual(
    page.children.map((n) => n.props.layout.height),
    [87, 48.5, 64, 55, 65536],
  );
  assert.equal(page.children[2].props.rows, undefined);
  assert.equal(page.children[4].props.rows, 512);
});

test('auto-sized selects pass the native face and font size without replacing an explicit family or width', () => {
  const page = render(
    `
      section { font-family:system-ui, sans-serif; font-size:14px }
      select { font-size:11.5px; border:1px solid #333 }
      .custom { font:inherit; width:108px }
      .mono { font-family:monospace; font-size:12px }
    `,
    'light',
    () =>
      jsx('section', {
        children: ['default', 'custom', 'mono'].map((className) =>
          jsx(
            'select',
            {
              className,
              children: [
                jsx('option', { value: 'a', children: 'A' }, 'a'),
                jsx('option', { value: 'b', children: 'Longer label' }, 'b'),
              ],
            },
            className,
          ),
        ),
      }),
  );
  const [auto, custom, mono] = page.children.map((node) => node.props);
  assert.equal(auto.layout.width, undefined);
  assert.equal(auto.controlFont, true);
  assert.equal(auto.fontSize, 11.5);
  assert.deepEqual(
    auto.options.map((o) => o.label),
    ['A', 'Longer label'],
  );
  assert.equal(custom.controlFont, undefined);
  assert.equal(custom.fontSize, 14);
  assert.equal(custom.layout.width, 108);
  assert.equal(mono.controlFont, undefined);
  assert.equal(mono.layout.monospace, true);
  assert.equal(mono.fontSize, 12);
});

for (const [plugin, rev] of [
  ['monitor', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b'],
  ['database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad'],
]) {
  test('V1 ' + plugin + ' keeps indentation, blank lines and the authored wrapping mode', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + plugin + '-plugin');
    const file = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
    if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const monitor = plugin === 'monitor';
    const sample = '  A\tB\n\n  ' + '012345'.repeat(1500) + '  \n';
    for (const theme of ['dark', 'light']) {
      const page = render(file.stdout, theme, () =>
        jsx('section', {
          className: monitor ? 'nm-root' : 'ndb-workbench',
          children: monitor
            ? jsx('pre', { className: 'nm-log-pre nm-mono', style: { maxHeight: 90 }, children: sample })
            : [
                jsx('span', { className: 'ndb-msg-text ndb-mono', children: sample }, 'message'),
                jsx('pre', { className: 'ndb-cli-out', children: sample }, 'output'),
                jsx('pre', { className: 'ndb-cli-err', children: sample }, 'error'),
                jsx('pre', { className: 'ndb-history-sql ndb-mono', children: sample }, 'history'),
                jsx('div', { className: 'ndb-ai-output', children: jsx('pre', { children: sample }) }, 'answer'),
                jsx('pre', { className: 'ndb-sql-preview ndb-mono', children: sample }, 'sql'),
                jsx('pre', { style: { whiteSpace: 'pre-wrap' }, children: sample }, 'plan'),
              ],
        }),
      );
      const labels = [];
      function visit(node) {
        if (node.kind === 'Text') {
          assert.equal(node.children[0].text, sample);
          assert.equal(node.props.preWrap, true);
          assert.equal(node.props.noWrap, undefined);
          assert.equal(node.props.breakAll, undefined);
          labels.push(!!node.props.breakWord);
        }
        for (const child of node.children ?? []) visit(child);
      }
      visit(page);
      assert.deepEqual(labels, monitor ? [true] : [true, true, true, true, true, false, false]);
    }
  });

  test('V1 ' + plugin + ' automatic textarea heights match Electron in both themes', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + plugin + '-plugin');
    const file = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
    if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const monitor = plugin === 'monitor';
    for (const theme of ['dark', 'light']) {
      const page = render(file.stdout, theme, () =>
        jsx('div', {
          className: monitor ? 'nm-root' : 'ndb-workbench',
          children: monitor
            ? jsx('label', {
                className: 'nm-field-label',
                children: jsx('textarea', { rows: 3, className: 'nm-textarea' }),
              })
            : [
                jsx('textarea', { rows: 8 }, 'csv'),
                jsx('textarea', { rows: 6 }, 'preview'),
                jsx('textarea', {}, 'request'),
                jsx(
                  'div',
                  {
                    className: 'ndb-ai-composer',
                    children: jsx('textarea', { rows: 4, className: 'ndb-ai-textarea' }),
                  },
                  'composer',
                ),
              ],
        }),
      );
      const fields = page.children.map(function fieldBox(node) {
        if (node.kind === 'Textarea') return node;
        if (node.children[1]?.props.layout?.cursor === 'row-resize') {
          assert.equal(node.children[0].kind, 'Textarea');
          assert.equal(node.children[0].props.layout.height, '100%');
          return node;
        }
        return fieldBox(node.children[0]);
      });
      assert.deepEqual(
        fields.map((n) => n.props.layout.height),
        monitor ? [58] : [162, 126, 72, 76],
      );
    }
  });

  test('V1 ' + plugin + ' preserves heading case, button palette, and monospace style across themes', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + plugin + '-plugin');
    const file = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
    if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const css = file.stdout;
    const monitor = plugin === 'monitor';
    const root = monitor ? 'nm-root' : 'ndb-workbench';
    const buttonClass = monitor ? 'nm-btn nm-btn-primary' : 'ndb-btn ndb-btn-primary ndb-btn-sm';
    for (const theme of ['dark', 'light']) {
      const page = render(css, theme, () =>
        jsx('div', {
          className: root,
          'data-theme': theme,
          children: [
            jsx(
              'div',
              {
                className: monitor ? 'nm-section-label' : 'ndb-bi-section-label',
                children: jsx('span', { children: 'Panels' }),
              },
              'label',
            ),
            jsx('button', { className: buttonClass, children: 'New' }, 'new'),
            monitor
              ? jsx('span', { className: 'nm-kpi-value nm-mono', children: '0' }, 'metric')
              : jsx(
                  'footer',
                  {
                    className: 'ndb-statusbar ndb-mono',
                    children: jsx('span', { children: 'Disconnected' }),
                  },
                  'metric',
                ),
            jsx(
              'button',
              {
                className: monitor ? 'nm-panel-item nm-panel-item-active' : 'ndb-quick-card',
                children: jsx('span', { children: 'Default' }),
              },
              'row',
            ),
            jsx(
              'select',
              {
                className: monitor ? 'nm-select' : 'ndb-select-sm',
                children: jsx('option', { value: '1', children: '1s' }),
              },
              'select',
            ),
            jsx('button', { className: buttonClass, children: '保存' }, 'save'),
            jsx('input', { type: 'search', className: monitor ? 'nm-input nm-search' : '' }, 'search'),
          ],
        }),
      );
      const [label, button, numeric, row, select, save, search] = page.children;
      assert.equal(label.children[0].children[0].text, 'PANELS');
      assert.equal((monitor ? numeric : numeric.children[0]).props.variant, 'mono');
      assert.equal(button.props.layout.backgroundRgba, theme === 'dark' ? 0x38bdffff : 0x0088ffff);
      const text = button.children[0].children[0];
      assert.equal(text.props.controlFont, monitor ? true : undefined);
      assert.equal(row.children[0].children[0].props.controlFont, monitor ? true : undefined);
      assert.equal(select.props.controlFont, monitor ? true : undefined);
      assert.equal(search.props.controlFont, monitor ? true : undefined);
      assert.equal(select.props.fontSize, 12);
      assert.equal(save.children[0].children[0].props.controlFont, undefined);
      assert.equal(text.props.colorRgba, 0x000000ff);
      assert.equal(text.props.lineHeight, 12 * (monitor ? 1.2 : 1.45));
      if (monitor) {
        const line = row.children[0].children[0].props.lineHeight;
        assert.equal(line + row.props.layout.pt + row.props.layout.pb, 29);
      } else {
        const match = indexRules(compileRules(css, 'ui.css'));
        const container = match('div', root, { 'data-theme': theme }, null, {
          variables: themeVariables(theme),
        });
        const button = match('button', buttonClass, {}, container);
        const icon = match('img', 'host-icon', {}, button);
        assert.equal(
          icon.filter,
          theme === 'dark' ? 'brightness(0.14) contrast(1.5)' : 'brightness(0) invert(1)',
        );
      }
    }
  });
}

test('ordinary prose preserves words and overflow wrapping is inherited except under nowrap', () => {
  const sample = 'Cafe\u0301_long_message';
  const page = render(
    '.logs{overflow-wrap:break-word}.reset{overflow-wrap:normal}.title{white-space:nowrap}' +
      '.body{white-space:pre-wrap;word-break:break-word}',
    'light',
    () => jsx('section', { className: 'logs', children:
      ['inherited', 'reset', 'title', 'reset body'].map((className) =>
        jsx('p', { className, children: sample }, className)) }),
  );
  const [inherited, reset, title, body] = page.children;
  assert.equal(inherited.props.breakWord, true);
  assert.equal(reset.props.breakWord, undefined);
  assert.equal(title.props.noWrap, true);
  assert.equal(title.props.breakWord, undefined);
  assert.equal(body.props.breakWord, true);
  assert.equal(body.props.noWrap, undefined);
  assert.equal(typography('span', {}).breakWord, undefined);
});

test('monospace labels inherit normal leading without overriding authored line heights', () => {
  const match = indexRules(compileRules(`
    main { font-size: 12px; line-height: 1.45; }
    .count { font-family: "JetBrains Mono", monospace; font-size: 11px }
    .ratio { line-height: 1.2 }
    .absolute { line-height: 20px }
    .reset { line-height: normal }
  `, 'labels.css'));
  const root = match('main');
  const button = match('button', '', {}, root);
  const line = (cls, parent = button) => typography('span', match('span', 'count ' + cls, {}, parent)).lineHeight;
  assert.equal(line(''), 14);
  assert.equal(line('ratio'), 11 * 1.2);
  assert.equal(line('absolute'), 20);
  assert.equal(line('', root), 11 * 1.45);
  assert.equal(line('reset', root), 14);
});

test('short inline text in a block retains the parent line box, unlike a flex child', () => {
  const css = `
    div { font-size: 13px; line-height: 1.45; }
    span { font-size: 12px; line-height: 1.25; }
    .row { display:flex; }
    .block { display:block; }
  `;
  for (const [parent, child, expected] of [['', '', 18.85], ['row', '', 15], ['', 'block', 15]]) {
    const tree = render(css, 'light', () =>
      jsx('div', { className: parent, children: jsx('span', { className: child, children: 'Subtitle' }) }));
    assert.ok(Math.abs(tree.children[0].props.lineHeight - expected) < 0.001);
  }
});

test('horizontal rows can report overflowing items without forcing normal lists wider', () => {
  const css = 'section {display:flex;overflow-x:auto} .wrapped {flex-wrap:wrap}';
  const page = (className) => render(css, 'light', () =>
    jsx('section', { className, children: jsx('button', { children: 'Last' }) }));
  assert.equal(page('').children[0].props.layout.minWidth, '100%');
  assert.equal(page('').children[0].props.layout.width, undefined);
  assert.equal(page('wrapped').children[0].props.layout.width, '100%');
});

test('shadows inside a portal do not darken its surface or overwrite a custom fill', () => {
  const css = 'section {box-shadow:0 8px 24px rgba(0,0,0,.18)} .own {background:#abcdef}';
  const panel = (theme, className) =>
    render(css, theme, () =>
      jsx(PluginPopover, {
        open: true, anchorX: 2, anchorY: 4,
        children: jsx('section', { className, children: 'Options' }),
      }),
    ).children[0].children[0].props.layout;
  assert.equal(panel('light', '').backgroundRgba, 0xffffffff);
  assert.notEqual(panel('dark', '').backgroundRgba, 0xffffffff);
  assert.equal(panel('dark', 'own').backgroundRgba, 0xabcdefff);
  const standalone = render(css, 'light', () => jsx('section', { children: 'Options' }));
  assert.equal(standalone.props.layout.backgroundRgba, undefined);
});

test('paragraphs and checkbox geometry use author declarations before browser defaults', () => {
  const css = `
    p {font-size:11.5px}
    p.reset {margin:0}
    p.partial {margin-top:4px}
    input.custom {width:14px;height:14px;margin:0}
  `;
  const tree = render(css, 'light', () =>
    jsx('div', { children: [
      jsx('p', { children:'Empty' }, 'p'),
      jsx('p', { className:'partial', children:'Optional' }, 'partial'),
      jsx('p', { className:'reset', children:'Caption' }, 'reset'),
      jsx('input', { type:'checkbox' }, 'default'),
      jsx('input', { type:'checkbox', className:'custom' }, 'custom'),
    ] }));
  const [paragraph, partial, reset, box, custom] = tree.children.map(n => n.props.layout);
  assert.deepEqual([paragraph.mt, paragraph.mb, partial.mt, partial.mb, reset.mt, reset.mb],
    [11.5, 11.5, 4, 11.5, 0, 0]);
  const size = l => [l.width, l.height, l.mt, l.mr, l.mb, l.ml];
  assert.deepEqual(size(box), [13, 13, 3, 3, 3, 4]);
  assert.deepEqual(size(custom), [14, 14, 0, 0, 0, 0]);
});

test('normal scrolling blocks keep their child grids at intrinsic height', () => {
  const css = `
    section { overflow-y:auto; }
    .flex { display:flex; flex-direction:column; }
    .grid { display:grid; grid-template-columns:repeat(auto-fit, minmax(340px, 1fr)); }
  `;
  const child = (className) => render(css, 'light', () =>
    jsx('section', { className, children: jsx('div', { className:'grid', children:'Content' }) }),
  ).children[0].children[0];
  assert.equal(child('').props.layout.flexShrink, 0);
  assert.equal(child('flex').props.layout.flexShrink, undefined);
});

test('scrolling flex columns measure minimums before distributing leftover space', () => {
  const getLayout = (direction, child) => render(`
    section { display:flex; flex-direction:${direction}; overflow:auto; }
    .slot { flex:1; min-height:220px; ${child} }
  `, 'light', () => jsx('section', {
    children: jsx('div', { className:'slot', children:'Content' }),
  })).children[0].children[0].props.layout;
  const slot = getLayout('column', '');
  assert.deepEqual([slot.flex, slot.minHeight, slot.height], [1, 220, 0]);
  assert.equal(getLayout('row', '').height, undefined);
  assert.equal(getLayout('column', 'flex:auto').height, undefined);
  assert.equal(getLayout('column', 'height:350px').height, 350);
  assert.equal(getLayout('column', 'position:absolute').height, undefined);
});

test('normal control leading accounts for tall fallback runs without overriding explicit line height', () => {
  const tree = render(`
    section { line-height: 1.45 }
    button { font-size: 12.5px; display: inline-flex }
    .short { line-height: 14px }
    .system { font-family: system-ui }
  `, 'light', () => jsx('section', {
    children: ['Alerts', '告警', 'CPU 使用率', 'キャンセル', '确认', '应用'].map((children, i) =>
      jsx('button', { children, className: i === 4 ? 'short' : i === 5 ? 'system' : '' }, String(i))),
  }));
  const labels = tree.children.map(button => button.children[0].children[0].props);
  assert.deepEqual(labels.map(label => label.lineHeight), [14.5, 18, 18, 18, 14, 15]);
  assert.equal(labels[1].controlFont, undefined);
  assert.equal(labels[2].controlFont, true);
});

test('a luggage label can split within words without changing emergency wrapping or nowrap', () => {
  const warnings = [];
  const css = `
    section { word-break: break-all }
    .fixed { white-space: nowrap }
    .code { white-space: pre }
    .inline { word-break: normal }
    .backup { word-break: break-word }
    .poem { white-space: pre-wrap; word-break: break-all }
    .unknown { word-break: invent }
    .verse { white-space: break-spaces; word-break: break-all }
  `;
  compileRules(css, 'tags.css', warnings);
  assert.deepEqual(warnings.map(({ feature, line }) => [feature, line]), [
    ['white-space', 4], ['word-break', 8], ['white-space', 9], ['word-break', 9],
  ]);
  const sample = 'Cafe\u0301 👩‍🌾 AB12345';
  const tree = render(css, 'light', () => jsx('section', {
    children: ['normal', 'fixed', 'code', 'inline', 'backup', 'poem'].map((className) =>
      jsx('span', { className, children: sample }, className)),
  }));
  const [normal, fixed, code, inline, backup, poem] = tree.children;
  assert.equal(normal.props.breakAll, true);
  assert.equal(normal.children[0].text, sample);
  assert.equal(normal.props.breakWord, undefined);
  for (const node of [fixed, code, inline, backup]) assert.equal(node.props.breakAll, undefined);
  assert.equal(poem.props.preWrap, true);
  assert.equal(poem.props.breakAll, true);
  assert.equal(poem.props.breakWord, undefined);
  assert.equal(fixed.props.noWrap, true);
  assert.equal(code.props.noWrap, true);
  assert.equal(backup.props.breakWord, true);
  assert.equal(typography('code', { 'word-break': 'break-all' }).breakAll, true);
});

test('V1 Database long metrics, variable values and grants use character wrapping in both themes', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const rev = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const stylesheet = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
  if (stylesheet.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  for (const theme of ['dark', 'light']) {
    const sample = 'ABCDEF'.repeat(20);
    const metric = jsx('strong', {
      className: 'ndb-mono', style: { fontSize: '15px', wordBreak: 'break-all' }, children: sample,
    }, 'metric');
    const grant = jsx('div', {
      className: 'ndb-mono',
      style: {
        padding: '6px 10px', borderRadius: 'var(--plugin-radius-sm)',
        background: 'var(--plugin-surface-subtle)', fontSize: 12, wordBreak: 'break-all',
      }, children: sample,
    }, 'grant');
    const value = jsx('td', {
      className: 'ndb-mono', style: { maxWidth: 280, wordBreak: 'break-all' }, children: sample,
    });
    const sheet = jsx('table', {
      className: 'ndb-table',
      children: jsx('tbody', { children: jsx('tr', { children: value }) }),
    }, 'variables');
    const tree = render(stylesheet.stdout, theme, () => jsx('main', {
      className: 'ndb-workbench', 'data-theme': theme, children: [metric, sheet, grant],
    }));
    const labels = [];
    function visit(node) {
      if (node.kind === 'Text' && node.children[0].text === sample) labels.push(node.props);
      for (const child of node.children ?? []) visit(child);
    }
    visit(tree);
    assert.equal(labels.length, 3);
    for (const label of labels) {
      assert.equal(label.variant, 'mono');
      assert.equal(label.breakAll, true);
      assert.equal(label.breakWord, undefined);
      assert.equal(label.noWrap, undefined);
    }
    assert.equal(labels[0].fontSize, 15);
    assert.equal(labels[1].layout.maxWidth, 280);
    assert.equal(labels[2].fontSize, 12);
  }
});
