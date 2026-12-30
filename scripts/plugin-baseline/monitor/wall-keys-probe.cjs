// Replay V1 in the hidden Electron fixture. A div with role=button handles
// keyboard activation in plugin code. It has no native click on key release.
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const assert = require('node:assert/strict');

module.exports = async ({ window: win, wc, css, images, fixtures, output, language }) => {
  const run = fn => wc.executeJavaScript('(' + fn + ')()');
  const key = (type, name, code) => wc.debugger.sendCommand('Input.dispatchKeyEvent', {
    type, key: name === 'Space' ? ' ' : name, code: name, windowsVirtualKeyCode: code,
  });
  wc.debugger.attach('1.3');
  try {
    for (const theme of ['light', 'dark']) for (const width of [760, 1100]) {
      win.setContentSize(width, 760);
      const tree = JSON.parse(readFileSync(join(fixtures, theme, '06-wallboard.json')));
      const data = { tree, css, assets: images(tree), theme, locale: language };
      await wc.executeJavaScript('window.renderFixture(' + JSON.stringify(data) + ')');
      const anchor = await run(() => {
        window.target = window.fixtureContent.querySelector('.nm-wall-body');
        window.trace = [];
        window.reportField = ({nodeId, type, key}) => {
          if (nodeId === window.target.dataset.netcattyRemoteNode &&
              ['keydown', 'keyup', 'click'].includes(type)) window.trace.push({type, key});
        };
        const r = window.fixtureContent.querySelector('.nm-seg-btn-active:last-of-type') ??
          [...window.fixtureContent.querySelectorAll('.nm-seg-btn-active')].at(-1);
        const box = r.getBoundingClientRect();
        return { name: r.innerText.trim(), x: box.x + box.width / 2, y: box.y + box.height / 2 };
      });
      assert.equal(anchor.name, language === 'en' ? 'Wallboard' : '大屏矩阵');
      for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
        await wc.debugger.sendCommand('Input.dispatchMouseEvent', {
          type, x: anchor.x, y: anchor.y,
          ...(type === 'mouseMoved' ? {} : { button: 'left', clickCount: 1 }),
        });
      }
      const visits = [];
      for (let i = 1; i <= 16; i++) {
        await key('rawKeyDown', 'Tab', 9);
        await key('keyUp', 'Tab', 9);
        const visit = await run(() => {
          const el = window.fixtureContent.getRootNode().activeElement;
          return { name: el?.className, id: el?.dataset?.netcattyRemoteNode, tile: el === window.target };
        });
        visits.push(visit);
        if (visit.tile) break;
      }
      assert.equal(visits.at(-1)?.tile, true, JSON.stringify(visits));
      assert.equal(visits.length, 12);
      await run(() => { window.trace = []; });
      for (const [name, code] of [['Enter', 13], ['Space', 32]]) {
        await key('rawKeyDown', name, code);
        await key('keyUp', name, code);
      }
      const events = await run(() => window.trace);
      console.log('wallboard', width, theme, language, visits.length, events);
      assert.deepEqual(events, [
        {type:'keydown', key:'Enter'}, {type:'keyup', key:'Enter'},
        {type:'keydown', key:' '}, {type:'keyup', key:' '},
      ]);
      writeFileSync(join(output, theme+'-'+width+'.json'), JSON.stringify({anchor, visits, events}, null, 2));
    }
  } finally {
    wc.debugger.detach();
  }
};
