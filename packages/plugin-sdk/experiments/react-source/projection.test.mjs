import assert from 'node:assert/strict';
import { test } from 'node:test';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { box } from './layout.mjs';
import { project, scaleText } from './projection.mjs';

function draw(style, parent) {
  const layout = box(style);
  const context = project(layout, style, parent);
  return { layout, context };
}

function close(actual, expected) {
  assert.ok(
    Number.isFinite(actual) && Math.abs(actual - expected) < 1e-6,
    expected + ' expected, got ' + actual,
  );
}

// Reconstruct the coordinates that a renderer gets, including the relative
// shift. This checks that transforms do not leave a second, unrotated fill.
function coordinates(layout) {
  const { width, height, left = 0, top = 0, shiftX = 0, shiftY = 0, polygon } = layout;
  const x = left + width * shiftX;
  const y = top + height * shiftY;
  return polygon.points.map((point, i) => point + (i % 2 ? y : x));
}

test('compass plugin rotates a needle and its colored triangular tip about the same pin', () => {
  const match = indexRules(
    compileRules(
      `
    .compass { transform: scale(2); transform-origin: 0 0; }
    .compass .needle {
      position:absolute; left:10px; top:20px;
      width:40px; height:4px; background:#0284c7;
      transform-origin:0 50%; transform:rotate(90deg)
    }
    .needle .tip {
      position:absolute; right:-4px; top:50%; width:0; height:0;
      border-top:3.5px solid transparent; border-bottom:3.5px solid transparent;
      border-left:6px solid #0f766e; transform:translateY(-50%);
    }
  `,
      'compass.css',
    ),
  );
  const compass = match('div', 'compass');
  const needle = match('div', 'needle', {}, compass);
  const tip = match('span', 'tip', {}, needle);
  const layer = draw(compass);
  const hand = draw(needle, layer.context);
  const arrow = draw(tip, hand.context);
  assert.equal(hand.layout.backgroundRgba, undefined);
  assert.equal(hand.layout.polygon.colorRgba, 0x0284c7ff);
  assert.equal(hand.layout.polygon.points.length, 8);
  assert.equal(arrow.layout.border, undefined);
  assert.equal(arrow.layout.borderRgba, undefined);
  assert.equal(arrow.layout.borderWidthPx, undefined);
  assert.equal(arrow.layout.polygon.colorRgba, 0x0f766eff);
  assert.equal(arrow.layout.polygon.points.length, 6);
  // The scaled pin is (20,44); a clockwise quarter turn points down.
  const corners = coordinates(hand.layout);
  [24, 44, 24, 124, 16, 124, 16, 44].forEach((v, i) => close(corners[i], v));
  const points = coordinates(arrow.layout);
  [7, 80, 0, 92, -7, 80].forEach((v, i) => close(points[i], v));
  close(hand.layout.left + points[2], 20);
  close(hand.layout.top + points[3], 132);
});

test('postcard plugin keeps the scale pivot, local annotations and text in their own coordinate space', () => {
  const match = indexRules(
    compileRules(
      `
    .postcard {
      width:100px; height:80px; transform-origin:25% bottom;
      transform: translate(48px, -12px) translate(-50%, 25%) scale(1.5);
    }
    .postcard .caption {
      position:absolute; left:10%; top:50%;
      width:60px; height:20px; padding:4px 8px; border-radius:8px;
      transform-origin:0 0; transform:translate(6px, -4px) scale(.5);
    }
    .postcard .stamp {
      position:absolute; right:20%; bottom:10%; width:20px; height:30px;
    }
  `,
      'postcard.css',
    ),
  );
  const card = match('article', 'postcard');
  const { layout, context } = draw(card);
  assert.equal(layout.width, 150);
  assert.equal(layout.height, 120);
  close(layout.left + layout.width * layout.shiftX, -14.5);
  close(layout.top + layout.height * layout.shiftY, -32);
  const caption = draw(match('span', 'caption', {}, card), context);
  assert.deepEqual(caption.layout, {
    width: 45,
    height: 15,
    absolute: true,
    left: 24,
    top: 54,
    pt: 3,
    pb: 3,
    pl: 6,
    pr: 6,
    radiusPx: 6,
  });
  assert.equal(caption.context.scale, 0.75);
  const label = scaleText({ fontSize: 16, lineHeight: 24 }, caption.context.scale);
  assert.deepEqual(label, { fontSize: 12, lineHeight: 18 });
  const stamp = draw(match('div', 'stamp', {}, card), context);
  assert.equal(stamp.layout.right, 30);
  assert.equal(stamp.layout.bottom, 12);
  assert.equal(stamp.layout.left, undefined);
  assert.equal(stamp.layout.top, undefined);
});

test('opposite rotations with different pivots cancel orientation but preserve displacement', () => {
  for (const scale of [0.25, 1, 2.5]) {
    const { context } = draw({
      width: '120px',
      height: '120px',
      transform: 'scale(' + scale + ') rotate(90deg)',
      'transform-origin': '0 0',
    });
    const { layout } = draw(
      {
        position: 'absolute',
        width: '10px',
        height: '10px',
        left: '10px',
        top: '10px',
        background: '#fff',
        transform: 'rotate(-90deg)',
      },
      context,
    );
    // The child's center is (15,15) before the parent rotates it to (-15,15).
    const corners = coordinates(layout);
    [-20, 10, -10, 10, -10, 20, -20, 20].forEach((v, i) => close(corners[i], v * scale));
  }
});

test('unknown percentage dimensions cannot introduce non-finite positions into descendants', () => {
  const parent = draw({ width: '100%', height: '100%', transform: 'rotate(15deg)' });
  for (const edge of [
    { left: '10px', top: '8px' },
    { right: '10px', bottom: '8px' },
  ]) {
    const child = draw(
      { position: 'absolute', ...edge, width: '10px', height: '12px', background: '#fff' },
      parent.context,
    );
    for (const item of [parent.context, child.context, child.layout]) {
      for (const [name, value] of Object.entries(item)) {
        if (typeof value === 'number') assert.ok(Number.isFinite(value), name + ' should be finite');
      }
    }
    if (child.layout.polygon) assert.ok(child.layout.polygon.points.every(Number.isFinite));
  }
});

test('overflowing percentage offsets cannot poison a zero-sized layer', () => {
  const { context } = draw({ width: '0', height: '0' });
  for (const side of ['left', 'top', 'right', 'bottom']) {
    const { layout } = draw(
      { position: 'absolute', width: '5px', height: '10px', [side]: '9'.repeat(400) + '%' },
      context,
    );
    assert.ok(layout[side] === undefined || Number.isFinite(layout[side]), side);
  }
});

test('invalid, flat, oversized and multi-colored triangles are not emitted as single fills', () => {
  const marker = {
    width: '0',
    height: '0',
    'border-left': '6px solid #abc',
    'border-top': '4px solid transparent',
    'border-bottom': '4px solid transparent',
  };
  for (const change of [
    { 'border-left': '0px solid #abc', 'border-right': '10px solid transparent' },
    { 'border-top': '65536px solid transparent', 'border-bottom': '65536px solid transparent' },
    { 'border-left': '65536px solid #abc', 'border-right': '1px solid transparent' },
    { 'border-left': '..px solid #abc' },
    { 'border-bottom': '1px solid #222' },
    { 'border-left': '6px solid transparent' },
    { 'border-left': '6px solid not-a-color' },
  ]) {
    const { layout } = draw({ ...marker, ...change });
    assert.equal(layout.polygon, undefined, JSON.stringify(change));
    assert.ok(layout.height <= 65536 && layout.width <= 65536);
  }
});

test('invalid transform lists leave boxes unchanged and repeated scaling stays bounded', () => {
  const initial = { width: '50px', height: '20px', position: 'absolute', left: '30px', background: '#f00' };
  const malformed = draw({ ...initial, transform: 'translate(8px, 5px) rotate(NaNdeg)' });
  assert.deepEqual(malformed.layout, box(initial));
  const style = { ...initial, width: '65536px', transform: 'translateX(65536px) scale(16) rotate(45deg)' };
  let parent;
  for (let i = 0; i < 200; i++) {
    const { layout, context } = draw(style, parent);
    assert.ok(layout.polygon.points.every((n) => Number.isFinite(n) && Math.abs(n) <= 65536));
    assert.equal(layout.width, 65536);
    assert.equal(context.scale, 16);
    assert.ok(Object.values(context).every((value) => typeof value === 'number'));
    parent = context;
  }
  assert.deepEqual(scaleText({ fontSize: 20, lineHeight: 72 }, 16), { fontSize: 256, lineHeight: 1024 });
  assert.deepEqual(scaleText({ fontSize: 12, lineHeight: 15 }, 0.01), { fontSize: 1, lineHeight: 1 });
});
