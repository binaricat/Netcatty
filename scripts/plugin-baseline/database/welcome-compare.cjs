// node welcome-compare.cjs WELCOME_REFERENCE_DIR NATIVE_DIR
// GPUI Kit reports registered native elements. Use the actual mounted
// semantic tree as well, to catch stray focus stops on unregistered nodes.
const assert = require('node:assert/strict');
const { join } = require('node:path');
const { readFileSync } = require('node:fs');
const [electron, native] = process.argv.slice(2);
const read = (...parts) => JSON.parse(readFileSync(join(...parts), 'utf8'));
for (const locale of ['en', 'zh-CN']) {
  const frames = read(electron, locale, 'electron-database', 'electron.json').records;
  for (const theme of ['light', 'dark']) {
    for (const width of [760, 1100]) {
      const frame = frames.find(r => r.name === [theme, width, '01-welcome.png'].join('-'));
      const { hero } = frame;
      assert.equal(frame.locale, locale);
      assert.equal(hero.hidden, 'true');
      assert.equal(hero.alt, '');
      assert.deepEqual(hero.headings.filter(h => h.name === hero.heading), [{ name: hero.heading, level: 1 }]);
      assert.deepEqual(hero.images, []);
      assert.equal(hero.tabStops, 0);
      const file = 'welcome-' + width + '-' + theme + (locale === 'en' ? '' : '-zh-CN') + '.json';
      const { nodes, observed } = read(native, file);
      const children = node => nodes.filter(n => n.parent === node.id);
      const parent = node => nodes.find(n => n.id === node.parent);
      const title = nodes.filter(n => n.text === hero.heading);
      assert.equal(title.length, 1, file);
      const caption = parent(title[0]);
      const decoration = children(parent(caption)).filter(n => n !== caption);
      assert.equal(decoration.length, 1);
      const icon = children(decoration[0]);
      assert.equal(icon.length, 1);
      assert.equal(icon[0].kind, 'Image');
      for (const node of [decoration[0], icon[0]]) {
        assert.equal(node.label, null);
        assert.equal(node.role, null);
        assert.equal(node.title, null);
        assert.deepEqual(node.events, []);
      }
      for (const node of [caption, ...decoration, ...icon]) assert.equal(node.tabIndex, null);
      assert.equal(observed.filter(n => n.role === 'Some(Image)').length, 0);
      const tabs = nodes.filter(n => n.tabIndex != null && n.tabIndex >= 0);
      assert.equal(tabs.length, hero.focusable.length);
      assert(tabs.every(n => n.kind === 'Button' || n.kind === 'Input'));
      const headings = observed.filter(n => n.role === 'Some(Heading)');
      assert.deepEqual(headings.map(h => h.label).sort(), hero.headings.map(h => h.name).sort(), file);
      assert.deepEqual(nodes.filter(n => n.role === 'heading').map(n => ({ name: n.label, level: n.level })), hero.headings, file);
      assert.equal(observed.filter(n => n.label === hero.heading).length, 1);
      assert.equal(caption.level, 1);
      const names = (role) => observed.filter(n => n.role === role).map(n => n.label).sort();
      const expected = (role) => hero.focusable.filter(n => n.role === role).map(n => n.name).sort();
      assert.deepEqual(names('Some(Button)'), expected('button'), file);
      assert.deepEqual(names('Some(TextInput)'), expected('textbox'), file);
      console.log(locale, theme, width, hero.heading, 'one title, no decorative focus, matched', tabs.length, 'control names');
    }
  }
}
