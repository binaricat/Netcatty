// Real key events on the mounted V1 table. The immutable reference tree
// has no live plugin attached, so inspect its outgoing sort requests.
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const assert = require('node:assert/strict');

module.exports = async ({ window: win, wc, css, images, fixtures, output, language }) => {
  const run = (fn, ...args) => wc.executeJavaScript('(' + fn + ')(...' + JSON.stringify(args) + ')');
  async function press(key, code, windowsVirtualKeyCode, text = '') {
    for (const type of ['keyDown', 'keyUp']) {
      await wc.debugger.sendCommand('Input.dispatchKeyEvent', {
        type, key, code, windowsVirtualKeyCode, text: type === 'keyDown' ? text : '',
      });
    }
  }
  const records = [];
  wc.debugger.attach('1.3');
  try {
    for (const theme of ['light', 'dark']) {
      const tree = JSON.parse(readFileSync(join(fixtures, theme, '04-table.json'), 'utf8'));
      for (const width of [760, 1100]) {
        win.setContentSize(width, 760);
        await run(data => window.renderFixture(data), { tree, css, assets: images(tree), theme, locale: language });
        await run(() => {
          window.sorts = [];
          window.reportField = event => {
            if (event.widgetEvent === 'sortChange') window.sorts.push(event.detail);
          };
          document.querySelector('[data-plugin-data-grid] input[aria-label="Select all rows"]').focus();
        });
        const headings = [];
        for (const column of ['host', 'status']) {
          await press('Tab', 'Tab', 9);
          const focused = await run(() => document.activeElement?.closest('[role="columnheader"]')?.dataset.colName);
          assert.equal(focused, column);
          headings.push(focused);
          if (column === 'host') await press('Enter', 'Enter', 13, '\r');
          else {
            // Allow the widget's 500ms double-click guard to expire.
            await new Promise(resolve => setTimeout(resolve, 520));
            await press(' ', 'Space', 32, ' ');
          }
        }
        const sorts = await run(() => window.sorts);
        assert.deepEqual(sorts, headings.map(column => ({ column, direction: 'asc' })));
        records.push({ theme, width, headings, sorts });
      }
    }
  } finally {
    wc.debugger.detach();
  }
  writeFileSync(join(output, 'grid.json'), JSON.stringify(records, null, 2));
};
