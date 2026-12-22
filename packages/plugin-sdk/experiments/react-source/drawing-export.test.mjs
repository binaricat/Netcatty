import test from 'node:test';
import assert from 'node:assert/strict';
import { chartSvg } from './bi-chart.mjs';
import { drawing } from './drawing.mjs';
import { canExportPng, drawingPng } from './drawing-export.mjs';

const route = {
  width: 180.25,
  height: 90,
  commands: drawing().stroke([10, 2, 30, 40], 0x0088aaff).dots([10, 2, 30, 40], 0x12345680, 3).build(),
  labels: [{ x: 3, y: 6, text: '路线', fontSize: 14, textAlign: 'center', width: 80, colorRgba: 0x111122ff }],
};
const flag = {
  width: 64,
  height: 64,
  commands: drawing().fill([3, 2, 52, 2, 4, 60], 0x005599ff).build(),
  labels: [{ x: 4, y: 5, width: 10, text: 'B', fontSize: 12, textAlign: 'right', colorRgba: 0xffffffff }],
};

function recording(t, bytes = Uint8Array.from({ length: 2051 }, (_, i) => i % 256)) {
  const calls = [];
  const state = {};
  const original = Object.getOwnPropertyDescriptor(globalThis, 'OffscreenCanvas');
  t.after(() => {
    if (original) Object.defineProperty(globalThis, 'OffscreenCanvas', original);
    else delete globalThis.OffscreenCanvas;
  });
  globalThis.OffscreenCanvas = class {
    constructor(w, h) {
      this.width = w;
      this.height = h;
      calls.push(['canvas', w, h, this]);
    }
    getContext(type) {
      assert.equal(type, '2d');
      return new Proxy(
        {},
        {
          get(target, name) {
            if (Object.hasOwn(target, name)) return target[name];
            if (name === 'createLinearGradient')
              return (...coords) => {
                const stops = [];
                return {
                  coords,
                  stops,
                  addColorStop(...args) {
                    stops.push(args);
                  },
                };
              };
            state.target = target;
            return (...args) => {
              calls.push([name, ...args, { ...target }]);
              if (state.fail === name) throw new Error('Simulated paint failure');
            };
          },
        },
      );
    }
    async convertToBlob({ type }) {
      assert.equal(type, 'image/png');
      return new Blob([bytes], { type });
    }
  };
  return {
    bytes,
    calls,
    state,
    closed() {
      for (const [kind, , , canvas] of calls)
        if (kind === 'canvas') assert.deepEqual([canvas.width, canvas.height], [0, 0]);
    },
  };
}

test('route export keeps scale, alpha, markers and CJK alignment while encoding across chunk boundaries', async (t) => {
  const probe = recording(t);
  assert.ok(canExportPng());
  const expected = 'data:image/png;base64,' + Buffer.from(probe.bytes).toString('base64');
  const url = await drawingPng(route, { backgroundRgba: 0x222233ff, maxBytes: expected.length });
  assert.equal(url, expected);
  assert.deepEqual(
    probe.calls.find((c) => c[0] === 'fillRect'),
    ['fillRect', 0, 0, 361, 180, { fillStyle: '#222233ff' }],
  );
  assert.ok(probe.calls.some((c) => c[0] === 'scale' && c[1] === 2 && c[2] === 2));
  const stroke = probe.calls.find((c) => c[0] === 'stroke').at(-1);
  assert.equal(stroke.strokeStyle, '#0088aaff');
  assert.equal(stroke.lineWidth, 1);
  assert.deepEqual(
    probe.calls.filter((c) => c[0] === 'arc').map((c) => [...c.slice(1, 4), c.at(-1).fillStyle]),
    [
      [10, 2, 3, '#12345680'],
      [30, 40, 3, '#12345680'],
    ],
  );
  const label = probe.calls.find((c) => c[0] === 'fillText');
  assert.deepEqual(label.slice(1, 4), ['路线', 43, 20]);
  assert.equal(label.at(-1).textAlign, 'center');
  await assert.rejects(drawingPng(route, { maxBytes: expected.length - 1 }), /limit/);
  probe.closed();
});

test('transparent flag fills once, uses right alignment and releases every canvas', async (t) => {
  const probe = recording(t);
  for (let i = 0; i < 100; i++) await drawingPng(flag, { backgroundRgba: 0, scale: 1 });
  assert.equal(probe.calls.filter((c) => c[0] === 'fill' && c.at(-1).fillStyle === '#005599ff').length, 100);
  assert.equal(probe.calls.find((c) => c[0] === 'fillRect').at(-1).fillStyle, '#00000000');
  const label = probe.calls.find((c) => c[0] === 'fillText');
  assert.deepEqual(label.slice(1, 4), ['B', 14, 17]);
  assert.equal(label.at(-1).textAlign, 'right');
  probe.closed();
});

test('invalid operations, dimensions and over-budget drawings fail closed', async (t) => {
  const probe = recording(t);
  for (const props of [
    { width: 0 },
    { height: Infinity },
    { width: 2048, height: 2048 },
    { commands: [{ kind: 'image', src: 'file:///invalid' }] },
    { commands: [{ kind: 'stroke', points: [0, 0, NaN, 2], colorRgba: 0 }] },
    { commands: [{ kind: 'dots', points: [0, 0], size: -1, colorRgba: 0 }] },
    { commands: [{ kind: 'dots', points: Array(4098).fill(1), colorRgba: 0 }] },
    { labels: [{ ...route.labels[0], text: 'a'.repeat(1025) }] },
    { labels: [{ ...route.labels[0], textAlign: 'justify' }] },
  ])
    await assert.rejects(drawingPng({ ...flag, ...props }), RangeError);
  probe.closed();
});

test('PNG label rotation uses the same scaled text anchor as regular text', async (t) => {
  const { calls } = recording(t);
  const label = { ...route.labels[0], textRotationDeg: -90 };
  await drawingPng({ ...route, labels: [label] });
  assert.deepEqual(calls.find((c) => c[0] === 'fillRotatedText').slice(1, 5), ['路线', 43, 20, -90]);
  await assert.rejects(drawingPng({ ...route, labels: [{ ...label, textRotationDeg: 181 }] }), RangeError);
});

const artwork = {
  width: 48,
  height: 48,
  commands: drawing()
    .fill([2, 32, 2, 4, 22, 4, 22, 32], 0xff0000ff, 0x0000ff80)
    .fill([26, 4, 46, 4, 46, 32, 26, 32], 0x00ff00ff, 0)
    .fill([1, 2, 2, 2, 3, 2], 0x334455ff, 0)
    .stroke([2, 36, 46, 36], 0x000000ff, 2, [2, 3])
    .stroke([2, 42, 46, 42], 0x000000ff, 2)
    .build(),
  labels: [],
};

test('PNG gradients follow the vertical bounds and only the requested stroke gets dashes', async (t) => {
  const probe = recording(t);
  await drawingPng(artwork);
  const styles = probe.calls.filter((c) => c[0] === 'fill').map((c) => c.at(-1).fillStyle);
  assert.deepEqual(styles[0].coords, [0, 4, 0, 32]);
  assert.deepEqual(styles[0].stops, [
    [0, '#ff0000ff'],
    [1, '#0000ff80'],
  ]);
  assert.deepEqual(styles[1].stops, [
    [0, '#00ff00ff'],
    [1, '#00000000'],
  ]);
  assert.equal(styles[2], '#334455ff');
  assert.equal(probe.state.target.fillStyle, '#ffffffff');
  assert.deepEqual(
    probe.calls.filter((c) => c[0] === 'setLineDash' || c[0] === 'stroke').map((c) => c.slice(0, -1)),
    [['setLineDash', [2, 3]], ['stroke'], ['setLineDash', []], ['stroke']],
  );
  probe.closed();
});

test('failed paint restores the fill and dash styles before releasing the canvas', async (t) => {
  const probe = recording(t);
  for (const name of ['fill', 'stroke']) {
    probe.state.fail = name;
    await assert.rejects(drawingPng(artwork), /Simulated paint failure/);
    assert.equal(probe.state.target.fillStyle, '#ffffffff');
    if (name === 'stroke') assert.deepEqual(probe.calls.at(-1).slice(0, 2), ['setLineDash', []]);
  }
  probe.closed();
});

test('SVG gradients have local references, distinct stops and no dash leakage', () => {
  const svg = chartSvg(artwork);
  assert.match(svg, /<linearGradient id="gradient-0" x1="0%" y1="0%" x2="0%" y2="100%">/);
  assert.match(svg, /<stop offset="0" stop-color="#ff0000ff"\/><stop offset="1" stop-color="#0000ff80"\/>/);
  assert.match(svg, /<stop offset="1" stop-color="#00000000"\/>/);
  assert.ok(svg.includes('fill="url(#gradient-0)"') && svg.includes('fill="url(#gradient-1)"'));
  const lines = svg.match(/<polyline [^>]*>/g);
  assert.match(lines[0], /stroke-dasharray="2 3"/);
  assert.doesNotMatch(lines[1], /stroke-dasharray/);
  assert.doesNotMatch(chartSvg(flag), /linearGradient|stroke-dasharray/);
});

test('both exports reject invalid paint combinations, unsafe values and excessive dash counts', async (t) => {
  const probe = recording(t);
  const fill = artwork.commands[0],
    stroke = artwork.commands.at(-1);
  for (const commands of [
    ...[
      null,
      [],
      [1],
      [1, 2, 3],
      [0, 1],
      [1, 1025],
      [NaN, 1],
      [1, Infinity],
      [1, '2" onclick="x'],
      Array(2),
    ].map((dash) => [{ ...stroke, dash }]),
    [{ ...stroke, dash: [1, 1], points: [0, 0, 1, 1, 2, 2] }],
    [{ ...stroke, dash: [1, 1], points: [0, 0, 3000, 3000] }],
    Array(9).fill({ ...stroke, dash: [1, 1], points: [0, 0, 4096, 0] }),
    [{ ...fill, dash: [1, 1] }],
    [{ ...stroke, endColorRgba: 0 }],
    [{ ...route.commands[1], endColorRgba: 0 }],
    ...[null, -1, NaN, 1.5, 0x100000000, '0" onload="x'].map((endColorRgba) => [{ ...fill, endColorRgba }]),
  ]) {
    const scene = { ...artwork, commands };
    assert.throws(() => chartSvg(scene), RangeError);
    await assert.rejects(drawingPng(scene), RangeError);
  }
  probe.closed();
});
