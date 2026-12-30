// Real Electron input on original offline trees. DevTools drives the renderer
// editing protocol, not the system's input source or candidate popup.
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync } = require('node:fs');
const { join, basename } = require('node:path');

module.exports = async ({ window: win, wc, css, images, fixtures, output, language }) => {
  const plugin = basename(fixtures);
  const database = plugin === 'database';
  const fixture = database ? '04-neo4j' : '02-new-panel';
  const run = fn => wc.executeJavaScript('(' + fn + ')()');
  const send = (method, params) => wc.debugger.sendCommand(method, params);
  const pointer = params => send('Input.dispatchMouseEvent', params);
  const click = async ({ x, y }) => {
    await pointer({ type: 'mouseMoved', x, y });
    for (const type of ['mousePressed', 'mouseReleased']) {
      await pointer({ type, x, y, button: 'left', clickCount: 1 });
    }
  };
  const ime = text => send('Input.imeSetComposition', {
    text, selectionStart: text.length, selectionEnd: text.length,
  });
  const insert = text => send('Input.insertText', { text });
  const records = [];
  wc.debugger.attach('1.3');
  try {
    for (const theme of ['light', 'dark']) {
      const tree = JSON.parse(readFileSync(join(fixtures, theme, fixture + '.json'), 'utf8'));
      for (const width of process.env.NETCATTY_ELECTRON_PINYIN === '1' ? [760] : [1100, 760]) {
        win.setContentSize(width, 760);
        const viewport = await wc.executeJavaScript('window.renderFixture(' +
          JSON.stringify({ tree, css, assets: images(tree), theme, locale: language }) + ')');
        assert.equal(viewport.locale, language);
        assert.equal(viewport.width, width);
        const targets = await run(() => {
          const fields = [...window.fixtureContent.querySelectorAll('input,textarea')];
          const name = fields.find(n => n.value === 'Neo4j Local') || fields.find(n => n.maxLength === 120);
          const next = fields.find(n => n.placeholder === 'Production / Local') ||
            fields.find(n => n.tagName === 'TEXTAREA');
          if (!name || !next) throw Error('Missing name or next input');
          window.fields = [name, next];
          window.ev = [];
          window.sent = [];
          window.reportField = e => window.sent.push({ type: e.type, value: e.value });
          for (const type of ['input', 'change', 'compositionstart', 'compositionupdate', 'compositionend', 'blur', 'focus']) {
            name.addEventListener(type, e => window.ev.push({
              type, data: e.data, value: name.value, composing: e.isComposing,
            }));
          }
          window.positions = () => window.fields.map(n => {
            const rect = n.getBoundingClientRect();
            return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
          });
          return window.positions();
        });
        if (process.env.NETCATTY_ELECTRON_PINYIN === '1') {
          return await require('../ime-window/electron.cjs')({
            win, wc, insert, click, run, targets, output, database, pointer,
          });
        }
        const record = { plugin, theme, language, width, targets, states: [] };
        const snap = async (stage, value) => {
          await new Promise(resolve => setTimeout(resolve, 100));
          const state = await run(() => ({
            value: window.fields[0].value, focused: window.fields.map(n => n.matches(':focus')),
            events: window.ev.splice(0), sent: window.sent.splice(0), targets: window.positions(),
          }));
          record.states.push({ stage, ...state });
          assert.equal(state.value, value, stage);
          assert.deepEqual(state.focused, [stage !== 'blur', stage === 'blur'], stage);
          const png = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
          assert.equal(png.readUInt32BE(16), width * 2);
          assert.equal(png.readUInt32BE(20), 1520);
          writeFileSync(join(output, plugin + '-ime-' + stage + '-' + width + '-' + theme + '.png'), png);
          return state;
        };
        // Dispatch the raw keys separately from the IME callbacks, as in the
        // native replay. Neither key alone should end or publish composition.
        const composingKey = async (key, windowsVirtualKeyCode) => {
          for (const type of ['rawKeyDown', 'keyUp']) {
            await send('Input.dispatchKeyEvent', { type, key, code: key, windowsVirtualKeyCode });
          }
          const state = await snap(key.toLowerCase(), '🌱zhong');
          assert(!state.events.some(e => ['compositionend', 'input', 'change'].includes(e.type)));
          assert(!state.sent.some(e => ['input', 'change', 'submit'].includes(e.type)));
        };
        await click(targets[0]);
        await run(() => window.fields[0].select());
        await insert('🌱');
        await ime('zhong');
        const start = await snap('preedit', '🌱zhong');
        assert(start.events.some(e => e.type === 'input' && e.composing));
        if (database) {
          await pointer({ ...targets[0], type: 'mouseWheel', deltaX: 0, deltaY: 64 });
          const after = await snap('scroll', '🌱zhong');
          assert(Math.abs(targets[0].y - after.targets[0].y - 64) <= 1);
        }
        await composingKey('Escape', 27);
        await ime('');
        assert((await snap('cancelled', '🌱')).events.some(e => e.type === 'compositionend'));
        await ime('zhong');
        await snap('before-enter', '🌱zhong');
        await composingKey('Enter', 13);
        await ime('中文');
        await snap('candidate', '🌱中文');
        await insert('中文');
        assert((await snap('confirmed', '🌱中文')).events.some(e => e.type === 'compositionend'));
        await ime('lin');
        const before = await snap('before-blur', '🌱中文lin');
        await click(before.targets[1]);
        const after = await snap('blur', '🌱中文lin');
        assert.deepEqual(after.events.map(e => e.type), ['compositionend', 'change', 'blur']);
        assert.deepEqual(after.sent.filter(e => e.type === 'change').map(e => e.value), ['🌱中文lin']);
        console.log(plugin, language, width, theme, 'commit on blur', after.value);
        records.push(record);
      }
    }
    writeFileSync(join(output, 'ime.json'), JSON.stringify(records, null, 2));
  } finally {
    wc.debugger.detach();
  }
};
