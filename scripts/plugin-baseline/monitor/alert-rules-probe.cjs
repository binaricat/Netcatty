// Use real number inputs and button hit-testing in the isolated V1 surface.
// Each event is replayed on the corresponding live workbench node separately.
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const assert = require('node:assert/strict');

module.exports = async ({window:win, wc, css, images, fixtures, output, language}) => {
  const run = (fn,...args) => wc.executeJavaScript('(' + fn + ')(...' + JSON.stringify(args) + ')');
  const tap = async ({x,y}) => {
    for (const type of ['mouseMoved','mousePressed','mouseReleased']) {
      await wc.debugger.sendCommand('Input.dispatchMouseEvent', {
        type,x,y,...(type==='mouseMoved'?{}:{button:'left',clickCount:1}),
      });
    }
  };
  wc.debugger.attach('1.3');
  try {
    const width = Number(process.env.NETCATTY_BASELINE_WIDTH || 760);
    assert([760, 1100].includes(width));
    win.setContentSize(width, 760);
    assert.deepEqual(win.getContentSize(), [width, 760]);
    for (const theme of ['light','dark']) {
      const tree = JSON.parse(readFileSync(join(fixtures,theme,'13-alerts.json')));
      await run(data=>window.renderFixture(data),{tree,css,assets:images(tree),theme,locale:language});
      const targets = await run(()=>{
        const root = window.fixtureContent;
        const field = root.querySelector('.nm-threshold-grid input[type=number]');
        const header = field.closest('.nm-panel-card').querySelector('.nm-panel-card-head');
        const [reset,save] = header.querySelectorAll('button');
        const point = el => {
          const box = el.getBoundingClientRect();
          return {id:el.dataset.netcattyRemoteNode,x:box.x+box.width/2,y:box.y+box.height/2};
        };
        window.field = field;
        window.log = [];
        window.reportField = ({type,value,nodeId}) => {
          if (type==='input'||type==='click') window.log.push({type,value,nodeId});
        };
        return {field:point(field), reset:point(reset), save:point(save), initial:field.value};
      });
      assert.equal(targets.initial,'80');
      const actions = [];
      for (const [name,value,button] of [
        ['discard','71'],['save','73','save'],['clamp','5','save'],['reset',null,'reset'],
      ]) {
        let input = null, action = null;
        if (value) {
          await tap(targets.field);
          await run(()=>{
            if (window.field!==window.fixtureContent.activeElement) throw Error('Missing input focus');
            window.field.select();
            window.log.length=0;
          });
          await wc.debugger.sendCommand('Input.insertText',{text:value});
          const events = await run(()=>window.log.splice(0));
          assert.equal(events.length,1);
          [input]=events;
          assert.deepEqual(input,{type:'input',value,nodeId:targets.field.id});
        }
        if (button) {
          await tap(targets[button]);
          const events = await run(()=>window.log.splice(0));
          assert.equal(events.length,1);
          [action]=events;
          assert.equal(action.type,'click');
          assert.equal(action.nodeId,targets[button].id);
        }
        actions.push({name,input,action});
      }
      writeFileSync(join(output,theme+'-rules.json'),JSON.stringify({language,theme,width,targets,actions},null,2));
    }
  } finally { wc.debugger.detach(); }
};
