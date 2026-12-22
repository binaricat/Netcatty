import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { auditSources } from './audit.mjs';
import { createElement as h, useLayoutEffect, useState } from './author-react.mjs';
import { probe } from './virtual-probe.mjs';

test('workspace hints follow a live page without becoming event data', () => {
  let mounted = 0;
  function Page() {
    useLayoutEffect(() => { ++mounted; return () => { --mounted; }; }, []);
    const [full, setFull] = useState(false);
    const hint = { 'data-plugin-chrome': 'full-bleed' };
    return h('main', full ? hint : {},
      h('section', full ? {} : hint, h('article', hint, 'nested')),
      h('button', { ...hint, onClick(e) {
        assert.equal(e.currentTarget.dataset.pluginChrome, undefined);
        setFull(prev => !prev);
      } }, 'Toggle'));
  }
  const view = probe(Page, 'Stack');
  try {
    const [section, button] = view.area.children;
    const marked = item => item.props.layout?.pageChrome;
    for (let i = 0; i < 100; ++i) {
      assert.equal(mounted, 1);
      assert.equal(marked(view.area), i % 2 ? 'full-bleed' : undefined);
      assert.equal(marked(section), i % 2 ? undefined : 'full-bleed');
      assert.equal(marked(section.children[0]), undefined);
      assert.equal(marked(button), undefined);
      view.send('click', { nodeId: button.id });
    }
  } finally {
    view.close();
  }
  assert.equal(mounted, 0);
});

test('only unambiguous workspace hints pass the source check', async t => {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(join(dir, 'example.tsx'), `const page = <>
    <main data-plugin-chrome="full-bleed" />
    <article data-plugin-chrome="unknown" />
    <button data-plugin-chrome="full-bleed" />
    <section data-plugin-chrome={layout} />
    <div data-plugin-chrome="full-bleed" {...props} />
    <div data-plugin-chrome="full-bleed" data-plugin-chrome="full-bleed" />
  </>`);
  const diagnostics = [];
  await auditSources(dir, ['example.tsx'], diagnostics);
  assert.deepEqual(diagnostics.map(d => d.line), [3, 4, 5, 6, 6, 7, 7]);
});
