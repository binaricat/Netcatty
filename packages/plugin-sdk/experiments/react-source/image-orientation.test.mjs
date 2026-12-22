import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { useState } from 'react';
import { jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { probe } from './virtual-probe.mjs';

const src = 'asset:assets/ui/chevron-right.svg';

test('image rotation works with attributes, intrinsic sizing, percentages and fixed CSS sizes', () => {
  for (const [attrs, style] of [
    [{ width: 20, height: 16 }, {}],
    [{ height: 16 }, { width: 20 }],
    [{}, {}],
    [{}, { width: '100%', height: 16 }],
    [{}, { width: 20, height: 16 }],
  ]) {
    const page = probe(() => {
      const [flip, setFlip] = useState(false);
      return jsx('img', {
        src, ...attrs, onClick: () => setFlip(!flip),
        style: { ...style, transform: flip ? 'rotate(-.5turn)' : 'none', filter: 'brightness(0) invert(1)' },
      });
    }, 'Image');
    try {
      const { width, height } = page.area.props;
      for (let i = 0; i < 100; i++) {
        const image = page.area.props;
        assert.equal(image.rotate180, i % 2 ? true : undefined);
        assert.equal(image.src, src);
        assert.equal(image.maskColor, 'white');
        assert.equal(image.width, width);
        assert.equal(image.height, height);
        page.send('click');
      }
      assert.equal(page.peak(), 1);
    } finally {
      page.close();
    }
  }
});

test('unresolved image geometry never rounds an arbitrary angle or ignores an invalid transform', () => {
  for (const style of [
    { transform: 'rotate(179.99deg)' },
    { transform: 'rotate(180)' },
    { transform: 'rotate(180deg) skew(1deg)' },
    { transform: 'rotate(180deg) rotate(-180deg)' },
    { transform: 'rotate(90deg)' },
    { transform: 'rotate(180deg)', transformOrigin: 'left top' },
  ]) {
    const page = probe(() => jsx('img', { src, style }), 'Image');
    try {
      assert.equal(page.area.props.rotate180, undefined, style.transform);
    } finally {
      page.close();
    }
  }
});

function button(css, className, attrs) {
  let receive, root;
  const views = {
    onDidReceiveMessage(_, fn) {
      receive = fn;
      return { dispose() { receive = null; } };
    },
    postMessage(_, msg) { root ??= msg.ops[0].node; },
  };
  const icon = () => jsx('img', { src, alt: '', 'aria-hidden': 'true', width: 16, height: 16, ...attrs });
  const page = () => jsx('button', {
    type: 'button', className, 'aria-label': 'Back', onClick() {}, children: jsx(icon, {}),
  });
  const view = registerHostReactView(views, 'fixture', page, compileRules(css, 'fixture.css'));
  try {
    receive({ kind: 'host-ui.open', instanceId: 'demo' });
    assert.equal(root.children[0].children[0].kind, 'Image');
    return root.children[0].children[0].props;
  } finally {
    view.dispose();
  }
}

test('a centered button and its image combine half turns once', () => {
  const css = 'button {width:28px;height:28px;transform:rotate(180deg)} .reverse {transform:rotate(200grad)}';
  assert.equal(button(css, '', {}).rotate180, true);
  assert.equal(button(css, '', { className: 'reverse' }).rotate180, undefined);
});

test('pinned V1 Back button flips a shared chevron while other buttons stay forward', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const rev = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const stylesheet = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
  if (stylesheet.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const diagnostics = [];
  compileRules(stylesheet.stdout, 'style.css', diagnostics);
  assert.ok(diagnostics.some(d => d.feature === 'transform' && d.line === 224));
  for (const back of [true, false]) {
    const image = button(stylesheet.stdout, back ? 'ndb-icon-btn ndb-icon-flip' : 'ndb-icon-btn', {
      className: 'host-icon',
    });
    assert.equal(image.src, src);
    assert.equal(image.width, 15);
    assert.equal(image.height, 15);
    assert.equal(image.rotate180, back || undefined);
  }
});
