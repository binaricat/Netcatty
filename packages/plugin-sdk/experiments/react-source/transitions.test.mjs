import assert from 'node:assert/strict';
import { test } from 'node:test';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { box, boxSize } from './layout.mjs';
import { jsx, registerHostReactView } from './runtime.mjs';

test('fractional meter widths are normalized to the wire precision after range checks', () => {
  const match = indexRules([]);
  for (const [value, expected] of [
    [100 / 3 + '%', '33.333%'],
    ['99.99999%', '100%'],
    ['.50%', '0.5%'],
    ['100.0000%', '100%'],
    ['0.000000001%', '0%'],
    ['1e-7%', '0%'],
    ['100.00001%'],
    ['-0.00001%'],
    ['NaN%'],
    ['1.2.3%'],
    ['Infinity%'],
    ['101%'],
  ]) {
    assert.equal(boxSize('width', value), expected, value);
    assert.equal(box(match('div', '', { style: { width: value } })).width, expected, value);
  }
});

test('native eased channels are opt-in, bounded, and unsupported timing remains diagnostic', () => {
  const diagnostics = [];
  const match = indexRules(
    compileRules(
      `
    section { transition: background 120ms ease, border-color 120ms ease, opacity 120ms ease }
    aside { transition: width .18s ease, box-shadow 1s ease }
    img { transition: opacity 140ms ease, transform 140ms ease }
    input { transition: none }
    .bad { transition: background 1001ms ease }
    .delay { transition: width 100ms ease 120ms }
    .curve { transition: opacity 1s linear }
    .unknown { transition: all 1s ease }
  `,
      'sample.css',
      diagnostics,
    ),
  );
  assert.deepEqual(box(match('section')).easeMs, { background: 120, border: 120, opacity: 120 });
  assert.deepEqual(box(match('aside')).easeMs, { width: 180, shadow: 1000 });
  assert.deepEqual(box(match('img')).easeMs, { opacity: 140, offset: 140 });
  assert.equal(box(match('input')).easeMs, undefined);
  for (const name of ['bad', 'delay', 'curve', 'unknown'])
    assert.equal(box(match('div', name)).easeMs, undefined);
  assert.deepEqual(
    diagnostics.map((d) => d.feature),
    Array(4).fill('transition'),
  );
});

test('anonymous labels and inheriting spans follow the parent ink transition', () => {
  const rules = compileRules(
    `
    button { display:flex; color:#000; transition:background 140ms ease, color 120ms ease }
    button:hover { color:#fff }
    strong { color:#222 }
  `,
    'demo.css',
    [],
  );
  let listener, root;
  const registration = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        listener = fn;
        return {
          dispose() {
            listener = null;
          },
        };
      },
      postMessage(_, message) {
        root ??= message.ops[0].node;
      },
    },
    'ink',
    () =>
      jsx('button', {
        children: ['Hello', jsx('span', { children: 'user' }, 'a'), jsx('strong', { children: '!' }, 'b')],
      }),
    rules,
  );
  try {
    listener({ kind: 'host-ui.open', instanceId: 'ink' });
    assert.deepEqual(root.props.layout.easeMs, { background: 140 });
    assert.deepEqual(
      root.children[0].children.map((n) => n.props.layout?.easeMs),
      [{ color: 120 }, { color: 120 }, undefined],
    );
  } finally {
    registration.dispose();
  }
});
