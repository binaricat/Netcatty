// Use the actual host's shadow root and preserve the same mounted buttons
// while feeding it the four consecutive states recorded from the V1 runtime.
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');

module.exports = async ({window:win, wc, css, images, fixtures, output, language}) => {
  const records = [];
  wc.debugger.attach('1.3');
  try {
    await wc.debugger.sendCommand('Emulation.setFocusEmulationEnabled',{enabled:true});
    for (const theme of ['light','dark']) for (const width of [760,1100]) {
      win.setContentSize(width, 760);
      const pages = ['02-connection-picker','03-picker-2','04-picker-3','05-picker-4']
        .map(stage => JSON.parse(readFileSync(join(fixtures,theme,stage+'.json'))));
      const exec = script => wc.executeJavaScript(script);
      const trace = [];
      const render = async page => {
        const tree = pages[page-1];
        await exec('window.renderFixture('+JSON.stringify({tree, css, assets:images(tree), theme, locale:language, keep:trace.length>0})+')');
        const state = await exec(`(() => {
          const root = window.fixtureContent;
          const [prev,next] = root.querySelectorAll('.ndb-picker-pager button');
          if (!window.paging || !window.paging.next.isConnected) {
            window.paging = {prev, next};
            if (${trace.length} !== 0) throw Error('Remounted pager');
            const tiles = root.querySelectorAll('.ndb-engine-tile');
            tiles[tiles.length-1].focus();
          }
          if (window.paging.prev !== prev || window.paging.next !== next) throw Error('Replaced buttons');
          return [prev.disabled,next.disabled];
        })()`);
        assert.deepEqual(state, [page === 1,page === 4]);
        await observe('page-'+page);
      };
      const observe = async action => {
        const state = await exec(`(() => {
          const el = window.fixtureContent.activeElement;
          const {prev,next} = window.paging;
          const label = node => !node ? 'none' : node === prev ? 'prev' : node === next ? 'next'
            : node.matches('.ndb-engine-tile') ? 'tile' : node.tagName;
          const clicks = window.iconEvents.splice(0).filter(e => e.type === 'click').map(e =>
            e.nodeId === prev.dataset.netcattyRemoteNode ? 'prev' : e.nodeId === next.dataset.netcattyRemoteNode ? 'next' : '?');
          return {active:label(el),clicks};
        })()`);
        trace.push({action,...state});
        console.log(theme,width,action,state);
        return state;
      };
      async function key(code, shift = false) {
        const enter = code === 'Enter';
        for (const type of ['keyDown','keyUp']) {
          await wc.debugger.sendCommand('Input.dispatchKeyEvent', { type,key:code,code,
            windowsVirtualKeyCode:enter ? 13 : 9, nativeVirtualKeyCode:enter ? 36 : 48,
            text:enter && type === 'keyDown' ? '\r' : '', modifiers:shift ? 8 : 0 });
        }
        return observe((shift ? 'shift-' : '')+code);
      }
      await render(1);
      assert.equal((await key('Tab')).active,'next');
      for (let page = 2; page <= 4; page++) {
        assert.deepEqual((await key('Enter')).clicks,['next']);
        await render(page);
      }
      await key('Tab',true);
      for (let page = 3; page >= 1; page--) {
        assert.deepEqual((await key('Enter')).clicks,['prev']);
        await render(page);
      }
      await key('Tab');
      records.push({theme,width,language,trace});
      writeFileSync(join(output,'pager.json'),JSON.stringify(records,null,2)+'\n');
    }
  } finally { wc.debugger.detach(); }
};
