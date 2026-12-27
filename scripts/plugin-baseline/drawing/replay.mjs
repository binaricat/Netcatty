// node --expose-gc scripts/plugin-baseline/drawing/replay.mjs
// Build only the two local, offline examples. Replay the actual bundled
// workers, not approximations of their JSX, against synthetic host events.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { mkdir, mkdtemp, writeFile } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { setImmediate as turn } from 'node:timers/promises';

assert.ok(global.gc, 'Run with --expose-gc');
const here = import.meta.dirname;
const root = resolve(here, '../../..');
const host = resolve(process.env.NETCATTY_HOST_ROOT || root);
const require = createRequire(join(host, 'package.json'));
const Ajv = require('ajv/dist/2020.js');
const schema = require('./packages/plugin-contract/schema/plugin-contract.schema.json');
const validate = new Ajv({ strict: false }).compile({ $defs: schema.$defs, $ref: '#/$defs/LayoutProps' });
const parent = join(root, 'target/plugin-baseline');
await mkdir(parent, { recursive: true });
const out = await mkdtemp(join(parent, 'drawing.'));
console.log('Packages and results:', out);
const build = join(host, 'packages/plugin-sdk/experiments/react-source/build.mjs');

function verifyLayout(layout) {
  if (!validate(layout)) assert.fail(JSON.stringify(validate.errors));
  const ops = layout.drawing ?? [];
  assert.ok(ops.reduce((sum, cmd) => sum + cmd.points.length, 0) <= 16384);
  for (const op of ops) {
    assert.equal(op.points.length % 2, 0);
    assert.ok(op.points.length >= { stroke: 4, fill: 6, dots: 2 }[op.kind]);
  }
}

function contents(tree) {
  assert.ok(['Stack', 'Text', 'text'].includes(tree.kind), 'only ordinary elements');
  return [tree, ...(tree.children ?? []).flatMap(contents)];
}

async function replay(name) {
  const pkg = join(out, name + '.ncpkg');
  execFileSync(process.execPath, [build, join(here, name), pkg], { stdio: 'inherit' });
  const code = execFileSync('unzip', ['-p', pkg, 'browser.js']);
  const { default: plugin } = await import('data:text/javascript;base64,' + code.toString('base64'));
  let receive, registration, last;
  await plugin.activate({
    views: {
      onDidReceiveMessage(id, callback) {
        assert.equal(id, 'com.netcatty.' + name + '-probe.vault');
        receive = callback;
        return {
          dispose() {
            receive = null;
          },
        };
      },
      postMessage(_, msg) {
        last = msg;
      },
    },
    subscriptions: {
      add(s) {
        registration = s;
      },
    },
    environment: { theme: 'dark' },
  });
  const refs = [];
  let maxInitial = 0,
    maxHover = 0;
  function cycle(i) {
    const instanceId = 'offline' + i;
    let sequence = 0;
    const send = (kind, event) => {
      last = null;
      receive({ instanceId, kind: 'host-ui.' + kind, event });
      if (kind === 'close') {
        assert.equal(last, null);
        return;
      }
      assert.equal(last.instanceId, instanceId);
      assert.equal(last.sequence, ++sequence);
      assert.equal(last.acknowledgedEvent, event?.eventId ?? 0);
      for (const op of last.ops) {
        const nodes = op.node ? contents(op.node) : [op];
        for (const node of nodes) {
          const layout = node.props?.layout;
          if (layout) verifyLayout(layout);
        }
      }
      return last.ops;
    };
    const nodes = contents(send('open')[0].node);
    if (name === 'orbit') {
      const captions = nodes.filter(n => n.props?.textRotationDeg);
      assert.deepEqual(captions.map(n => n.props.textRotationDeg), [45, -45]);
      assert.deepEqual(captions.map(n => n.children[0].text), ['NW', 'NE']);
    }
    const surfaces = nodes.filter((n) => n.events?.includes('measure'));
    assert.equal(surfaces.length, 1);
    const nodeId = surfaces[0].id;
    assert.ok(nodes.some((n) => n.text === 'Ready 1x'));
    let count = 0;
    const emit = (type, payload = {}) => send('event', { nodeId, eventId: ++count, type, ...payload });
    const box = { nodeId, left: 12.5, top: 32, width: i % 2 ? 300 : 680, height: 172 };
    const measure = () => emit('measure', { measurements: [box] });
    const initial = measure();
    const first = initial.find((op) => op.op === 'insert').node;
    const events = initial.find((op) => op.nodeId === nodeId).events;
    for (const event of ['measure', 'pointermove', 'mouseleave', 'wheel']) assert.ok(events.includes(event));
    const commands = first.props.layout.drawing;
    refs.push(new WeakRef(commands));
    const countVertices = (kind) =>
      commands.filter((c) => c.kind === kind).reduce((n, c) => n + c.points.length / 2, 0);
    if (name === 'ridge') {
      // One shared endpoint per joined path. The two closing bottom
      // vertices on each area must not discard any original sample.
      const fills = commands.filter((c) => c.kind === 'fill');
      assert.ok(Number.isInteger(fills[1].points[0]), 'unsealed area boundary');
      assert.ok([3072 + 1 + 4, 3072 + 2 + 4].includes(countVertices('fill')));
      assert.equal(countVertices('stroke'), 3072 + 1 + 10);
      assert.ok(contents(first).some((n) => n.text === '0 km'));
    } else {
      assert.equal(commands[0].endColorRgba, 0x5279aaff);
      assert.deepEqual(commands[1].dash, [6, 4]);
      assert.equal(countVertices('dots'), 4608);
      assert.ok(contents(first).some((n) => n.text === 'E'));
    }
    const bytes = () => Buffer.byteLength(JSON.stringify(last));
    maxInitial = Math.max(maxInitial, bytes());
    assert.deepEqual(measure(), [], 'identical measurement must not retransmit');
    const at = { x: box.left + box.width / 2, y: box.top + box.height / 2, buttons: 0 };
    const hover = emit('pointermove', at);
    maxHover = Math.max(maxHover, bytes());
    assert.ok(hover.some((op) => op.text?.startsWith('Hover 1x')));
    const overlay = hover.find((op) => op.op === 'insert').node.props.layout.drawing;
    const marker = overlay.find((c) => c.kind === 'dots');
    assert.equal(marker.colorRgba, 0xf43f5eff);
    assert.ok(Math.abs(marker.points[0] - box.width / 2) < 12, 'local hover near pointer');
    if (name === 'orbit') assert.ok(Math.abs(marker.points[1] - 86) < 12);
    assert.deepEqual(emit('pointermove', at), []);
    const clear = emit('mouseleave');
    assert.ok(clear.some((op) => op.op === 'remove'));
    assert.ok(clear.some((op) => op.text === 'Ready 1x'));
    const zoom = emit('wheel', { ...at, deltaY: -40 });
    assert.ok(zoom.some((op) => op.text === 'Ready 2x'));
    const repaint = (ops) => ops.find((op) => op.nodeId === first.id).props.layout.drawing;
    assert.notDeepEqual(repaint(zoom), commands);
    const reset = emit('wheel', { ...at, deltaY: 40 });
    assert.ok(reset.some((op) => op.text === 'Ready 1x'));
    assert.deepEqual(repaint(reset), commands);
    box.left += 100;
    assert.deepEqual(measure(), [], 'only the origin changed');
    box.width += 83;
    assert.notDeepEqual(repaint(measure()), commands);
    send('close');
    receive({
      kind: 'host-ui.event',
      instanceId,
      event: { type: 'pointermove', eventId: ++count, nodeId, ...at },
    });
    assert.equal(last, null, 'no delivery after close');
  }
  try {
    for (let i = 0; i < 100; i++) {
      cycle(i);
      if (i % 10 === 9) {
        await turn();
        global.gc();
      }
    }
  } finally {
    registration.dispose();
  }
  assert.equal(receive, null);
  await turn();
  global.gc();
  const retained = refs.filter((w) => w.deref() !== undefined).length;
  assert.equal(retained, 0, 'unmounted paths retained');
  assert.ok(maxHover < maxInitial / 30, 'hover must not resend the base data');
  return { name, cycles: refs.length, retained, maxInitial, maxHover };
}
const results = [];
for (const name of ['ridge', 'orbit']) {
  const result = await replay(name);
  console.log(JSON.stringify(result));
  results.push(result);
}
await writeFile(join(out, 'replay.json'), JSON.stringify(results, null, 2) + '\n');
