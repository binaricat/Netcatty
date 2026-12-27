// Only the first search on each original page is in the Electron fixtures.
// Deep comparison includes event order, values at keydown/keyup and focus.
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const [electron, native] = process.argv.slice(2);
const read = file => JSON.parse(readFileSync(file, 'utf8'));
const pages = ['01-welcome', '09-processes', '10-services', '11-network'];
for (const locale of ['en', 'zh-CN']) {
  const expected = read(join(electron, locale, 'search.json'));
  assert.equal(expected.length, 8);
  for (const theme of ['light', 'dark']) {
    const rows = expected.filter(r => r.theme === theme);
    assert.deepEqual(rows.map(r => r.name), pages);
    assert(rows.every(r => r.language === locale));
    // BrowserWindow fixtures retain each field. The running V1 workbench
    // responds to keydown and can replace that field before keyup.
    const replay = read(join(native, 'active-' + locale + '-' + theme + '-run.json'));
    assert.deepEqual(replay.afterClose, { timers: 0, observers: 0, receivers: 0, environment: 0 });
    const actions = replay.steps.filter(s => s.action === 'active-search').map(s => s.detail);
    assert.deepEqual(actions.map(t => t.name), pages);
    const live = rows.map((row, i) => ({ ...row, steps: actions[i].steps }));
    for (const width of [760, 1100]) {
      const file = 'search-' + width + '-' + theme + (locale === 'en' ? '' : '-zh-CN') + '.json';
      assert.deepEqual(read(join(native, file)), live, file);
      console.log('matched', locale, theme, width, pages.join(', '));
    }
  }
}
