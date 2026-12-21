// A dashboard can retain offscreen cards. Check the actual tree after
// incremental changes, not just the new paths in each message.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { Stack } from '../../dist/hostReconciler.js';
import { PluginBiChart } from './runtime.mjs';
import { probe } from './virtual-probe.mjs';

const chart = {
  type: 'bar',
  categories: ['A', 'B'],
  series: [{ id: 's', name: 'Value', data: [-1, 7] }],
  showGrid: true,
  height: 300,
};

test('a page of 24 full-width charts keeps every trace and automatically restores dashed grids', () => {
  const page = probe(() => h(Stack, {}, Array.from({ length: 24 }, (_, key) =>
    h(PluginBiChart, { key, ...chart }))), 'Stack');
  try {
    const targets = [...page.nodes.values()].filter((n) => n.events?.includes('measure'));
    assert.equal(targets.length, 24);
    function resize(width) {
      page.send('measure', {
        measurements: targets.map((n, index) => ({
          nodeId: n.id, left: 0, top: index * 300, width, height: 300,
        })),
      });
      const commands = [...page.nodes.values()].flatMap((n) => n.props?.layout?.drawing ?? []);
      const dashed = commands.filter((c) => c.dash);
      const pieces = dashed.reduce((sum, { points: [x1, y1, x2, y2], dash: [a, b] }) =>
        sum + Math.ceil(Math.hypot(x2 - x1, y2 - y1) / (a + b)), 0);
      assert.ok(pieces > 0 && pieces <= 16384);
      return { count: commands.length, dashed: dashed.length };
    }
    const narrow = resize(680);
    for (let i = 0; i < 5; i++) {
      const wide = resize(1100);
      assert.ok(wide.dashed < narrow.dashed);
      assert.equal(wide.count, narrow.count);
      assert.deepEqual(resize(680), narrow);
    }
  } finally {
    page.close();
  }
});
