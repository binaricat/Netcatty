// Observe the closed shadow root and Chromium's native accessibility tree
// without modifying the plugin or adding any accessibility annotations.
import assert from 'node:assert/strict';
import { change, workbenchReference } from '../db/workbench-reference.mjs';

function measure(content) {
  const row = content.querySelector('.ndb-welcome-title-row');
  const icon = row.querySelector('.ndb-welcome-icon');
  const image = icon.querySelector('img');
  const heading = row.querySelector('h1');
  if (!image.complete || !image.naturalWidth) throw Error('Missing decorative image');
  return {
    heading: heading.textContent,
    hidden: icon.getAttribute('aria-hidden'),
    alt: image.alt,
    tabStops: [...row.querySelectorAll('*')].filter(el => el.tabIndex >= 0).length,
  };
}

async function inspect(wc, state) {
  wc.debugger.attach('1.3');
  try {
    const { nodes } = await wc.debugger.sendCommand('Accessibility.getFullAXTree');
    const exposed = nodes.filter(n => !n.ignored);
    state.hero.headings = exposed.filter(n => n.role.value === 'heading')
      .map(n => ({ name: n.name?.value, level: n.properties.find(p => p.name === 'level').value.value }));
    state.hero.images = exposed.filter(n => n.role.value === 'image').map(n => n.name?.value);
    state.hero.focusable = exposed.filter(n => n.properties?.some(p =>
      p.name === 'focusable' && p.value.value && n.role.value !== 'RootWebArea'))
      .map(n => ({ role: n.role.value, name: n.name?.value }));
  } finally {
    wc.debugger.detach();
  }
}

await workbenchReference({
  name: 'welcome', cases: ['01-welcome', '02-connection-picker'], clicks: 1,
  scope: 'Original Database welcome page title, decoration and focus',
  route(upstream) {
    const end = upstream.indexOf('  // Switch engines (SQLite');
    assert.ok(end > 0);
    return upstream.slice(0, end);
  },
  adaptRenderer(surface, capture) {
    surface = change(surface, '  const rendered = [...content.children]',
      '  window.fixtureContent = content;\n  const rendered = [...content.children]');
    capture = change(capture, '        const shot = await wc.capturePage();', `
        if (file === '01-welcome.json') {
          state.hero = await wc.executeJavaScript(${JSON.stringify('(' + measure.toString() + ')(window.fixtureContent)')});
          await (${inspect.toString()})(wc, state);
        }
        const shot = await wc.capturePage();`);
    return { surface, capture };
  },
});
