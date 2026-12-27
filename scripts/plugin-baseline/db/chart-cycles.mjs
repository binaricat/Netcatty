// Exercise real React mounting, measurement, hover and disposal without a browser.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { setImmediate as next } from 'node:timers/promises';
const host = resolve(process.env.NETCATTY_HOST_ROOT ?? resolve(import.meta.dirname, '../../..'));
const { createElement: h } = createRequire(resolve(host, 'package.json'))('react');
const sdk = resolve(host, 'packages/plugin-sdk/experiments/react-source');
const { probe } = await import(resolve(sdk, 'virtual-probe.mjs'));
const { PluginBiChart } = await import(resolve(sdk, 'runtime.mjs'));
const { chartModel } = await import(resolve(sdk, 'bi-model.mjs'));
const { chartScene } = await import(resolve(sdk, 'bi-scene.mjs'));
assert(global.gc, 'Use node --expose-gc');
const refs = [];
function cycle(i) {
  const data = Array.from({ length: 100 }, (_, j) => 1 + ((i + j) % 37));
  const series = [{ id: 'one', name: 'Revenue', data }];
  let clicks = 0;
  const props = { type: 'bar', yAxisLabel: '数量', series, onDatumClick: () => clicks++ };
  const page = probe(() => h(PluginBiChart, props), 'Stack');
  try {
    const id = [...page.nodes.values()].find((n) => n.events?.includes('pointermove')).id;
    page.send('measure', { measurements: [{ nodeId: id, left: 0, top: 0, width: 840, height: 280 }] });
    const drawn = [...page.nodes.values()].find((n) => n.props?.layout?.drawing?.length);
    assert(drawn);
    const rotated = [...page.nodes.values()].find((n) => n.props?.textRotationDeg === -90);
    assert(rotated);
    assert([...page.nodes.values()].some((n) => n.props?.textRotationDeg === -35));
    refs.push(new WeakRef(rotated.props));
    const scene = chartScene(chartModel(props), 840);
    const [x, y, , , x2, y2] = scene.hits[0].points;
    const at = { nodeId: id, x: (x + x2) / 2, y: (y + y2) / 2 };
    page.send('pointermove', at);
    page.send('pointerdown', at);
    if (i % 2) page.send('pointerup', at);
    assert.equal(clicks, i % 2);
    refs.push(...[data, props.onDatumClick, drawn.props.layout.drawing].map((value) => new WeakRef(value)));
  } finally {
    // Half the mounts are closed during a press, with a tooltip still visible.
    page.close();
  }
}
for (let i = 0; i < 100; i++) {
  cycle(i);
  if ((i + 1) % 10 === 0) {
    await next();
    global.gc();
    console.log(i + 1, process.memoryUsage().heapUsed);
  }
}
for (let i = 0; i < 4; i++) {
  await next();
  global.gc();
}
const retained = refs.filter((ref) => ref.deref() !== undefined).length;
console.log({ checked: refs.length, retained });
assert.equal(retained, 0);
