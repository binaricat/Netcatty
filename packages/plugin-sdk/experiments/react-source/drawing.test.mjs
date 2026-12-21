import test from 'node:test';
import assert from 'node:assert/strict';
import { drawing, linear, localPoint, nearestX, sampleLine, ticks, zoomAt } from './drawing.mjs';

test('linear and inverse handle time coordinates, flipped and degenerate axes', () => {
  const start = Date.UTC(2026, 11, 19, 12);
  const clock = linear([start, start + 60_000], [50, 850]);
  assert.equal(clock(start + 15_000), 250);
  assert.equal(clock.invert(650), start + 45_000);
  const y = linear([100, -100], [0, 160]);
  assert.equal(y(-25), 100);
  assert.equal(y.invert(100), -25);
  assert.equal(linear([2, 2], [10, 100])(2), 55);
  assert.equal(linear([1, 3], [2, 2]).invert(2), 2);
  assert.deepEqual(ticks([30, -10], 4), [30, 20, 10, 0, -10]);
  assert.deepEqual(ticks([7, 7]), [7]);
  assert.throws(() => linear([0, Infinity], [0, 1]), RangeError);
  assert.throws(() => ticks([0, 1], 129), RangeError);
});

test('wheel anchor stays fixed across offsets, descending domains and zoom limits', () => {
  const rect = { left: 92.5, top: -10, width: 400, height: 180 };
  const p = localPoint({ x: 192.5, y: 20 }, rect);
  assert.deepEqual(p, { x: 100, y: 30, width: 400, height: 180 });
  assert.deepEqual(localPoint({ clientX: 192.5, clientY: 20 }, rect), p);
  assert.equal(localPoint({ x: 0, y: 0 }, { ...rect, height: 0 }), undefined);
  assert.equal(localPoint({ x: 0, y: 0 }, { ...rect, height: Infinity }), undefined);
  for (const domain of [
    [0, 80],
    [80, 0],
  ]) {
    const anchor = linear(domain, [0, p.width]).invert(p.x);
    const half = zoomAt(domain, anchor, 2, domain);
    assert.equal(linear(half, [0, p.width])(anchor), p.x);
    assert.deepEqual(zoomAt(half, anchor, 0.1, domain), domain);
  }
  assert.deepEqual(zoomAt([10, 30], 30, 0.5, [0, 80]), [0, 40]);
  assert.deepEqual(zoomAt([50, 70], 50, 0.5, [0, 80]), [40, 80]);
  assert.throws(() => zoomAt([1, 2], 1, 0), RangeError);
  assert.throws(() => zoomAt([1, 2, 3], 1, 2), RangeError);
});

test('sample a large trace without losing spikes, endpoints, source order or precise hover', () => {
  const series = new Float64Array(200_000);
  for (let i = 0; i < 100_000; i++) {
    series[i * 2] = i;
    series[i * 2 + 1] = i === 6783 ? 1e7 : i === 6784 ? -1e7 : i;
  }
  const small = sampleLine(series, 514);
  assert.ok(small.length <= 1028);
  assert.deepEqual(small.slice(0, 2), [0, 0]);
  assert.deepEqual(small.slice(-2), [99_999, 99_999]);
  assert.ok(small.includes(1e7) && small.includes(-1e7));
  for (let i = 2; i < small.length; i += 2) assert.ok(small[i] > small[i - 2]);
  assert.equal(nearestX(series, 6783.6), 6784);
  assert.equal(nearestX(series, 40.5), 40);
  assert.equal(nearestX([], 1), -1);
  const descending = [9, 1, 7, 2, 3, 3, 0, 1];
  assert.equal(nearestX(descending, 11), 0);
  assert.equal(nearestX(descending, 6), 1);
  assert.equal(nearestX(descending, -1), 3);
  assert.throws(() => nearestX([1], 2), RangeError);
});

test('large strokes and area chunks share exactly one endpoint, independent points never repeat', () => {
  for (const n of [2045, 2046, 2047, 2048, 2049, 3072]) {
    const coords = Array.from({ length: n * 2 }, (_, i) => i);
    const commands = drawing().area(coords, -1, 0x44556677).stroke(coords, 0x445566ff, 1.5).build();
    assert.ok(commands.every((c) => c.points.length <= 4096));
    for (const kind of ['stroke', 'fill']) {
      const paths = commands.filter((c) => c.kind === kind);
      const result = [];
      for (const path of paths) {
        const flat = path.points;
        const line = kind === 'stroke' ? flat : flat.slice(0, -4);
        if (kind === 'fill') assert.deepEqual(flat.slice(-4), [line.at(-2), -1, line[0], -1]);
        if (result.length) assert.deepEqual(result.slice(-2), line.slice(0, 2));
        result.push(...line.slice(result.length ? 2 : 0));
      }
      assert.deepEqual(result, coords);
    }
  }
  const dots = Array.from({ length: 16384 }, (_, i) => i);
  const d = drawing().dots(dots, 0xfafafaff, 2);
  assert.equal(d.build().length, 4);
  assert.deepEqual(
    d.build().flatMap((c) => c.points),
    dots,
  );
  dots[0] = -100;
  assert.equal(d.build()[0].points[0], 0);
  assert.throws(() => d.dots([0, 0], 0), /budget/);
});

test('invalid paths, oversize values and command floods fail without corrupting the frame', () => {
  const d = drawing().fill([0, 0, 1, 2, 3, 0], 0);
  for (const fail of [
    () => d.stroke([0, 0], 1),
    () => d.dots([0, 0, 1], 1),
    () => d.dots([0, 0], 1, 0.1),
    () => d.dots([0, 0], -1),
    () => d.dots([NaN, 0], 0),
    () => d.dots([0, 65537], 0),
    () => d.area([0, 0, 1, 1], Infinity, 1),
    () => d.stroke([...Array(4096).fill(1), 0, NaN], 1),
    () => d.fill(Array(4098).fill(1), 0),
  ])
    assert.throws(fail, RangeError);
  assert.equal(d.build().length, 1);
  for (let i = 1; i < 128; i++) d.dots([0, 0], 0);
  assert.throws(() => d.dots([0, 0], 0), /budget/);
  assert.equal(d.build().length, 128);
});

test('fractional areas share a whole-pixel split, interpolated without losing source vertices', () => {
  for (const sign of [1, -1]) {
    const points = Array.from({ length: 3072 }, (_, i) => [sign * (i * 0.3 + 0.07), i * 2]).flat();
    const [a, b] = drawing().area(points, -1, 0xffffffff).build();
    const [x, y] = b.points;
    assert.ok(Number.isInteger(x));
    assert.ok(Math.abs(y - ((sign * x - 0.07) / 0.3) * 2) < 1e-8);
    assert.deepEqual(a.points.slice(-6, -4), [x, y]);
    assert.deepEqual([...a.points.slice(0, -6), ...b.points.slice(2, -4)], points);
  }
});

test('gradient fills and straight dashed strokes are bounded and snapshot their values', () => {
  const pen = drawing();
  const dash = [2, 3];
  const line = [0, 0, 10240, 0];
  pen.stroke(line, 0xff, 1, dash).area([0, 3, 2, 1], 4, 0xabcdef80, 0xabcdef00);
  dash[1] = 7;
  assert.deepEqual(pen.build(), [
    { kind: 'stroke', size: 1, colorRgba: 255, points: line, dash: [2, 3] },
    { kind: 'fill', colorRgba: 0xabcdef80, endColorRgba: 0xabcdef00, points: [0, 3, 2, 1, 2, 4, 0, 4] },
  ]);
  for (const invalid of [[0, 2], [1, 1025], [1, NaN], [1], [1, 1, 1], Object.assign(new Array(2), { 0: 1 })]) {
    assert.throws(() => pen.stroke(line, 0, 1, invalid), /pattern/);
  }
  assert.throws(() => pen.stroke([0, 0, 4096, 1], 0, 1, [1, 1]), /budget/);
  assert.throws(() => pen.stroke([0, 0, 1, 1, 2, 2], 0, 1, [1, 1]), /vertices/);
  assert.throws(() => pen.area(line, 4, 0, -1), /color/);
  assert.equal(pen.build().length, 2);
});
