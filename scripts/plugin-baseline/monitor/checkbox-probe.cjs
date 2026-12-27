// Mount original V1 snapshots in Electron. The renderer controls checked state
// locally, so verify its outgoing event too. Only the native test has a live
// plugin and can verify save/discard/reopen behavior.
const { readFileSync, writeFileSync } = require('node:fs');
const { join, basename } = require('node:path');
const assert = require('node:assert/strict');

module.exports = async ({ window: win, wc, css, images, fixtures, output, language }) => {
  const plugin = basename(fixtures);
  const widgets = plugin === 'monitor';
  const zh = language === 'zh-CN';
  const stage = widgets ? '08-widgets' : '04-neo4j';
  const run = (fn) => wc.executeJavaScript('(' + fn + ')()');
  const records = [];
  wc.debugger.attach('1.3');
  try {
    for (const theme of ['light', 'dark']) for (const width of [1100, 760]) {
      const tree = JSON.parse(readFileSync(join(fixtures, theme, stage + '.json'), 'utf8'));
      await run(() => { window.changes = []; window.reportField = e => {
        if (e.type === 'change' && e.checked != null) window.changes.push(e.checked);
      }; });
      win.setContentSize(width, 760);
      const viewport = await wc.executeJavaScript('window.renderFixture(' +
        JSON.stringify({ tree, css, assets: images(tree), theme, locale: language }) + ')');
      assert.equal(viewport.width, width);
      assert.equal(viewport.locale, language);
      await run(() => {
        window.finishCapture();
        window.controls = () => window.checkRoots.filter(root => root.host.isConnected)
          .flatMap(root => [...root.querySelectorAll('input[type=checkbox]')]);
      });
      const fields = await run(() => window.controls().map(n => {
        const { x, y, width, height } = n.getBoundingClientRect();
        return { x, y, width, height, checked: n.checked, name: n.closest('label')?.innerText.trim() };
      }));
      assert.equal(fields.length, widgets ? 7 : 2);
      const first = fields[0];
      const label = widgets ? (zh ? 'CPU 细分' : 'CPU Breakdown') : (zh ? '只读安全模式' : 'Read-Only Mode');
      assert(first.name.includes(label), first.name);
      assert.equal(first.checked, widgets);
      const x = first.x + first.width / 2;
      const y = first.y + first.height / 2;
      const labelX = x + (widgets ? 40 : 64);
      const trigger = await run(() => {
        const button = window.checkRoots.filter(r => r.host.isConnected)
          .flatMap(r => [...r.querySelectorAll('button')])
          .find(b => ['Widgets', '定制组件'].includes(b.innerText.trim()));
        if (!button) return null;
        const r = button.getBoundingClientRect();
        return [r.x + r.width / 2, r.y + r.height / 2];
      });
      if (widgets) assert(trigger, 'widget menu trigger must be visible');
      console.log('checkbox reference', plugin, language, width, theme, x, y, labelX, trigger);
      const mouse = (type, x, y) => wc.debugger.sendCommand('Input.dispatchMouseEvent', {
        type, x, y, ...(type === 'mouseMoved' ? {} : { button: 'left', clickCount: 1 }),
      });
      const focus = {};
      const snap = async (checked, stage = checked ? 'checked' : 'unchecked') => {
        await mouse('mouseMoved', 450, 350);
        await new Promise(resolve => setTimeout(resolve, 120));
        const state = await run(() => window.controls().map(n => n.checked));
        assert.deepEqual(state, [checked, ...fields.slice(1).map(n => n.checked)]);
        focus[stage] = await run(() => {
          const field = window.controls()[0];
          const style = getComputedStyle(field);
          return { focused: field.matches(':focus'), visible: field.matches(':focus-visible'),
            outline: style.outline, offset: style.outlineOffset };
        });
        const img = await wc.capturePage();
        const bytes = img.toPNG({ scaleFactor: 2 });
        assert.equal(bytes.readUInt32BE(16), 2 * width);
        assert.equal(bytes.readUInt32BE(20), 1520);
        writeFileSync(join(output, plugin + '-' + stage + '-' + width + '-' + theme + '.png'),
          bytes);
      };
      await snap(first.checked);
      for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) await mouse(type, x, y);
      await snap(!first.checked);
      const firstFocused = () => run(() => window.controls()[0].matches(':focus'));
      const key = (type, tab, modifiers = 0, autoRepeat = false) => wc.debugger.sendCommand('Input.dispatchKeyEvent', {
        type, key: tab ? 'Tab' : ' ', code: tab ? 'Tab' : 'Space',
        windowsVirtualKeyCode: tab ? 9 : 32, modifiers, autoRepeat,
      });
      assert.equal(await firstFocused(), true, 'clicked checkbox takes focus');
      for (const shift of [false, true]) {
        await key('rawKeyDown', true, shift ? 8 : 0);
        await key('keyUp', true, shift ? 8 : 0);
        assert.equal(await firstFocused(), shift, 'Tab then Shift-Tab returns to checkbox');
      }
      const changes = [!first.checked];
      for (const after of [first.checked, !first.checked]) {
        for (const held of [false, true]) {
          await key('rawKeyDown', false, 0, held);
          assert.deepEqual(await run(() => window.changes), changes);
        }
        await key('keyUp', false);
        changes.push(after);
        assert.deepEqual(await run(() => window.changes), changes);
      }
      await snap(!first.checked, 'keyboard');
      for (const checked of widgets ? [true] : [false, true]) {
        for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) await mouse(type, labelX, y);
        changes.push(checked);
        await snap(checked, checked ? 'label-on' : 'label-off');
        assert.deepEqual(await run(() => window.changes), changes);
      }
      records.push({ plugin, language, width, theme, fields, labelX, trigger, changes, focus });
    }
  } finally {
    wc.debugger.detach();
  }
  writeFileSync(join(output, 'checkboxes.json'), JSON.stringify(records, null, 2));
};
