import { gcTest } from './gc-test.mjs';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join, delimiter } from 'node:path';
import test from 'node:test';
import { tsImport } from 'tsx/esm/api';
import { createElement as h } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { registerHostReactView, usePluginViewport } from '../../dist/hostReconciler.js';
import { PluginMetricChart } from './runtime.mjs';
import { metricModel, formatMetricValue, geometry, hoverSnapshot, bars } from './metric-chart-model.mjs';

const original = await tsImport(
  '../../../../components/plugins/primitives/PluginMetricChart.tsx',
  import.meta.url,
);
function withChart(props, check) {
  let frame, send;
  const view = registerHostReactView(
    {
      postMessage(_, msg) {
        frame = msg;
      },
      onDidReceiveMessage(_, cb) {
        send = cb;
        return {
          dispose() {
            send = null;
          },
        };
      },
    },
    'probe',
    () => {
      const viewport = usePluginViewport();
      return h(PluginMetricChart, typeof props === 'function' ? props(viewport) : props);
    },
  );
  const instanceId = 'one';
  try {
    send({ kind: 'host-ui.open', instanceId });
    const root = frame.ops[0].node;
    const surface = root.children.find((node) => node.events.includes('measure'));
    let eventId = 0;
    function emit(type, fields) {
      const nodeId = surface.id;
      send({ kind: 'host-ui.event', instanceId, event: { eventId: ++eventId, type, nodeId, ...fields } });
      return frame;
    }
    const measure = (width) =>
      emit('measure', {
        measurements: [{ nodeId: surface.id, width, height: surface.props.layout.height, left: 12, top: 7 }],
      });
    function refresh(width) {
      send({ kind: 'host-ui.viewport', instanceId, width, height: 500 });
      return frame;
    }
    check({ root, surface, measure, emit, refresh });
    send({ kind: 'host-ui.close', instanceId });
  } finally {
    view.dispose();
  }
  assert.equal(send, null);
}
function* tree(n) {
  if (!n) return;
  yield n;
  for (const c of n.children ?? []) yield* tree(c);
}
const inserted = (frame) => frame.ops.flatMap((op) => [...tree(op.node)]);
const commands = (frame) => [...frame.ops, ...inserted(frame)].flatMap(
  (node) => node.props?.layout?.drawing ?? [],
);
const isTrace = (c) => c.kind === 'stroke' && !c.dash;
const isRule = (node) => {
  const layout = node.props?.layout;
  return layout?.border === 'top' || !!layout?.drawing?.[0]?.dash;
};
const onlyPointer = (frame) => commands(frame).every((c) => c.kind === 'dots' || c.dash);
function compareReference(props) {
  // Compare the unmodified renderer's own path/label output at its default
  // SSR viewport, rather than reusing SDK geometry to generate expectations.
  const svg = renderToStaticMarkup(h(original.PluginMetricChart, props));
  // For text wider than Electron's fixed 46px slot, add only the
  // missing label width. Keep plot width and all sample offsets equal.
  const extra = Math.max(
    0,
    ...[...svg.matchAll(/<text x="46" [^>]+>([^<]+)<\/text>/g)].map(([, label]) => label.length * 6 - 46),
  );
  const reference = [...svg.matchAll(/<path d="([^"]+)" fill="([^"]+)"/g)]
    .map(([, d, fill]) => ({
      kind: fill === 'none' ? 'stroke' : 'fill',
      points: d
        .match(/-?\d+(?:\.\d+)?/g)
        .map((n, i) => (i % 2 || !extra ? Number(n) : Number((Number(n) + extra).toFixed(2)))),
    }))
    .filter((c) => c.points.length > 2);
  const circles = [...svg.matchAll(/<circle cx="([^"]+)" cy="([^"]+)" r="([^"]+)"/g)].map(([, x, y, r]) => [
    Number(x) + extra,
    Number(y),
    Number(r),
  ]);
  withChart(props, ({ root, surface, measure, emit }) => {
    const frame = surface ? measure(360 + extra) : { ops: [] };
    const lines = commands(frame).filter((c) => !c.dash);
    assert.deepEqual(
      lines.filter((c) => c.kind !== 'dots').map(({ kind, points }) => ({ kind, points })),
      reference,
    );
    assert.deepEqual(
      lines.filter((c) => c.kind === 'dots').map((c) => [...c.points, c.size]),
      circles,
    );
    const labels = [...tree(root), ...inserted(frame)].map((n) => n.text).filter(Boolean);
    for (const [, txt] of svg.matchAll(/<text[^>]*>([^<]+)<\/text>/g)) assert.ok(labels.includes(txt), txt);
    if (surface && props.interactive && circles.length) {
      const [x, y] = circles[0];
      const move = emit('pointermove', { x: 12 + x, y: 7 + y, buttons: 0 });
      assert.ok(commands(move).some((c) => c.kind === 'dots' && c.points[0] === x && c.points[1] === y));
      assert.ok(onlyPointer(move));
      const leave = emit('mouseleave');
      assert.ok(leave.ops.some((o) => o.op === 'remove'));
    }
  });
}

const sample = (at, value) => ({ at, value });
const input = {
  height: 170,
  interactive: true,
  endAt: 30000,
  rangeMs: 30000,
  intervalMs: 1000,
  thresholds: [
    { tone: 'warning', value: 65, label: 'Warn' },
    { tone: 'critical', value: 91, label: 'Crit' },
  ],
  series: [
    {
      label: 'Riverside',
      unit: '%',
      color: 'primary',
      points: [
        sample(0, 10),
        sample(2000, 11),
        sample(3000, null),
        sample(4000, 17),
        sample(5000, 13),
        sample(30000, 15),
      ],
    },
    { label: 'Garden', unit: '%', points: [sample(0, 94), sample(500, 91), sample(600, 90)] },
  ],
};

test('area, line, sparkline, discontinuities and latest markers have the V1 SVG geometry', () => {
  for (const variant of ['area', 'line', 'sparkline']) compareReference({ ...input, variant });
  compareReference({
    series: [{ points: Array.from({ length: 2000 }, (_, i) => sample(i, Math.cos(i * 1.2))) }],
  });
  compareReference({ height: 1, series: [], endAt: 10 });
});
test('units are identical to the original renderer including boundaries and invalid values', () => {
  for (const unit of ['', '%', 'ms', 'bytes', 'bytes/s', 'temp', 'count'])
    for (const value of [null, NaN, -1024, 0, 1.25, 98, 100, 999, 1000, 1024, 1024 ** 2, 1024 ** 3]) {
      assert.equal(formatMetricValue(value, unit), original.formatMetricValue(value, unit));
    }
});
test('hover chooses later ties, ignores holes, clears in padding, does not resend plot or subscribe passive sparklines', () => {
  const model = metricModel(input),
    box = geometry(model, 364);
  assert.equal(hoverSnapshot(model, box, box.left - 1), undefined);
  assert.equal(hoverSnapshot(model, box, box.x(16000)), undefined);
  assert.equal(hoverSnapshot(model, box, box.x(3000)).at, 4000);
  withChart(input, ({ measure, emit }) => {
    const frame = measure(364);
    assert.equal(commands(frame).filter(isTrace).length, 3);
    const hover = emit('pointermove', { x: box.right + 12, y: 30, buttons: 0 });
    const labels = inserted(hover).map((n) => n.text);
    assert.ok(labels.includes('15.0%') && labels.includes('--'));
    const hoverAgain = emit('pointermove', { x: box.left + 12, y: 30, buttons: 0 });
    assert.ok(onlyPointer(hoverAgain));
    assert.ok(emit('pointermove', { x: 15, y: 35, buttons: 0 }).ops.some((o) => o.op === 'remove'));
    assert.notDeepEqual(commands(measure(604)), commands(frame));
  });
  withChart({ variant: 'sparkline', series: input.series }, ({ measure, surface }) => {
    assert.deepEqual(surface.events, ['measure']);
    assert.ok(!JSON.stringify(measure(250)).includes('pointermove'));
  });
  withChart({ variant: 'sparkline', series: [] }, ({ surface }) => assert.equal(surface, undefined));
});
test('long rate axes keep all significant digits, shorter labels retain the original plot area', () => {
  const props = {
    max: 16.125 * 1024,
    series: [{ unit: 'bytes/s', points: [sample(0, 901), sample(500, 4400)] }],
  };
  const model = metricModel(props);
  for (const width of [260, 360, 804]) {
    const box = geometry(model, width);
    assert.deepEqual(box.labels, ['16.1 KiB/s', '8.1 KiB/s', '0 B/s']);
    assert.equal(box.left, 66);
    assert.equal(box.right, width - 12);
    assert.equal(geometry(metricModel(input), width).left, 52);
    withChart(props, ({ measure }) => {
      const labels = inserted(measure(width)).filter((n) =>
        n.children?.some((c) => box.labels.includes(c.text)),
      );
      assert.equal(labels.length, 3);
      for (const label of labels) assert.equal(label.props.layout.width, 60);
    });
  }
  compareReference(props);
});

test('tiny nonzero ranges keep the V1 axis positions independent of sample scaling', () => {
  const props = { min: 0, max: 1e-12, height: 160, series: [{ points: [sample(0, 1e-12)] }] };
  const svg = renderToStaticMarkup(h(original.PluginMetricChart, props));
  const expected = [...svg.matchAll(/<line [^>]*y1="([^"]+)"/g)].map((m) => Number(m[1]));
  assert.equal(expected.length, 3);
  withChart(props, ({ measure }) => {
    const nodes = inserted(measure(360));
    const grid = nodes.filter(isRule);
    const labels = nodes.filter((n) => n.props?.textAlign === 'right' && n.props.layout.left === 0);
    const positions = grid.map(({ props: { layout } }) => layout.drawing?.[0].points[1] ?? layout.top + 0.5);
    assert.deepEqual(positions, expected);
    assert.deepEqual(labels.map((n) => n.props.layout.top + 6), expected);
  });
});

test('one V1 top-to-bottom gradient per continuous area, no bands or fills across gaps', () => {
  for (const variant of ['area', 'sparkline', 'line']) {
    const props = { ...input, variant };
    const svg = renderToStaticMarkup(h(original.PluginMetricChart, props));
    const stops = [...svg.matchAll(/stop-opacity="([^"]+)"/g)].map((m) => Math.round(255 * Number(m[1])));
    const areas = [...svg.matchAll(/<path [^>]*fill="url/g)].length;
    assert.equal(areas, variant === 'line' ? 0 : 3);
    withChart(props, ({ measure }) => {
      const frame = measure(804);
      const fills = commands(frame).filter((c) => c.kind === 'fill');
      assert.equal(fills.length, areas);
      for (const fill of fills) {
        assert.equal(fill.colorRgba % 256, stops[0]);
        assert.equal(fill.endColorRgba % 256, stops[1]);
        assert.equal(fill.colorRgba >>> 8, fill.endColorRgba >>> 8);
      }
      assert.equal(commands(frame).filter(isTrace).length, 3);
    });
  }
});

test('grid, threshold and hover dashes keep both fractional SVG endpoints in plot space', () => {
  withChart(input, ({ measure, emit }) => {
    const frame = measure(360);
    const svg = renderToStaticMarkup(h(original.PluginMetricChart, input));
    const expected = [...svg.matchAll(/<line x1="([^"]+)" y1="([^"]+)" x2="([^"]+)" y2="([^"]+)"/g)]
      .map((m) => m.slice(1).map(Number));
    assert.equal(expected.length, 5);
    assert.ok(expected.some(([, y]) => !Number.isInteger(y * 2)));
    const rules = inserted(frame).filter(isRule);
    assert.equal(rules.length, 5);
    const dashes = rules.map((n) => n.props.layout.drawing?.[0]);
    assert.equal(dashes[2], undefined);
    for (const i of [0, 1, 3, 4]) {
      assert.equal(dashes[i].kind, 'stroke');
      assert.deepEqual(dashes[i].dash, i < 2 ? [2, 3] : [4, 3]);
      assert.deepEqual(dashes[i].points, expected[i]);
      assert.equal(rules[i].props.layout.top, 0);
      assert.equal(rules[i].props.layout.left, 0);
    }
    const hover = emit('pointermove', { x: 84, y: 26, buttons: 0 });
    const guide = inserted(hover).find(isRule);
    const guideLine = guide.props.layout.drawing[0];
    const [left, , right] = expected[0];
    const x = left + (input.series[0].points[1].at / input.rangeMs) * (right - left);
    assert.equal(guide.props.layout.left, 0);
    assert.deepEqual(guideLine.points, [x, expected[0][1], x, expected[2][1]]);
    assert.deepEqual(guideLine.dash, [2, 2]);
    assert(emit('mouseleave').ops.some((op) => op.op === 'remove'));
  });
  for (const [length, expected] of [[1636, 10], [2048 * 5, 10], [2048 * 5 + 1, 8], [2048 * 7 + 1, 0]])
    withChart({ ...input, thresholds: Array(8).fill(input.thresholds[0]) }, ({ measure }) => {
      const rules = inserted(measure(length + 64)).filter(isRule);
      assert.equal(rules.length, 11);
      const dashes = rules.flatMap((n) => n.props.layout.drawing ?? []);
      assert.equal(dashes.length, expected);
      assert.equal(rules.filter((n) => n.props.layout.border === 'top').length, 11 - expected);
      assert.equal(dashes.reduce((count, c) => count + c.points.length, 0), expected * 4);
    });
});

test('100 live updates and hovers do not resend static grid or threshold paths', () => {
  const live = (viewport) => ({
    ...input,
    series: [{ unit: '%', points: [sample(0, 10), sample(500, (viewport?.width ?? 0) % 100)] }],
  });
  withChart(live, ({ measure, refresh, emit }) => {
    const initial = measure(804);
    const guides = inserted(initial).filter(isRule).map((n) => n.id);
    assert.equal(guides.length, 5);
    for (let i = 1; i <= 100; i++) {
      const updates = refresh(804 + i);
      assert.ok(updates.ops.length > 0);
      assert(!updates.ops.some((op) => guides.includes(op.nodeId)));
      assert(!inserted(updates).some(isRule));
      const hover = emit('pointermove', { x: 64, y: 26, buttons: 0 });
      assert(!hover.ops.some((op) => guides.includes(op.nodeId)));
      assert.ok(onlyPointer(hover));
      assert(emit('mouseleave').ops.some((op) => op.op === 'remove'));
    }
  });
});

gcTest(import.meta.filename, '100 mounts release all gradient and dashed paths', async () => {
  const paths = [];
  for (let i = 0; i < 100; i++)
    withChart(input, ({ measure }) => {
      for (const n of inserted(measure(804))) {
        const layout = n.props?.layout;
        for (const c of layout?.drawing ?? [])
          if (c.dash || c.endColorRgba !== undefined) paths.push(new WeakRef(c.points));
      }
    });
  assert.equal(paths.length, 700);
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setImmediate(resolve));
    global.gc();
  }
  assert.equal(paths.filter((ref) => ref.deref()).length, 0);
});

test('bar columns, empty state, malformed samples and dense segmented paths are bounded', () => {
  const p = {
    variant: 'bar',
    series: [{ points: Array.from({ length: 96 }, (_, i) => sample(i * 100, i % 3)) }],
  };
  const m = metricModel(p);
  assert.equal(bars(m, geometry(m, 300)).length, 48);
  withChart(p, ({ measure }) =>
    assert.equal(inserted(measure(300)).filter((n) => n.props?.layout?.radiusPx === 1.5).length, 48),
  );
  withChart({ series: [], emptyText: 'Not yet' }, ({ measure }) =>
    assert.ok(inserted(measure(250)).some((n) => n.text === 'Not yet')),
  );
  const dense = {
    height: Infinity,
    thresholds: Array(90).fill(input.thresholds[0]),
    series: Array(30).fill({
      points: [
        ...Array.from({ length: 4000 }, (_, i) => sample(i, i % 3 === 0 ? null : i)),
        {},
        sample(Infinity, 0),
        sample(5000, NaN),
      ],
    }),
  };
  const model = metricModel(dense);
  assert.equal(model.series.length, 16);
  assert.equal(model.thresholds.length, 8);
  assert.ok(model.series.every((s) => s.points.length <= 2000));
  withChart(dense, ({ measure }) => {
    const frame = measure(360);
    const ops = commands(frame);
    assert.ok(ops.every((c) => c.points.every(Number.isFinite) && c.points.length <= 4096));
    assert.ok(ops.reduce((n, c) => n + c.points.length, 0) <= 65536);
    assert.ok(inserted(frame).every((n) => (n.props?.layout?.drawing?.length ?? 0) <= 128));
  });
});
const roots = process.env.NETCATTY_METRIC_REFERENCE;
if (roots)
  for (const root of roots.split(delimiter))
    for (const theme of ['dark', 'light']) {
      test('unmodified V1 snapshots: ' + root + '/' + theme, () => {
        const folder = join(root, theme);
        let count = 0;
        function walk(n) {
          if (!n || typeof n !== 'object') return;
          if (n.attributes?.['data-plugin-widget'] === 'metric-chart') {
            compareReference(JSON.parse(n.attributes['data-plugin-widget-props']));
            count++;
          }
          for (const child of Object.values(n)) walk(child);
        }
        for (const file of readdirSync(folder).filter((f) => f.endsWith('.json')))
          walk(JSON.parse(readFileSync(join(folder, file), 'utf8')));
        assert.ok(count >= 14, count + ' charts');
      });
    }
