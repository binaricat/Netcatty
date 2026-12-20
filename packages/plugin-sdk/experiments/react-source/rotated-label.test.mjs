import assert from 'node:assert/strict';
import { test } from 'node:test';
import { box, typography } from './layout.mjs';
import { project, scaleText } from './projection.mjs';
import { rotatedLabel } from './rotated-label.mjs';

function label(degrees, value, scale = 1, extra = {}) {
  const style = {
    position: 'absolute', top: '0px', left: '0px', 'pointer-events': 'none',
    transform: 'translate(80px, 60px) translate(-50%, -50%) rotate(' + degrees + 'deg)',
    'font-size': '9.5px', 'font-family': 'monospace', 'line-height': '1.35',
    'white-space': 'nowrap', 'letter-spacing': '0.03em', padding: '1px 6px',
    border: '1px solid #456789', 'border-radius': '999px', background: '#ff0000',
    ...extra,
  };
  const layout = box(style);
  const view = project(layout, style, { scale });
  return rotatedLabel(style, scaleText(typography('span', style), scale), layout, value, scale);
}

test('a passive caption keeps its center when tilted, translated and zoomed', () => {
  for (const angle of [40.79, -72.08, 90, -90, 180]) {
    for (const scale of [0.1, 0.87, 1, 3]) {
      const { outer, label: text } = label(angle, 'NORTH', scale);
      assert.equal(outer.left, 80 * scale);
      assert.equal(outer.top, 60 * scale);
      assert.equal(text.textRotationDeg, angle);
      assert.equal(text.textAlign, 'center');
      const [fill, stroke] = outer.drawing;
      assert.equal(stroke.size, Math.max(0.25, scale));
      assert.deepEqual(stroke.points, [...fill.points, ...fill.points.slice(0, 2)]);
      for (let i = 0; i < fill.points.length; i += 2) {
        assert.ok(fill.points[i] > 0 && fill.points[i] < outer.width);
        assert.ok(fill.points[i + 1] > 0 && fill.points[i + 1] < outer.height);
      }
      const { left, top, width } = text.layout;
      const dx = left + width / 2 - outer.width / 2;
      const dy = top + text.fontSize - outer.height / 2;
      const rad = angle * Math.PI / 180;
      assert.ok(Math.abs(Math.cos(rad) * dx + Math.sin(rad) * dy) < 0.00001);
      assert.ok(Math.abs(Math.hypot(dx, dy) / scale - 3.0875) < 0.001);
    }
  }
});

test('other captions keep ordinary text and do not submit unsupported rotations', () => {
  for (const value of ['', 'one\ntwo', 'two\twords', 'q'.repeat(129)]) assert.equal(label(32, value), undefined);
  for (const style of [{ 'pointer-events': 'auto' }, { 'font-family': 'sans-serif' },
    { 'transform-origin': 'left' }, { 'white-space': 'normal' }, { width: '20px' }])
    assert.equal(label(32, 'NORTH', 1, style), undefined);
  assert.equal(label(0, 'NORTH'), undefined);
  assert.ok(label(32, '南北'));
});

test('an over-budget caption and its plate switch together and recover when shortened', async () => {
  const { createElement: h, useState } = await import('react');
  const { Text, Stack } = await import('../../dist/hostReconciler.js');
  const { probe } = await import('./virtual-probe.mjs');
  const { outer, label: inner } = label(-70, 'NORTH');
  const page = probe(() => {
    const [busy, toggle] = useState(true);
    return h(Stack, { onClick: () => toggle(!busy) },
      Array.from({ length: 32 }, (_, key) =>
        h(Text, { key, noWrap: true, textRotationDeg: 10 }, 'x'.repeat(busy ? 128 : 1))),
      h(Stack, { key: 'caption', layout: outer }, h(Text, inner, 'NORTH')));
  }, 'Stack');
  try {
    const plate = page.area.children.at(-1);
    const caption = plate.children[0];
    for (let i = 0; i < 5; i++) {
      assert.equal(caption.props.textRotationDeg, undefined);
      assert.equal(plate.props.layout.drawing, undefined);
      assert.equal(plate.props.layout.backgroundRgba, 0xff0000ff);
      assert.equal(plate.props.layout.left, outer.left);
      assert.equal(plate.props.layout.top, outer.top);
      assert.equal(caption.props.layout.absolute, undefined);
      assert.equal(caption.children[0].text, 'NORTH');
      page.send('click');
      assert.deepEqual(plate.props.layout, outer);
      assert.equal(caption.props.textRotationDeg, -70);
      assert.deepEqual(caption.props.layout, inner.layout);
      page.send('click');
    }
  } finally {
    page.close();
  }
});
