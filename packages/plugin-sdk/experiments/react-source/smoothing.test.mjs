import assert from 'node:assert/strict';
import { test } from 'node:test';
import { compileRules } from './style.mjs';
import { jsx, registerHostReactView } from './runtime.mjs';

test('antialiased is an explicit native fallback, never counted as a supported declaration', () => {
  const diagnostics = [];
  compileRules('.caption {\n  -webkit-font-smoothing: antialiased;\n}', 'sample.css', diagnostics);
  assert.deepEqual(diagnostics, [{
    file: 'sample.css', line: 2, column: 3, feature: '-webkit-font-smoothing', layer: 'render',
    requested: 'antialiased', fallback: 'platform-default',
    reason: 'Native text smoothing cannot be selected per element. Stroke weight may differ.',
  }]);
});

test('unknown, dynamic and other smoothing modes retain their unsupported status', () => {
  const diagnostics = [];
  compileRules(`
    .other {
      -webkit-font-smoothing: none;
      -webkit-font-smoothing: subpixel-antialiased;
      -webkit-font-smoothing: var(--plugin-mode, antialiased);
      -webkit-font-smoothing: antialiased invalid;
      font-smoothing: antialiased;
    }
  `, 'sample.css', diagnostics);
  assert.equal(diagnostics.length, 5);
  for (const diagnostic of diagnostics) {
    assert.equal(diagnostic.layer, 'render');
    assert.equal(diagnostic.fallback, undefined);
    assert.equal(diagnostic.requested, undefined);
  }
});

test('a smoothing request preserves the same native text, style and cleanup as the platform default', () => {
  function render(declaration) {
    const css = '.caption { font-size: 13px; font-weight: 600; color: #214161; ' + declaration + ' }';
    const rules = compileRules(css, 'sample.css');
    let receive;
    let tree;
    const view = registerHostReactView({
      onDidReceiveMessage(_, listener) {
        receive = listener;
        return { dispose() { receive = undefined; } };
      },
      postMessage(_, msg) {
        tree ??= msg.ops?.[0]?.node;
      },
    }, 'caption', () => jsx('div', { className: 'caption', children: 'West 42' }), rules);
    try {
      receive({ kind: 'host-ui.open', instanceId: 'sample' });
      assert.ok(tree);
      assert.match(JSON.stringify(tree), /West 42/);
      receive({ kind: 'host-ui.close', instanceId: 'sample' });
    } finally {
      view.dispose();
    }
    assert.equal(receive, undefined);
    return tree;
  }
  assert.deepEqual(render('-webkit-font-smoothing: antialiased;'), render(''));
});
