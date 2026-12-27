// Dispatch real keys and pointer clicks on isolated V1 reference windows.
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const assert = require('node:assert/strict');

module.exports = async ({ wc, css, images, fixtures, output, language }) => {
  const run = (fn, ...args) => wc.executeJavaScript('(' + fn + ')(...' + JSON.stringify(args) + ')');
  const send = (name, args) => wc.debugger.sendCommand('Input.' + name, args);
  const insert = text => send('insertText', { text });
  async function escape() {
    for (const type of ['rawKeyDown', 'keyUp']) {
      await send('dispatchKeyEvent', {
        type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 53,
      });
    }
  }
  async function read(value, types) {
    const state = await run(() => ({
      value: window.field.value,
      focused: window.field === window.fixtureContent.activeElement,
      events: window.log.splice(0),
    }));
    assert.equal(state.focused, true);
    assert.equal(state.value, value);
    assert.deepEqual(state.events.map(event => event.type), types);
    return state;
  }
  wc.debugger.attach('1.3');
  const records = [];
  try {
    for (const theme of ['dark', 'light']) {
      for (const name of ['01-welcome', '09-processes', '10-services', '11-network']) {
        const tree = JSON.parse(readFileSync(join(fixtures, theme, name + '.json'), 'utf8'));
        await run(data => window.renderFixture(data), { tree, css, assets: images(tree), theme, locale: language });
        const point = await run(() => {
          const field = window.fixtureContent.querySelector('input[type=search]');
          window.field = field;
          window.log = [];
          window.reportField = ({ type, value, key }) => {
            if (['input', 'keydown', 'keyup'].includes(type)) window.log.push({ type, value, key });
          };
          field.focus();
          const r = field.getBoundingClientRect();
          return { x: r.right - parseFloat(getComputedStyle(field).paddingRight) - 8, y: r.top + r.height / 2 };
        });
        await insert('test中文');
        const typed = await read('test中文', ['input']);
        await escape();
        const cleared = await read('', ['keydown', 'input', 'keyup']);
        assert.equal(cleared.events[1].value, '');
        await escape();
        const empty = await read('', ['keydown', 'keyup']);
        await insert('草稿');
        const draft = await read('草稿', ['input']);
        for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
          const move = type === 'mouseMoved';
          await send('dispatchMouseEvent', {
            type, ...point, buttons: type === 'mousePressed' ? 1 : 0,
            button: move ? 'none' : 'left', clickCount: move ? 0 : 1,
          });
        }
        const clicked = await read('', ['input']);
        assert.equal(clicked.events[0].value, '');
        records.push({ language, theme, name, typed, cleared, empty, draft, clicked });
      }
    }
    writeFileSync(join(output, 'search.json'), JSON.stringify(records, null, 2));
  } finally {
    wc.debugger.detach();
  }
};
