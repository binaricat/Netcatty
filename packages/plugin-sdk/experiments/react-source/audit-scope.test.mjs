import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { auditSources } from './audit.mjs';

async function inspect(t, body, { sheet = '', root = 'className="focus"', extra = '' } = {}) {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const files = {
    'palette.css': '.focus { --tone: #af0202; --ink: hsl(var(--foreground)); }' + sheet,
    'entry.tsx': `import { registerHostReactView as mount } from '@netcatty/plugin-sdk/host-react';
      import palette from './palette.css';
      import { Page } from './Page';
      mount(views, 'one', () => <Page/>, palette);
      ${extra}`,
    'Page.tsx': `import { lazy, Suspense } from 'react';
      import { PluginSplitPane, PluginPopover } from '@netcatty/plugin-sdk/host-react';
      const Lazy = lazy(() => import('./Child'));
      export function Page() {
        return <main ${root}><PluginSplitPane><Suspense fallback={null}>${body}</Suspense></PluginSplitPane></main>;
      }`,
    'Child.tsx': `export default function Child(){ return <span style={{color: hot ? 'var(--tone)' : 'var(--ink)'}} />; }`,
  };
  for (const [name, text] of Object.entries(files)) await writeFile(join(dir, name), text);
  const diagnostics = [];
  await auditSources(dir, Object.keys(files).reverse(), diagnostics);
  return diagnostics.map(({ file, feature }) => [file, feature]).sort();
}

test('follows an imported stylesheet through registered nested and lazy JSX children', async (t) => {
  assert.deepEqual(await inspect(t, '<Lazy/><span style={{color: "var(--tone)"}}/>'), []);
});
test('keeps unresolved branches and sibling-only variables visible', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `<Lazy/>
    <div className="other"/><b style={{color:'var(--foreign)'}}/>
    <span style={{color: ok ? 'var(--tone)' : 'var(--missing)'}}/>
    <em style={{color: ok ? 'var(--tone)' : getValue()}}/>`,
      { sheet: '.other{--foreign:#ad2424}' },
    ),
    [
      ['Page.tsx', 'b.style.color'],
      ['Page.tsx', 'em.style.color'],
      ['Page.tsx', 'span.style.color'],
    ],
  );
});
test('rejects lost ancestry through a portal, unknown classes, overrides, or second entry', async (t) => {
  const warning = [['Child.tsx', 'span.style.color']];
  assert.deepEqual(await inspect(t, '<Lazy/><PluginPopover><Lazy/></PluginPopover>'), warning);
  assert.deepEqual(await inspect(t, '<Lazy/>', { root: 'className={choose()}' }), warning);
  assert.deepEqual(await inspect(t, '<Lazy/>', { sheet: '.focus:hover {--tone: bogus}' }), warning);
  assert.deepEqual(await inspect(t, '<div style={{"--tone": "bogus"}}><Lazy/></div>'), warning);
  assert.deepEqual(await inspect(t, '<Lazy/>', { extra: "mount(views, 'bare', () => <Page/>);" }), warning);
});

test('rejects detached markup, escaped component references and dependent declarations from another scope', async (t) => {
  const warning = [['Child.tsx', 'span.style.color']];
  assert.deepEqual(await inspect(t, '<Lazy/>', { extra: "mount(views, 'bare', Page);" }), warning);
  assert.deepEqual(await inspect(t, '<Lazy/>{render(<Lazy/>)}'), warning);
  assert.deepEqual(await inspect(t, '<Lazy/>', { root: 'className="focus" {...props}' }), [
    ...warning,
    ['Page.tsx', 'spread props'],
  ]);
  assert.deepEqual(
    await inspect(t, '<Lazy/><div className="nested"><span style={{color: "var(--cross)"}}/></div>', {
      sheet: '.focus { --cross:var(--detail); } .nested { --detail:#cc00dd; }',
    }),
    [['Page.tsx', 'span.style.color']],
  );
});

test('theme values and inherited custom properties produce actual colors in both palettes', async () => {
  const { compileRules } = await import('./style.mjs');
  const { indexRules } = await import('./match.mjs');
  const { themeVariables } = await import('./styles-values.mjs');
  const { typography, box, rgba } = await import('./layout.mjs');
  const match = indexRules(
    compileRules('.focus { --tone:#af0202; --ink:hsl(var(--foreground)); }', 'palette.css'),
  );
  for (const theme of ['light', 'dark']) {
    const variables = themeVariables(theme);
    const parent = match('main', 'focus', {}, undefined, { variables });
    const view = match(
      'div',
      '',
      { style: { border: '1px solid var(--tone)', color: 'var(--ink)' } },
      parent,
    );
    assert.equal(box(view).borderRgba, rgba('#af0202'));
    assert.equal(typography('div', view).colorRgba, rgba('hsl(' + variables['--foreground'] + ')'));
  }
});

test('checks each optional object without assuming unknown local overrides', async (t) => {
  const body = `<Lazy/>
    <table><tbody><tr style={current ? {background:'var(--tone)'} : undefined}/></tbody></table>
    <span style={{'--tone': '12px', color:'var(--tone)'}}/>
    <b style={{'--tone': active ? '#aaa' : choose(), color: 'var(--tone)'}}/>`;
  assert.deepEqual(await inspect(t, body), [
    ['Page.tsx', 'b.style.--tone'],
    ['Page.tsx', 'b.style.color'],
    ['Page.tsx', 'span.style.color'],
  ]);
});
