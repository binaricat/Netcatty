import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { box } from './layout.mjs';

test('cursor follows dragging and disabled state, including descendants and explicit resets', () => {
  const diagnostics = [];
  const match = indexRules(compileRules(`
    button { cursor: pointer }
    .tile { cursor: grab }
    .tile.dragging { cursor: grabbing }
    button:disabled { cursor: not-allowed }
    .reset { cursor: default }
  `, 'tiles.css', diagnostics));
  assert.deepEqual(diagnostics, []);
  for (const [name, disabled, cursor] of [
    ['', false, 'pointer'],
    ['tile', false, 'grab'],
    ['tile dragging', false, 'grabbing'],
    ['tile', true, 'not-allowed'],
  ]) {
    const parent = match('button', name, { disabled });
    assert.equal(box(parent).cursor, cursor);
    assert.equal(box(match('span', '', {}, parent)).cursor, cursor);
    assert.equal(box(match('span', 'reset', {}, parent)).cursor, 'default');
    assert.equal(box({ ...parent, 'pointer-events': 'none' }).cursor, undefined);
  }
});

for (const [name, commit, prefix] of [
  ['monitor', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b', 'nm'],
  ['database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad', 'ndb'],
]) {
  test('V1 ' + name + ' cursor declarations work without source changes', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + name + '-plugin');
    const snapshot = spawnSync('git', ['-C', repo, 'show', commit + ':src/style.css'], { encoding: 'utf8' });
    if (snapshot.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const diagnostics = [];
    const match = indexRules(compileRules(snapshot.stdout, name, diagnostics));
    assert.deepEqual(diagnostics.filter((d) => d.feature === 'cursor'), []);
    const parent = match('div', prefix + '-root');
    const cursor = (tag, cls, disabled = false) => box(match(tag, cls, { disabled }, parent)).cursor;
    assert.equal(cursor('button', prefix + '-btn'), 'pointer');
    assert.equal(cursor('button', prefix + '-btn', true), 'not-allowed');
    if (name === 'database') {
      assert.equal(cursor('button', 'ndb-icon-btn', true), 'not-allowed');
      assert.equal(cursor('button', 'ndb-menu-item', true), 'not-allowed');
      assert.equal(cursor('button', 'ndb-graph-node'), 'grab');
      assert.equal(cursor('button', 'ndb-graph-node is-dragging'), 'grabbing');
      assert.equal(cursor('div', 'ndb-graph-canvas-stage'), 'grab');
      assert.equal(cursor('div', 'ndb-graph-canvas-stage is-panning'), 'grabbing');
      assert.equal(cursor('div', 'ndb-graph-canvas-stage is-dragging-node'), 'grabbing');
    }
  });
}
