// Exercise actual browser Tab navigation on the original V1 controls.
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const assert = require('node:assert/strict');

module.exports = async ({ window: win, wc, css, images, fixtures, output, language }) => {
  const run = fn => wc.executeJavaScript('(' + fn + ')()');
  wc.debugger.attach('1.3');
  try {
    const width = Number(process.env.NETCATTY_BASELINE_WIDTH || 760);
    assert([760, 1100].includes(width));
    win.setContentSize(width, 760);
    assert.deepEqual(win.getContentSize(), [width, 760]);
    for (const theme of ['light', 'dark']) {
      if (language === 'en' && width === 760) {
        const tree = JSON.parse(readFileSync(join(fixtures, theme, '12-health.json'), 'utf8'));
        const page = { tree, css, assets: images(tree), theme, locale: language };
        await wc.executeJavaScript('window.renderFixture(' + JSON.stringify(page) + ')');
        const tab = () => {
          const bar = window.fixtureContent.querySelector('.nm-tabs');
          const last = bar.querySelector('.nm-tab:last-child');
          const rect = last.getBoundingClientRect();
          const bounds = bar.getBoundingClientRect();
          return { left: rect.left, right: rect.right, text: last.textContent.trim(),
            x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2,
            offset: bar.scrollLeft, extent: bar.scrollWidth - bar.clientWidth,
            id: last.dataset.netcattyRemoteNode };
        };
        const initial = await run(tab);
        assert.equal(initial.text, 'Alerts & Rules');
        assert(initial.left >= width, JSON.stringify(initial));
        await wc.debugger.sendCommand('Input.dispatchMouseEvent', {
          type: 'mouseWheel', x: initial.x, y: initial.y, deltaX: width, deltaY: 0,
        });
        let visible = await run(tab);
        for (let i = 0; i < 30 && visible.offset < visible.extent - 1; i++) {
          await new Promise(resolve => setTimeout(resolve, 20));
          visible = await run(tab);
        }
        assert(visible.offset > 0 && visible.offset >= visible.extent - 1 && visible.right <= width,
          JSON.stringify(visible));
        writeFileSync(join(output, theme + '-tab-scrolled.png'),
          (await wc.capturePage()).toPNG({ scaleFactor: 2 }));
        await run(() => {
          window.tabClicks = [];
          window.reportField = event => {
            if (event.type === 'click') window.tabClicks.push(event.nodeId);
          };
        });
        for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
          await wc.debugger.sendCommand('Input.dispatchMouseEvent', {
            type, x: (visible.left + visible.right) / 2, y: visible.y,
            ...(type === 'mouseMoved' ? {} : { button: 'left', clickCount: 1 }),
          });
        }
        const clicks = await run(() => {
          delete window.reportField;
          return window.tabClicks;
        });
        assert.deepEqual(clicks, [visible.id]);
        writeFileSync(join(output, theme + '-tab.json'), JSON.stringify({ initial, visible, clicks }));
      }
      const tree = JSON.parse(readFileSync(join(fixtures, theme, '13-alerts.json'), 'utf8'));
      const data = { tree, css, assets: images(tree), theme, locale: language };
      await wc.executeJavaScript('window.renderFixture(' + JSON.stringify(data) + ')');
      const first = await run(() => {
        window.fields = [...window.fixtureContent.querySelectorAll('.nm-threshold-grid input[type=number]')];
        const r = window.fields[0].getBoundingClientRect();
        return { count: window.fields.length, x: r.x + r.width / 2, y: r.y + r.height / 2 };
      });
      assert.equal(first.count, 19);
      for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
        await wc.debugger.sendCommand('Input.dispatchMouseEvent', {
          type, x: first.x, y: first.y, ...(type === 'mouseMoved' ? {} : { button: 'left', clickCount: 1 }),
        });
      }
      const timeline = [];
      for (let i = 0; i <= 36; i++) {
        if (i) {
          for (const type of ['rawKeyDown', 'keyUp']) {
            await wc.debugger.sendCommand('Input.dispatchKeyEvent', {
              type, key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 48,
              modifiers: i > 18 ? 8 : 0,
            });
          }
        }
        const state = await run(() => {
          const root = window.fixtureContent;
          const input = root.activeElement;
          const index = window.fields.indexOf(input);
          if (index === -1) return { index };
          const r = input.getBoundingClientRect();
          const visible = root.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === input;
          return { index, value: input.value, visible, top: r.top, bottom: r.bottom };
        });
        assert.equal(state.index, i <= 18 ? i : 36 - i);
        assert(state.visible, JSON.stringify(state));
        timeline.push(state);
        if (i === 18 || i === 36) {
          const frame = await wc.capturePage();
          writeFileSync(join(output, theme + '-focus-' + i + '.png'), frame.toPNG({ scaleFactor: 2 }));
        }
      }
      writeFileSync(join(output, theme + '-focus.json'), JSON.stringify(timeline, null, 2));
    }
  } finally {
    wc.debugger.detach();
  }
};
