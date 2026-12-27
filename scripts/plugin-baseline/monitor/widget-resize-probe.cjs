// Hidden Electron baseline. Exercise real native button defaults and keep
// the original popup mounted while the host window changes width.
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');

module.exports = async ({ window: win, wc, css, images, fixtures, output, language }) => {
  const run = fn => wc.executeJavaScript('(' + fn + ')()');
  const click = async (x, y) => {
    for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
      await wc.debugger.sendCommand('Input.dispatchMouseEvent', {
        type, x, y, ...(type === 'mouseMoved' ? {} : { button: 'left', clickCount: 1 }),
      });
    }
  };
  const key = async (code, windowsVirtualKeyCode, text) => {
    for (const type of ['keyDown', 'keyUp']) {
      await wc.debugger.sendCommand('Input.dispatchKeyEvent', {
        type, code, key: code === 'Space' ? ' ' : code, windowsVirtualKeyCode,
        ...(type === 'keyDown' && text ? { text } : {}),
      });
    }
  };
  const mount = async (tree, theme) => {
    const data = { tree, css, assets: images(tree), theme, locale: language };
    await wc.executeJavaScript('window.renderFixture(' + JSON.stringify(data) + ')');
    await run(() => {
      window.finishCapture();
      window.events = [];
      window.reportField = ({nodeId, type, key, checked}) => {
        if (['keydown', 'keyup', 'click', 'change', 'dismiss'].includes(type))
          window.events.push({nodeId, type, key, checked});
      };
    });
  };
  wc.debugger.attach('1.3');
  try {
    win.setContentSize(1100, 760);
    const button = id => ({type:1, id, element:'button', attributes:{type:'button'},
      children:[{type:3, id:id+'1', data:'Select'}]});
    await mount({children:[button('1'),{type:1, id:'2', element:'div', attributes:{}, children:[button('3')]}]}, 'light');
    const buttons = [];
    for (const id of ['1', '3']) {
      // A non-cancelling ancestor must not disable native button defaults.
      await wc.executeJavaScript(`(() => {
        const target = window.fixtureContent.querySelector('[data-netcatty-remote-node="${id}"]');
        window.parentKeys = [];
        if ("${id}" === "3") target.parentElement.addEventListener('keydown', e => window.parentKeys.push(e.key));
        target.focus();
        window.events = [];
      })()`);
      await key('Enter', 13, '\r');
      await key('Space', 32, ' ');
      const result = await run(() => ({events:window.events, parentKeys:window.parentKeys}));
      assert.deepEqual(result.parentKeys, id === '3' ? ['Enter', ' '] : []);
      assert(result.events.every(e => e.nodeId === id));
      assert.deepEqual(result.events.map(e => [e.type, e.key]), [
        ['keydown','Enter'], ['click',undefined], ['keyup','Enter'],
        ['keydown',' '], ['keyup',' '], ['click',undefined],
      ]);
      buttons.push(result);
    }
    writeFileSync(join(output, 'buttons.json'), JSON.stringify(buttons, null, 2));
    for (const theme of ['light','dark']) {
      const tree = JSON.parse(readFileSync(join(fixtures, theme, '08-widgets.json')));
      await mount(tree, theme);
      await run(() => {
        window.fields = window.checkRoots.filter(r => r.host.isConnected)
          .flatMap(r => [...r.querySelectorAll('input[type=checkbox]')]);
      });
      const trace = [];
      const resize = async (width, focused) => {
        win.setContentSize(width, 760);
        let state;
        for (let attempt = 0; attempt < 40; attempt++) {
          await new Promise(r => setTimeout(r, 25));
          state = await run(() => {
            const box = window.fields[0];
            const r = box.getBoundingClientRect();
            return { width:innerWidth, count:window.fields.length, connected:box.isConnected,
              focused:box.matches(':focus'), x:r.x+r.width/2, y:r.y+r.height/2, checked:box.checked };
          });
          if (state.width === width && state.x > 0 && state.x < width && (width === 760 ? state.y > 80 : state.y < 80)) break;
        }
        console.log('widget menu', language, theme, state);
        assert.equal(state.count, 7);
        assert(state.connected && state.width === width && state.x > 0 && state.x < width);
        assert.equal(state.focused, focused);
        trace.push(state);
        return state;
      };
      const first = await resize(1100, false);
      await click(first.x, first.y);
      const narrow = await resize(760, true);
      assert.equal(narrow.checked, false);
      await key('Space', 32, ' ');
      await click(narrow.x+40, narrow.y);
      const wide = await resize(1100, true);
      assert.equal(wide.checked, false);
      await click(wide.x+40, wide.y);
      await key('Escape', 27);
      const events = await run(() => window.events);
      assert.deepEqual(events.filter(e => e.type === 'change').map(e => e.checked), [false,true,false,true]);
      assert.equal(events.filter(e => e.type === 'dismiss').length, 1);
      writeFileSync(join(output, theme+'.json'), JSON.stringify({trace, events}, null, 2));
    }
  } finally {
    wc.debugger.detach();
  }
};
