import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement as h } from 'react';
import { PluginBiChart } from './runtime.mjs';
import { chartModel, formatBiValue } from './bi-model.mjs';
import { chartScene, hitTest } from './bi-scene.mjs';
import { batches, chartSvg } from './bi-chart.mjs';
import { probe } from './virtual-probe.mjs';

const input = {
  categories: ['<a>&', 'B', 'C'],
  series: [
    {
      id: 'one',
      name: 'Value',
      data: [2, -3, 8],
      points: [
        { x: 2, y: 3, label: 'A' },
        { x: 3, y: 7 },
      ],
    },
    { id: 'two', name: 'Trend', data: [0.2, null, 0.3], yAxis: 'right', format: 'percent', renderAs: 'line' },
  ],
};
test('chart formats, series identity, gaps, optional second axis and safe SVG', () => {
  for (const type of [
    'bar',
    'horizontal-bar',
    'stacked-bar',
    'line',
    'area',
    'combo',
    'pie',
    'donut',
    'funnel',
    'scatter',
  ]) {
    const scene = chartScene(chartModel({ ...input, type, showDataLabels: true, smooth: true }), 520);
    assert.ok(scene.hits.length >= 2, type);
    assert.ok(scene.commands.every((c) => c.points.length <= 4096 && c.points.every(Number.isFinite)));
    const target = scene.hits[0];
    const [x, y] = target.points;
    if (target.radius) assert.equal(hitTest(scene, { x, y }).seriesIndex, 0);
    assert.ok(!hitTest(scene, { x: -100, y: -100 }));
    const svg = chartSvg(scene);
    assert.ok(svg.startsWith('<svg') && svg.endsWith('</svg>'));
    assert.doesNotMatch(svg, /NaN|Infinity|<a>/);
    if (type === 'bar') assert.match(svg, /&lt;a&gt;&amp;/);
    if (type === 'combo') assert.ok(scene.labels.some((l) => l.text.endsWith('%')));
  }
  assert.equal(formatBiValue(0.32, 'percent'), '32.0%');
  assert.equal(formatBiValue(null), '--');
});
test('BI surface handles pointer cancellation, translated coordinates, filtering and unmount', () => {
  const clicks = [];
  const props = { ...input, type: 'bar', onDatumClick: (d) => clicks.push(d) };
  const page = probe(() => h(PluginBiChart, props), 'Stack');
  try {
    const id = [...page.nodes.values()].find((n) => n.events?.includes('pointermove')).id;
    assert.equal(page.area.props.layout.height, '100%');
    assert.equal(page.area.props.layout.clip, true);
    assert.equal(page.nodes.get(id).props.layout.height, chartModel(props).height);
    page.send('measure', { measurements: [{ nodeId: id, left: 42, top: 86, width: 520, height: 280 }] });
    const scene = chartScene(chartModel(props), 518);
    const [, y, , , x2, y2] = scene.hits[0].points;
    const event = { nodeId: id, x: 42 + 1 + x2 - 0.25, y: 86 + (y + y2) / 2 };
    page.send('pointerdown', event);
    page.send('pointercancel', event);
    page.send('pointerup', event);
    assert.equal(clicks.length, 0);
    for (let i = 0; i < 100; i++) {
      page.send('pointermove', event);
      page.send('mouseleave', { nodeId: id });
    }
    page.send('pointerdown', event);
    page.send('pointerup', event);
    assert.deepEqual(clicks, [scene.hits[0].detail]);
    const legend = page.cells()[0];
    page.send('click', { nodeId: legend.id });
    page.send('pointerdown', event);
    page.send('pointerup', event);
    assert.ok(clicks.every((d, i) => !i || d.seriesIndex === 1));
    assert.ok(page.peak() < 100);
  } finally {
    page.close();
  }
});
test('bar groups center the ink without an extra trailing gap', () => {
  const hits = (type, n) => chartScene(chartModel({
    type, categories: ['A'], series: Array.from({ length: n }, (_, i) => ({ name: String(i), data: [2] })),
  }), 500).hits.map(hit => hit.points);
  const [single] = hits('bar', 1);
  assert.equal(single[2] - single[0], 62.5);
  const [a, b] = hits('bar', 2);
  assert.equal(b[0] - a[2], 1.5);
  assert.equal(a[0] + b[2], single[0] + single[2]);
  const [c, d] = hits('stacked-bar', 2);
  assert.equal(c[2] - c[0], 48);
  assert.equal(c[0], d[0]);
  const [e, f] = hits('horizontal-bar', 2);
  assert.equal(f[1] - e[5], 1.5);
});

test('large series stay within command, coordinate and input limits', () => {
  const model = chartModel({
    type: 'bar',
    series: Array.from({ length: 14 }, (_, i) => ({ id: String(i), data: Array(550).fill(3) })),
  });
  const groups = batches(chartScene(model, 960).commands);
  assert.equal(model.series.length, 12);
  assert.equal(model.categories.length, 500);
  assert.ok(groups.length > 1);
  assert.ok(groups.every((g) => g.length <= 128 && g.reduce((s, c) => s + c.points.length, 0) <= 16384));
});
test('smoothing preserves all live samples within one view, including separated runs', () => {
  for (const type of ['area', 'combo', 'line']) {
    for (const gap of [0, 17]) {
      const model = chartModel({
        type,
        smooth: true,
        showDataLabels: true,
        series: Array.from({ length: 12 }, (_, i) => ({
          id: String(i),
          renderAs: type === 'combo' && i === 0 ? 'bar' : 'area',
          data: Array.from({ length: 500 }, (_, j) => (gap && j % gap === 0 ? null : Math.cos(i + j))),
        })),
      });
      const scene = chartScene(model, 960);
      assert.equal(scene.hits.length, 12 * (gap ? 470 : 500));
      assert.ok(batches(scene.commands).length > 1);
      assert.ok(scene.commands.every((c) => c.points.length <= 4096));
    }
  }
});
test('PNG is single-flight, uses a safe filename and does not save after unmount', async (t) => {
  const old = Object.getOwnPropertyDescriptor(globalThis, 'OffscreenCanvas');
  t.after(() => {
    if (old) Object.defineProperty(globalThis, 'OffscreenCanvas', old);
    else delete globalThis.OffscreenCanvas;
  });
  const pending = [];
  globalThis.OffscreenCanvas = class {
    getContext() {
      return {
        fillRect() {},
        scale() {},
        beginPath() {},
        moveTo() {},
        lineTo() {},
        fill() {},
        stroke() {},
        setLineDash() {},
        fillText() {},
        arc() {},
      };
    }
    convertToBlob() {
      return new Promise((resolve) => pending.push(() => resolve(new Blob(['test'], { type: 'image/png' }))));
    }
  };
  const results = [];
  const page = probe(
    () =>
      h(PluginBiChart, {
        type: 'bar',
        title: '../Revenue chart',
        series: [{ id: '1', data: [3] }],
        onExportPng: (v) => results.push(v),
      }),
    'Stack',
  );
  const area = [...page.nodes.values()].find((n) => n.events?.includes('pointermove'));
  page.send('measure', { measurements: [{ nodeId: area.id, left: 0, top: 0, width: 520, height: 280 }] });
  const click = () =>
    page.send('click', { nodeId: page.cells().find((n) => n.props?.title === 'Export PNG').id });
  click();
  click();
  assert.equal(pending.length, 1);
  pending.shift()();
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(results, [
    {
      suggestedName: 'revenue-chart.png',
      dataUrl: 'data:image/png;base64,dGVzdA==',
      downloadedByHost: false,
    },
  ]);
  click();
  page.close();
  pending.shift()();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(results.length, 1);
});

test('grid marks are grouped, optional, and cannot crowd out dense data', () => {
  const input = { type: 'bar', categories: ['A', 'B'], series: [{ name: 'N', data: [2, 4] }] };
  const paths = (p) =>
    chartScene(chartModel(p), 400).commands.filter((c) => c.dash);
  const lines = paths(input);
  assert.ok(lines.length > 0 && lines.length < 12);
  for (const line of lines) {
    assert.equal(line.kind, 'stroke');
    assert.equal(line.points.length, 4);
    assert.deepEqual(line.dash, [2, 3]);
  }
  const wide = chartScene(chartModel(input), 12000);
  assert.equal(wide.commands.some(c => c.dash), false);
  assert.equal(wide.hits.length, 2);
  assert.equal(paths({ ...input, showGrid: false }).length, 0);
});

test('axis titles turn about their own midpoint and dense category labels use the same SVG anchors', () => {
  const scene = chartScene(
    chartModel({
      ...input,
      type: 'combo',
      categories: Array.from({ length: 10 }, (_, i) => 'item' + i),
      yAxisLabel: '数量',
      yAxisRightLabel: 'Income',
      xAxisLabel: 'Item',
    }),
    460,
  );
  for (const [title, angle, anchor] of [
    ['数量', -90, 14],
    ['Income', 90, 448],
  ]) {
    const label = scene.labels.find((l) => l.text === title);
    assert.equal(label.textRotationDeg, angle);
    assert.equal(label.x + label.width / 2, anchor);
    assert.ok(chartSvg(scene).includes(`transform="rotate(${angle} ${anchor} ${label.y + label.fontSize})"`));
  }
  assert.ok(scene.labels.some((l) => l.text === 'item9' && l.textRotationDeg === -35));
  assert.throws(
    () => chartSvg({ ...scene, labels: [{ ...scene.labels[0], textRotationDeg: '" onload="x' }] }),
    RangeError,
  );
});
