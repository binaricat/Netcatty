const { app, BrowserWindow } = require('electron');
const assert = require('node:assert/strict');
const { join } = require('node:path');

const work = process.argv[2];
app.setPath('userData', join(work, 'profile'));
app.dock?.hide();

async function run() {
  const win = new BrowserWindow({
    show: false, frame: false, width: 800, height: 370, useContentSize: true,
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, backgroundThrottling: false },
  });
  const wc = win.webContents;
  wc.setWindowOpenHandler(() => ({ action: 'deny' }));
  wc.on('will-navigate', e => e.preventDefault());
  wc.debugger.attach('1.3');
  const read = code => wc.executeJavaScript(code);
  const settle = () => new Promise(resolve => setTimeout(resolve, 250));
  const mouse = event => wc.debugger.sendCommand('Input.dispatchMouseEvent', event);
  const wheel = async (x, y, deltaX, deltaY) => {
    await mouse({ type: 'mouseWheel', x, y, deltaX, deltaY });
    await settle();
  };
  try {
    await wc.loadFile(join(work, 'index.html'));
    await settle();
    const element = 'document.querySelector("[data-plugin-data-grid]").firstElementChild';
    const [right, bottom] = await read(`(e => [e.scrollWidth-e.clientWidth, e.scrollHeight-e.clientHeight])(${element})`);
    assert.ok(right > 1000 && bottom > 1000);
    for (const [dx, dy, left, top] of [
      [50000, 0, right, 0], [50000, 12000, right, bottom],
      [-12000, 50000, 0, bottom], [-50000, -50000, 0, 0],
      [50000, 30000, right, bottom], [-30000, -50000, 0, 0],
    ]) {
      await wheel(260, 120, dx, dy);
      const position = await read(`(e => [e.scrollLeft, e.scrollTop])(${element})`);
      console.log('grid', dx, dy, position);
      assert.deepEqual(position, [left, top]);
    }

    const row = 'document.querySelector(\'[aria-label="Select row 3"]\')';
    const { x, y } = await read(`(r => ({x:r.x+r.width/2, y:r.y+r.height/2}))(${row}.getBoundingClientRect())`);
    const check = async (step, checked) => {
      await settle();
      const state = await read(`[${row}.checked, window.selections]`);
      console.log(step, state);
      assert.deepEqual(state, checked ? [true, [[2]]] : [false, [[2], []]]);
    };
    for (const type of ['mousePressed', 'mouseReleased']) {
      await mouse({ type, x, y, button: 'left', clickCount: 1 });
    }
    await check('clicked', true);
    for (const [type, autoRepeat] of [['rawKeyDown', false], ['rawKeyDown', true], ['rawKeyDown', true], ['keyUp', false]]) {
      await wc.debugger.sendCommand('Input.dispatchKeyEvent', {
        type, autoRepeat, key: ' ', code: 'Space', windowsVirtualKeyCode: 32, nativeVirtualKeyCode: 49,
      });
      await check(autoRepeat ? 'repeat' : type, type !== 'keyUp');
    }

    // A plain nested overflow control separates wheel chaining from grid logic.
    const [maxX, maxY] = await read('(e => [e.scrollWidth-e.clientWidth, e.scrollHeight-e.clientHeight])(document.getElementById("inner"))');
    for (const [dx, dy, left, top, parent] of [
      [0, 30, 0, 30, 0], [maxX, 0, maxX, 30, 0], [200, 60, maxX, 90, 0],
      [200, 160, maxX, maxY, 0], [60, 10, maxX, maxY, 10], [30, 20, maxX, maxY, 30],
      [30, 0, maxX, maxY, 30], [-200, -30, maxX - 200, maxY - 30, 30],
    ]) {
      await wheel(650, 30, dx, dy);
      const state = await read('[inner.scrollLeft, inner.scrollTop, outer.scrollTop]');
      console.log('nested', dx, dy, state);
      assert.deepEqual(state, [left, top, parent]);
    }
  } finally {
    wc.debugger.detach();
    win.destroy();
  }
}
app.whenReady().then(run).then(() => app.quit(), error => { console.error(error); app.exit(1); });
