import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { indexRules } from './match.mjs';
import { compileRules } from './style.mjs';
import { supportsTransform, transform } from './transforms.mjs';

const identity = {
  x: 0,
  y: 0,
  xPercent: 0,
  yPercent: 0,
  scale: 1,
  rotateDeg: 0,
  originXPercent: 50,
  originYPercent: 50,
};
function project(t, width, height, x, y) {
  const a = (t.rotateDeg * Math.PI) / 180;
  const ox = (width * t.originXPercent) / 100;
  const oy = (height * t.originYPercent) / 100;
  return [
    ox + t.x + (t.xPercent * width) / 100 + t.scale * ((x - ox) * Math.cos(a) - (y - oy) * Math.sin(a)),
    oy + t.y + (t.yPercent * height) / 100 + t.scale * ((x - ox) * Math.sin(a) + (y - oy) * Math.cos(a)),
  ].map((n) => Math.round(n * 1e6) / 1e6);
}

// Each independent fixture compares two corners with their untransformed
// positions. A layout-only implementation leaves both corners unmoved.
test('photo album CSS can pan and zoom from its upper-left corner without resizing the page', () => {
  const match = indexRules(
    compileRules(
      `
    .album { --zoom: 150%; width:420px; }
    .album > .photo {
      width:120px; height:80px;
      transform-origin: top left;
      transform: translate(30px, -10px) scale(var(--zoom));
    }
  `,
      'album.css',
    ),
  );
  const album = match('section', 'album');
  const photo = match('img', 'photo', {}, album);
  const t = transform(photo);
  assert.deepEqual(t, { ...identity, x: 30, y: -10, scale: 1.5, originXPercent: 0, originYPercent: 0 });
  assert.deepEqual(project(t, 120, 80, 0, 0), [30, -10]);
  assert.deepEqual(project(t, 120, 80, 120, 80), [210, 110]);
  assert.deepEqual(project(identity, 120, 80, 120, 80), [120, 80]);
  assert.equal(photo.width, '120px');
  assert.equal(photo.height, '80px');
  assert.equal(transform(album), undefined);
  assert.equal(transform(match('span', 'caption', {}, photo)), undefined);
});

test('timer CSS can turn its hand around a percentage pivot on hover', () => {
  const match = indexRules(
    compileRules(
      `
    .clock .hand { width:80px; height:10px; transform-origin: 25% 50%; }
    .clock:hover .hand { transform: translateX(3px) translate(-50%, 20%) rotate(.25turn) }
  `,
      'timer.css',
    ),
  );
  const hand = (hover) => transform(match('span', 'hand', {}, match('aside', 'clock', {}, null, { hover })));
  assert.equal(hand(false), undefined);
  const t = hand(true);
  assert.deepEqual(t, { ...identity, x: 3, xPercent: -50, yPercent: 20, rotateDeg: 90, originXPercent: 25 });
  assert.deepEqual(project(t, 80, 10, 20, 5), [-17, 7]);
  assert.deepEqual(project(t, 80, 10, 80, 5), [-17, 67]);
  assert.deepEqual(project(identity, 80, 10, 80, 5), [80, 5]);
  assert.equal(hand(false), undefined);
});

test('composition keeps CSS order, angle units, signs and relative lengths', () => {
  const parse = (value, origin) => transform({ transform: value, 'transform-origin': origin });
  assert.deepEqual(parse('rotate(90deg) translateX(12px)'), { ...identity, rotateDeg: 90, y: 12 });
  assert.deepEqual(parse('translateX(12px) rotate(90deg)'), { ...identity, rotateDeg: 90, x: 12 });
  assert.deepEqual(parse('scale(2,2) translate(3px, -10%)'), { ...identity, scale: 2, x: 6, yPercent: -20 });
  assert.deepEqual(parse('rotate(180deg) translateY(-10%)'), { ...identity, rotateDeg: 180, yPercent: 10 });
  assert.deepEqual(parse('rotate(-3.141592653589793rad) rotate(100grad)'), { ...identity, rotateDeg: -90 });
  assert.deepEqual(parse('translate(1.2e2px, -2e-7px)rotate(750deg)'), {
    ...identity,
    x: 120,
    y: -2e-7,
    rotateDeg: 30,
  });
  assert.deepEqual(parse('TRANSLATE(0) scale(100%) rotate(0)', 'bottom right'), {
    ...identity,
    originXPercent: 100,
    originYPercent: 100,
  });
  assert.deepEqual(parse('scale(1)', 'top'), { ...identity, originYPercent: 0 });
  assert.deepEqual(parse('scale(1)', '0px 50%'), { ...identity, originXPercent: 0 });
  assert.deepEqual(parse('scale(1)', '-20%'), { ...identity, originXPercent: -20 });
  assert.equal(parse('none'), undefined);
  assert.equal(supportsTransform('transform', 'none'), true);
});

test('invalid, unrepresentable or excessive transforms never return partial state', () => {
  for (const value of [
    null,
    {},
    '',
    1,
    'rotate()',
    'scale(0)',
    'scale(-1)',
    'scale(.001)',
    'scale(16.01)',
    'scale(1,2)',
    'scale(1,,1)',
    'scale(2) scale(12)',
    'rotate(20)',
    'rotate(1e400deg)',
    'rotate(45deg) translate(15%)',
    'translate(1px,2px) skewY(45deg)',
    'scale(1) trailing',
    'translate(10)',
    'translate(,2px)',
    'translate(1px,)',
    'translate(1px,2px,3px)',
    'translateX(0,2px)',
    'translateX(2em)',
    'scale(NaN)',
    'translate(1001%)',
    'translate(65536px) translate(1px)',
    'scale(2) translate(600%)',
    'scale(1)'.repeat(17),
    ' '.repeat(1024) + 'scale(1)',
  ]) {
    assert.equal(transform({ transform: value }), undefined, String(value));
    assert.equal(supportsTransform('transform', value), false, String(value));
  }
  for (const value of [null, {}, 'left left', 'top top', '0 0 1px', '5px 0', 'center 2000%', '1em', '']) {
    assert.equal(
      transform({ transform: 'translate(5px)', 'transform-origin': value }),
      undefined,
      String(value),
    );
    assert.equal(supportsTransform('transform-origin', value), false, String(value));
  }
  assert.equal(supportsTransform('filter', 'scale(1)'), false);
});

test('repeated transforms have a fixed eight-number shape and no shared mutable state', () => {
  const first = transform({ transform: 'translate(3px)' });
  first.x = -1;
  for (let i = 0; i < 10000; i++) {
    const t = transform({ transform: 'translate(' + i + 'px, 0) scale(.5) rotate(20deg)' });
    assert.equal(t.x, i);
    assert.equal(Object.keys(t).length, 8);
    assert.ok(Object.values(t).every(Number.isFinite));
  }
  assert.deepEqual(transform({ transform: 'translate(3px)' }), { ...identity, x: 3 });
});

test('V1 static transforms and inline transforms compose with the original CSS origins', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const file = spawnSync(
    'git',
    ['-C', repo, 'show', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad:src/style.css'],
    { encoding: 'utf8' },
  );
  if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const rules = compileRules(file.stdout, 'style.css');
  const match = indexRules(rules);
  const declarations = new Set(rules.flatMap((rule) => rule.declarations));
  const staticTransforms = [...declarations].filter(([k]) => ['transform', 'transform-origin'].includes(k));
  assert.equal(staticTransforms.length, 6);
  for (const [key, value] of staticTransforms) assert.equal(supportsTransform(key, value), true, value);
  function placed(c, value) {
    return transform(match('div', c, { style: { transform: value } }));
  }
  assert.deepEqual(placed('ndb-graph-world', 'translate(105px, -30px) scale(2.5)'), {
    ...identity,
    x: 105,
    y: -30,
    scale: 2.5,
    originXPercent: 0,
    originYPercent: 0,
  });
  assert.deepEqual(placed('ndb-graph-edge-line', 'translate(15px, 20px) rotate(-45deg)'), {
    ...identity,
    x: 15,
    y: 20,
    rotateDeg: -45,
    originXPercent: 0,
  });
  assert.deepEqual(placed('ndb-graph-edge-loop', 'translate(45px, 60px) translate(-22%, -78%)'), {
    ...identity,
    x: 45,
    y: 60,
    xPercent: -22,
    yPercent: -78,
  });
  assert.deepEqual(
    placed('ndb-graph-edge-label', 'translate(17.2px, 3px) translate(-50%, -50%) rotate(30deg)'),
    { ...identity, x: 17.2, y: 3, xPercent: -50, yPercent: -50, rotateDeg: 30 },
  );
  assert.deepEqual(placed('ndb-graph-node', 'translate(25px, 40px) translate(-50%, -50%)'), {
    ...identity,
    x: 25,
    y: 40,
    xPercent: -50,
    yPercent: -50,
  });
  assert.deepEqual(placed('ndb-graph-node-title'), { ...identity, xPercent: -50 });
  assert.deepEqual(placed('ndb-graph-edge-arrow'), { ...identity, yPercent: -50 });
  assert.deepEqual(transform(match('img', 'host-icon', {}, match('div', 'ndb-icon-flip'))), {
    ...identity,
    rotateDeg: 180,
  });
  assert.deepEqual(
    transform(match('img', 'host-icon', {}, match('div', 'ndb-quick-card', {}, null, { hover: true }))),
    { ...identity, x: 2 },
  );
});
